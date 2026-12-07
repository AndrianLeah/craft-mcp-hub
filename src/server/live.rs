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

/// The requests a live server never opens the desktop app for: they only ask what there is.
pub(super) fn lists_only(method: &str) -> bool {
    LISTS.iter().any(|(list, _, _)| *list == method) || matches!(method, "logging/setLevel" | "completion/complete")
}

/// Whether a desktop app is closed, asked as its tool has just ended: an app that is closing may
/// let its tool go a moment before its control port.
pub(super) fn app_closed(control: u16) -> bool {
    for _ in 0..4 {
        if !control::port_in_use(control) {
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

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
                EngineState::Starting => {}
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
                self.send_to_engine(&json!({ "jsonrpc": "2.0", "id": format!("hub-list:{method}"), "method": method, "params": {} }).to_string());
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
            "protocolVersion": "2025-06-18",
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
        if lock(&self.shared.engine).state == EngineState::Ready && control::port_in_use(live.control) {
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
                        tools.extend(self.common.own_tools());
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

    /// `app_open`: opens the desktop app and attaches the engine to it.
    pub(super) fn call_app_open(&self) -> Value {
        let live = self.common.spec.live.as_ref().expect("a live server");
        let opened = match self.ensure_app() {
            Ok(opened) => opened,
            Err(why) => return tool_result(true, &why),
        };
        match self.shared.wait_ready(START_TIMEOUT) {
            Ok(_) => {
                let how = if opened { "is open now" } else { "was open already" };
                tool_result(
                    false,
                    &format!(
                        "{} {how}, and this server is attached to it (control port {}): its tools act on the window the user sees.",
                        live.name, live.control
                    ),
                )
            }
            Err(why) => tool_result(true, &why),
        }
    }
}
