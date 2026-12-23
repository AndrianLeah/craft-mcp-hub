//! A live server's own part: it drives the desktop app's window, opens the app when a session needs
//! it, and answers from what the engine said last time while the app is closed.

use super::*;

/// The requests a live server answers from what the engine said last time while the app is closed,
/// with what to answer when it never said anything: the client capability that announces their
/// changes, and the empty list.
pub(super) const LISTS: [(&str, &str, &str); 4] = [
    ("tools/list", "tools", "tools"),
    ("prompts/list", "prompts", "prompts"),
    ("resources/list", "resources", "resources"),
    ("resources/templates/list", "resources", "resourceTemplates"),
];

/// Whether a desktop app is closed, asked as its tool has just ended: an app that is closing may
/// let its tool go a moment before its control port.
pub(super) fn app_closed(live: &LiveSpec) -> bool {
    for _ in 0..4 {
        if !live.app_open() {
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

/// How long an app may run before letting agents use its window, once the hub opened it or found
/// it running: longer, and it doesn't let them.
const WINDOW_GRACE: Duration = Duration::from_secs(15);

/// How long the person may take to answer a question the server put to them.
const PERSON_TIMEOUT: Duration = Duration::from_secs(600);

/// How often the wait for their answer looks whether it is still needed.
const PERSON_TICK: Duration = Duration::from_secs(1);

/// What every session of a live server is told, after the engine's own instructions.
pub(super) fn live_instructions(live: &LiveSpec) -> String {
    format!(
        "Live hub server: these tools drive {name} open on the user's screen, so the user watches each change and can correct it by hand. \
         The first tool call that needs the app opens it (app_open opens it at once); it stays open, and closing it is the user's call. \
         Documents made through the windowless `{base}` server are not in this app: to bring one here, save it to a file there, then \
         open that file with this server's tools. Use this server when the user wants to see or check the work in the app. \
         If a call answers that another session is working in the app, ask the user whether to wait until it has finished. When you \
         have finished working in the app, call app_release: this server lets go of it, and the app stays open with its documents.",
        name = live.name,
        base = live.base
    )
}

/// What a live server's engine answered last time, kept on disk.
#[derive(Default)]
pub(super) struct Cache {
    init: Option<Map<String, Value>>,
    /// The answers to the requests in [`LISTS`], by method.
    lists: Map<String, Value>,
}

impl Cache {
    pub(super) fn load(file: &Path) -> Cache {
        let saved = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or_default();
        Cache {
            init: saved.get("initialize").and_then(Value::as_object).cloned(),
            lists: saved.get("lists").and_then(Value::as_object).cloned().unwrap_or_default(),
        }
    }

    pub(super) fn save(&self, file: &Path) -> std::io::Result<()> {
        let saved = json!({ "initialize": self.init, "lists": self.lists });
        crate::files::write_atomic(file, serde_json::to_string_pretty(&saved).unwrap_or_default().as_bytes())
    }
}

impl Workspace {
    /// Starts the engine without the desktop app and waits until it is ready, or has ended for want
    /// of the app. Returns its answer to `initialize` when it got ready.
    pub(super) fn start_without_app(&self) -> Option<Map<String, Value>> {
        let deadline = Instant::now() + START_TIMEOUT;
        let mut engine = lock(&self.engine);
        let mut woken_at = None;
        loop {
            match engine.state {
                EngineState::Ready => return engine.init.clone(),
                EngineState::Failed | EngineState::Stopped => return None,
                EngineState::Idle => match woken_at {
                    None => {
                        *lock(&self.wake) = true;
                        self.wake_changed.notify_all();
                        woken_at = Some(engine.generation);
                    }
                    Some(asked) if engine.generation > asked => return None,
                    Some(_) => {}
                },
                // (Unknown is only ever read from another server.)
                EngineState::Starting | EngineState::Unknown => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            engine = self.engine_changed.wait_timeout(engine, (deadline - now).min(Duration::from_millis(200))).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    /// Keeps the engine's answer to `initialize`, and asks it for its lists, to answer from while
    /// the app is closed.
    pub(super) fn remember_engine(&self, init: &Map<String, Value>) {
        let declared = init.get("capabilities").and_then(Value::as_object).cloned().unwrap_or_default();
        {
            let mut cache = lock(&self.common.cache);
            cache.init = Some(init.clone());
            // A list the engine no longer has is no longer told.
            cache.lists.retain(|method, _| LISTS.iter().any(|(list, capability, _)| list == method && declared.contains_key(*capability)));
        }
        self.save_cache();
        for (method, capability, _) in LISTS {
            if declared.contains_key(capability) {
                self.send_to_engine(&json!({ "jsonrpc": "2.0", "id": list_id(method), "method": method, "params": {} }).to_string());
            }
        }
    }

    /// Keeps the engine's answer to a list request. When it differs from what sessions were told,
    /// they hear that the list changed.
    pub(super) fn remember_list(&self, method: &str, answer: Value) {
        let changed = {
            let mut cache = lock(&self.common.cache);
            let changed = cache.lists.get(method) != Some(&answer);
            cache.lists.insert(method.to_string(), answer);
            changed
        };
        if !changed {
            return;
        }
        self.save_cache();
        let Some((_, capability, _)) = LISTS.iter().find(|(list, _, _)| *list == method) else { return };
        // resources/list and resources/templates/list are both announced as the resources changing.
        let notification = json!({ "jsonrpc": "2.0", "method": format!("notifications/{capability}/list_changed") }).to_string();
        for session in self.members() {
            session.send(&notification);
        }
    }

    pub(super) fn save_cache(&self) {
        let Some(live) = &self.common.spec.live else { return };
        if let Err(e) = lock(&self.common.cache).save(&live.cache) {
            self.log(&format!("Could not keep the engine's tools in {}: {e}", live.cache.display()));
        }
    }
}

impl Server {
    /// What a session is told as it connects to a live server: the engine's answer while it runs,
    /// else its answer from the last time. The very first time, the engine is started without
    /// opening the app (some tools start without it); when it can't, the session hears that the
    /// tools are listed once the app is open.
    pub(super) fn live_init(&self) -> Map<String, Value> {
        if let Some(init) = lock(&self.shared.engine).init.clone() {
            return init;
        }
        if let Some(init) = lock(&self.common.cache).init.clone() {
            return init;
        }
        if let Some(init) = self.shared.start_without_app() {
            return init;
        }
        let live = self.common.spec.live.as_ref().expect("a live server");
        let instructions = format!(
            "{} is not open yet, and this is the first time this server is used, so its tools are not known yet: \
             call app_open to open it. Its tools are then listed.",
            live.name
        );
        let init = json!({
            "protocolVersion": MCP_VERSION,
            "capabilities": { "tools": { "listChanged": true } },
            "serverInfo": { "name": self.common.spec.app, "version": VERSION },
            "instructions": instructions,
        });
        init.as_object().cloned().unwrap_or_default()
    }

    /// The answer to a list request while the app is closed or the engine isn't running, from what
    /// the engine said last time, or an empty list. `None` for any other request, and while the
    /// engine runs attached to the open app. (Some tools keep running when their app is closed.)
    pub(super) fn answer_without_app(&self, method: &str, first_page: bool) -> Option<Value> {
        let live = self.common.spec.live.as_ref()?;
        if lock(&self.shared.engine).state == EngineState::Ready && live.app_open() {
            return None;
        }
        let answer = match method {
            "logging/setLevel" => json!({}),
            "completion/complete" => json!({ "completion": { "values": [] } }),
            _ => {
                let (_, _, field) = LISTS.iter().find(|(list, _, _)| *list == method).filter(|_| first_page)?;
                let empty = || Value::Object(Map::from_iter([(field.to_string(), json!([]))]));
                let mut answer = lock(&self.common.cache).lists.get(method).cloned().unwrap_or_else(empty);
                if let Some(list) = answer.as_object_mut() {
                    // A later page can't be had without the engine.
                    list.remove("nextCursor");
                }
                if method == "tools/list" {
                    if let Some(tools) = answer.get_mut("tools").and_then(Value::as_array_mut) {
                        tools.extend(own_tools(&self.common.spec));
                    }
                }
                answer
            }
        };
        Some(answer)
    }

    /// Opens the desktop app unless it is open (something listens on its control port), and waits
    /// for its control port. Returns whether it was opened now.
    pub(super) fn ensure_app(&self) -> Result<bool, String> {
        let live = self.common.spec.live.as_ref().expect("a live server");
        let _one_at_a_time = lock(&self.app_gate);
        if live.window.is_some() {
            return self.ensure_window(live);
        }
        if control::port_in_use(live.control) {
            return Ok(false);
        }
        let Some((program, args)) = live.open.split_first() else {
            return Err(format!(
                "{name} is not open, and the hub can't open it: its desktop app was not found. Open it with `--control {port}`, \
                 or tell the hub where it is: crafthub add {base} --app <path>.",
                name = live.name,
                port = live.control,
                base = live.base
            ));
        };
        self.common.log.write(&format!("Opening {}: {}", live.name, proc::display_command(&live.open)));
        proc::open_app(Path::new(program), args, &self.common.spec.env).map_err(|e| format!("Could not open {}: {e}", live.name))?;
        let deadline = Instant::now() + live.open_timeout;
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(250));
            if control::port_in_use(live.control) {
                self.common.log.write(&format!("{} is open, with its control server on port {}", live.name, live.control));
                return Ok(true);
            }
        }
        let file_name = Path::new(program).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let hint = if proc::is_running(&file_name) {
            format!(
                " It is running, so it was probably open already, without its control server: close it, and the next request opens it again with `--control {}`.",
                live.control
            )
        } else {
            String::new()
        };
        let why = format!("{} did not open its control port {} within {} s.{hint}", live.name, live.control, live.open_timeout.as_secs());
        self.common.log.write(&why);
        Err(why)
    }

    /// For a tool with the agent link: makes sure the app's window accepts agents, opening the app
    /// (plainly: a window started with a control port never accepts them) when it isn't running.
    /// The tool would otherwise work without a window, silently, while the person doesn't let
    /// agents use it. Returns whether the app was opened now.
    fn ensure_window(&self, live: &LiveSpec) -> Result<bool, String> {
        let program_name = live.open.first().and_then(|program| Path::new(program).file_name()).map(|name| name.to_string_lossy().into_owned());
        let running = || program_name.as_deref().is_some_and(proc::is_running);
        let mut opened = false;
        if !live.app_open() {
            if !running() {
                let Some((program, args)) = live.open.split_first() else {
                    return Err(format!(
                        "{name} is not open, and the hub can't open it: its desktop app was not found. Open it, \
                         or tell the hub where it is: crafthub add {base} --app <path>.",
                        name = live.name,
                        base = live.base
                    ));
                };
                self.common.log.write(&format!("Opening {}: {}", live.name, proc::display_command(&live.open)));
                proc::open_app(Path::new(program), args, &self.common.spec.env).map_err(|e| format!("Could not open {}: {e}", live.name))?;
                opened = true;
            }
            // An app that is starting takes a moment to let agents in; one that has been running
            // for a while without doing so doesn't let them.
            let deadline = Instant::now() + live.open_timeout;
            let mut running_since: Option<Instant> = None;
            let mut checked = Instant::now() - Duration::from_secs(1);
            loop {
                if live.app_open() {
                    break;
                }
                if checked.elapsed() >= Duration::from_secs(1) {
                    checked = Instant::now();
                    running_since = if running() { running_since.or(Some(checked)) } else { None };
                }
                // An app found running may have been for a while: it is given less time.
                let grace = if opened { WINDOW_GRACE } else { WINDOW_GRACE / 5 };
                if Instant::now() >= deadline || running_since.is_some_and(|since| since.elapsed() >= grace) {
                    let why = if running_since.is_some() {
                        crate::agent_link::consent_steps(&live.name)
                    } else {
                        format!("{} did not open within {} s.", live.name, live.open_timeout.as_secs())
                    };
                    self.common.log.write(&why);
                    return Err(why);
                }
                thread::sleep(Duration::from_millis(250));
            }
            self.common.log.write(&format!("{}'s window accepts agents", live.name));
        }
        // A tool started while no window accepted agents may keep working without one.
        if self.shared.without_window.load(Ordering::SeqCst) && matches!(lock(&self.shared.engine).state, EngineState::Ready | EngineState::Starting) {
            self.common.log.write("The engine was started while no window accepted agents: starting it again, to work in the window");
            // (Its sessions' documents are in the app: they have nothing to be told.)
            self.shared.restart_engine(String::new())?;
        }
        Ok(opened)
    }

    /// For a tool with the agent link: the app is running, and its window doesn't let agents use
    /// it, which only the person can change.
    pub(super) fn agents_kept_out(&self) -> bool {
        let Some(live) = self.common.spec.live.as_ref().filter(|live| live.window.is_some()) else { return false };
        let program = live.open.first().and_then(|program| Path::new(program).file_name()).map(|name| name.to_string_lossy().into_owned());
        !live.app_open() && program.is_some_and(|program| proc::is_running(&program))
    }

    /// Asks the person, through the session's AI client, to let agents use the app's window, and
    /// waits until they have: the app's own setting, which agents can't turn on. The wait ends with
    /// their answer, with the window letting agents in, or once no call of the session waits for it
    /// any more. `Err` with what the session is told when they don't.
    pub(super) fn ask_to_let_agents_in(&self, client: &Client) -> Result<(), String> {
        let live = self.common.spec.live.as_ref().expect("a live server");
        let name = &live.name;
        let id = self.common.next_asked.fetch_add(1, Ordering::Relaxed) + 1;
        let (answered, answer) = mpsc::channel();
        lock(&self.own_asks).insert(id, OwnAsk { client: client.id, answer: answered });
        self.common.log.write(&format!("Asking session {} to let agents use {name}'s window", client.id));
        let message = format!(
            "{name} doesn't let AI agents use its window, so this chat can't work in it. Only you can allow that: in {name}, \
             open Preferences › AI agents and turn on \"Let AI agents use this window\" (with the ArtCraft Launcher's AI-MCP flag on: \
             the launcher's Settings › AI agents switch). Then choose Accept, and the chat goes on."
        );
        client.send_value(&json!({
            "jsonrpc": "2.0", "id": id, "method": "elicitation/create",
            "params": { "message": message, "requestedSchema": { "type": "object", "properties": {} } }
        }));
        let deadline = Instant::now() + PERSON_TIMEOUT;
        let reply = loop {
            match answer.recv_timeout(PERSON_TICK) {
                Ok(reply) => break Some(reply),
                Err(_) if live.app_open() || !client.awaits_consent() || Instant::now() >= deadline => break None,
                Err(_) => {}
            }
        };
        if lock(&self.own_asks).remove(&id).is_some() {
            // Nobody waits for the answer: it needn't stay on the person's screen.
            client.send_value(&json!({
                "jsonrpc": "2.0", "method": "notifications/cancelled",
                "params": { "requestId": id, "reason": "The answer is no longer needed" }
            }));
        }
        let action = reply.as_ref().and_then(|reply| reply.get("result")).and_then(|result| result.get("action")).and_then(Value::as_str);
        match action {
            Some("accept") => {}
            None if live.app_open() => {}
            // Declined or dismissed.
            Some(_) => {
                self.common.log.write(&format!("Session {}: the person didn't let agents use {name}'s window", client.id));
                return Err(format!("The person didn't let AI agents use {name}'s window. {}", crate::agent_link::consent_steps(name)));
            }
            // The client couldn't ask, or the person didn't answer.
            None => return Err(crate::agent_link::consent_steps(name)),
        }
        // The window takes a moment to let agents in once they turned it on.
        let deadline = Instant::now() + WINDOW_GRACE;
        while !live.app_open() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(250));
        }
        self.ensure_app().map(|_| ())
    }

    /// `app_open`: opens the desktop app and attaches the engine to it.
    pub(super) fn call_app_open(&self) -> Result<String, String> {
        let live = self.common.spec.live.as_ref().expect("a live server");
        let how = if self.ensure_app()? { "is open now" } else { "was open already" };
        drop(self.shared.wait_ready(START_TIMEOUT)?);
        let attached = if live.window.is_some() {
            "lets agents use its window".to_string()
        } else {
            format!("this server is attached to it (control port {})", live.control)
        };
        Ok(format!("{} {how}, and {attached}: its tools act on the window the user sees.", live.name))
    }
}
