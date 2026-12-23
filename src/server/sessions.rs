//! The sessions' side: each connection's reader, the hub's own methods, and the shared engine's
//! notices to the sessions using it.

use super::*;

/// How often a session's read wakes to see whether it was let go.
pub(super) const SESSION_WAKE: Duration = Duration::from_secs(1);

/// How long a write to a session may wait for it to take what it is sent.
pub(super) const SESSION_WRITE_LIMIT: Duration = Duration::from_secs(30);

/// Whether a request for a list asks for its first page.
fn first_page(message: &Map<String, Value>) -> bool {
    message.get("params").and_then(|p| p.get("cursor")).is_none_or(Value::is_null)
}

/// Whether a request is work: a tool call, a read or a prompt. Only work counts as a session
/// working, and only work opens a live server's app.
pub(super) fn is_work(method: &str) -> bool {
    matches!(method, "tools/call" | "resources/read" | "prompts/get")
}

/// A session's next line; `None` when it closed, or was let go for not reading what it was sent.
/// A wake with nothing to read keeps what came of the line so far.
pub(super) fn session_line(reader: &mut BufReader<TcpStream>, client: &Client) -> Option<String> {
    use std::io::BufRead;
    let mut buf = Vec::new();
    loop {
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) if buf.is_empty() => return None,
            Ok(_) => break,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                if client.overflowed.load(Ordering::SeqCst) {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    Some(rpc::line_text(buf))
}

impl Server {
    /// Serves a connection until it closes. It is `in_use` from its acceptance (in `run`) until it
    /// closes, or has been answered on the status and has asked for nothing else; and again from its
    /// first other request.
    pub(super) fn serve_client(self: Arc<Self>, stream: TcpStream, in_use: InUse) {
        let mut in_use = Some(in_use);
        let _ = stream.set_nodelay(true);
        let Ok(read_half) = stream.try_clone() else { return };
        let mut reader = BufReader::new(read_half);

        // The first line must be the hub token: it keeps other programs (and web pages) out. The
        // wait is set on the handle that reads: on Windows a copy of a socket has a wait of its own.
        let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(5)));
        // Read with a size limit: whoever hasn't shown the token yet can't make us buffer more than this.
        let hello = read_line(&mut (&mut reader).take(HELLO_LIMIT)).and_then(|line| serde_json::from_str::<Value>(&line).ok());
        let allowed = hello.as_ref().and_then(protocol::token_of).is_some_and(token::matches);
        if !allowed {
            let _ = (&stream).write_all(format!("{}\n", protocol::DENIED).as_bytes());
            // A client may send its next line before it reads the refusal. Arriving after the
            // connection is closed, that line is answered with a reset, and Windows then drops the
            // refusal the client hadn't read yet: the client would hear no answer at all. So the
            // refusal goes with the end of the stream, and what the client still sends is read and
            // dropped until it closes its side.
            let _ = stream.shutdown(Shutdown::Write);
            let _ = std::io::copy(&mut (&mut reader).take(HELLO_LIMIT), &mut std::io::sink());
            return;
        }
        // From now on the read wakes every second, to see whether the session was let go for not
        // reading: on Windows, ending the connection through another handle doesn't wake it.
        let _ = reader.get_ref().set_read_timeout(Some(SESSION_WAKE));

        let (out, lines) = mpsc::sync_channel::<Line>(SESSION_QUEUE);
        let Ok(mut write_half) = stream.try_clone() else { return };
        // A write nobody takes ends the writer, rather than holding its thread for good.
        let _ = write_half.set_write_timeout(Some(SESSION_WRITE_LIMIT));
        let Ok(conn) = stream.try_clone() else { return };
        thread::spawn(move || {
            for line in lines {
                if write_half.write_all(&line.text).is_err() {
                    break;
                }
            }
        });
        let client = Arc::new(Client {
            id: self.next_client.fetch_add(1, Ordering::Relaxed) + 1,
            out,
            uses: self.uses.clone(),
            conn,
            overflowed: AtomicBool::new(false),
            name: Mutex::new(String::new()),
            initialized: AtomicBool::new(false),
            capabilities: Mutex::new(Map::new()),
            connected: AtomicBool::new(true),
            workspace: Mutex::new(SHARED.to_string()),
            owed: Mutex::new(None),
            last_work: Mutex::new(None),
            told_busy: AtomicBool::new(false),
        });
        lock(&self.common.clients).push(client.clone());

        // Whether it has asked for anything but the status.
        let mut used = false;
        while let Some(line) = session_line(&mut reader, &client) {
            if line.trim().is_empty() {
                continue;
            }
            let message = serde_json::from_str::<Value>(&line);
            used |= message.as_ref().map_or(true, |m| m.get("method").and_then(Value::as_str) != Some(HubMethod::Status.as_str()));
            if used && in_use.is_none() {
                in_use = Some(InUse::of(&self.uses));
            }
            match message {
                Ok(Value::Object(message)) => self.handle_client_message(&client, message),
                Ok(Value::Array(batch)) => {
                    for item in batch {
                        if let Value::Object(message) = item {
                            self.handle_client_message(&client, message);
                        }
                    }
                }
                _ => client.send_value(&rpc::error(&Value::Null, rpc::NOT_JSON, "Invalid JSON")),
            }
            // Whoever only asked the status has been answered. On a busy computer it may be seconds
            // before the end of its connection is seen, and more keep asking.
            if !used {
                in_use = None;
            }
        }

        lock(&self.common.clients).retain(|c| c.id != client.id);
        if client.overflowed.load(Ordering::SeqCst) {
            self.common.log.write(&format!("Session {} stopped reading what it was sent: disconnected", client.id));
        }
        // Its requests may be with any engine: it may have moved while they were under way.
        for workspace in self.workspaces() {
            workspace.forget_session(&client);
        }
        let _ = stream.shutdown(Shutdown::Both);
        if client.initialized.load(Ordering::Relaxed) {
            // The quiet time of an engine left with no session starts now. (Not for a connection
            // that only asked the hub's status, as the panel does every few seconds.)
            self.workspace_of(&client).touch();
            self.common.log.write(&format!("Session {} disconnected ({})", client.id, lock(&client.name)));
        }
    }

    pub(super) fn handle_client_message(self: &Arc<Self>, client: &Arc<Client>, message: Map<String, Value>) {
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        let workspace = self.workspace_of(client);
        let Some(method) = message.get("method").and_then(Value::as_str).map(str::to_owned) else {
            workspace.touch();
            return self.take_answer(client, id.as_ref(), message);
        };
        if method.starts_with(HubMethod::PREFIX) {
            self.handle_own(client, id, &method, message.get("params"));
            return;
        }
        // Only work counts as use, for the engine's idle stop: a session connecting, its requests,
        // its answers and its cancellations; not its pings nor its other notifications, which an AI
        // client may send for as long as it runs.
        match method.as_str() {
            "initialize" => {
                workspace.touch();
                return self.initialize_client(client, id, &message);
            }
            // The engine's roots are the hub's, not any one session's.
            INITIALIZED | "notifications/roots/list_changed" => return,
            "notifications/cancelled" => {
                workspace.touch();
                let _ = self.workspaces().iter().any(|workspace| workspace.cancel(client, &message));
                return;
            }
            _ => {}
        }
        let Some(id) = id else {
            workspace.send_to_engine(&Value::Object(message).to_string());
            return;
        };
        if method == "ping" {
            client.send_value(&rpc::result(&id, json!({})));
            return;
        }
        // A client's probe for a newer MCP than the hub speaks, sent before `initialize` (Claude
        // Code does): not knowing the method tells the client to use `initialize`. The hub answers
        // it, as it answers `initialize`: it would otherwise wake the engine, or open a live
        // server's app, for every client that starts.
        if method == "server/discover" {
            client.send_value(&rpc::error(&id, rpc::NO_METHOD, "Method not found: server/discover. This server speaks MCP through initialize."));
            return;
        }
        workspace.touch();
        if method == "tools/call" {
            let params = message.get("params");
            let name = params.and_then(|p| p.get("name")).and_then(Value::as_str).unwrap_or("");
            let own = HubTool::parse(name).filter(|tool| tool.answered(&self.common.spec));
            // The notices a session gets once are for the first call that reaches the engine, or
            // the app: the hub's other tools don't depend on them.
            let notice = if own.is_none_or(|tool| tool == HubTool::AppOpen) { self.notice(client, &workspace) } else { None };
            let answer = match (notice, own) {
                (Some(notice), _) => Some(Err(notice)),
                (None, Some(tool)) => Some(self.call_own(tool, client, &workspace, params.and_then(|p| p.get("arguments")).unwrap_or(&Value::Null))),
                (None, None) => None,
            };
            if let Some(answer) = answer {
                client.send_value(&rpc::result(&id, tool_result(answer)));
                return;
            }
        }
        if self.common.spec.live.is_some() {
            self.forward_to_app(client, &workspace, id, message, &method);
        } else {
            self.forward_work(client, &workspace, id, message, &method);
        }
    }

    /// A session's answer: to a question of the server's own, or to a request an engine put to it.
    fn take_answer(&self, client: &Arc<Client>, id: Option<&Value>, message: Map<String, Value>) {
        let asked = id.and_then(Value::as_str).and_then(|id| lock(&self.own_asks).remove(id));
        if let Some(waiting) = asked {
            let _ = waiting.send(message);
            return;
        }
        // The request may be from an engine the session has since left.
        let _ = self.workspaces().iter().any(|workspace| workspace.answer_engine(client, &message));
    }

    /// What the session has to know before its call goes to the engine, once: the call isn't made.
    fn notice(&self, client: &Client, workspace: &Workspace) -> Option<String> {
        // The engine was stopped, or came back empty after a restart.
        if let Some(owed) = lock(&client.owed).take() {
            return Some(owed);
        }
        // Another session working on the same shared engine (or in the same window): this one is
        // told, so it can ask the user whether to wait or to work apart, rather than get in the
        // other's way unknowingly. Sessions that joined a private workspace share it on purpose.
        if workspace.is_private() || client.told_busy.load(Ordering::SeqCst) {
            return None;
        }
        let others = workspace.others_working(client, Some(BUSY_WINDOW));
        if others.is_empty() {
            return None;
        }
        client.told_busy.store(true, Ordering::SeqCst);
        Some(self.busy_notice(&others))
    }

    /// Does what one of the hub's own tools is for.
    fn call_own(&self, tool: HubTool, client: &Arc<Client>, workspace: &Arc<Workspace>, arguments: &Value) -> Result<String, String> {
        match tool {
            HubTool::LibraryList => workspace.call_library_list(),
            HubTool::LibraryOpen => self.call_library_open(workspace, arguments),
            HubTool::LibraryClose => workspace.call_library_close(),
            HubTool::WorkspaceList => self.call_workspace_list(client),
            HubTool::WorkspaceOpen => self.call_workspace_open(client, arguments),
            HubTool::WorkspaceLeave => self.call_workspace_leave(client),
            HubTool::AppOpen => self.call_app_open(),
            HubTool::AppRelease => Ok(self.call_app_release(client)),
        }
    }

    /// A live server's part: sends a session's request on, with the desktop app open for it.
    fn forward_to_app(self: &Arc<Self>, client: &Arc<Client>, workspace: &Arc<Workspace>, id: Value, message: Map<String, Value>, method: &str) {
        // Lists never open the app: while it is closed, or the engine isn't running, they are
        // answered with what the engine said last time.
        if let Some(answer) = self.answer_without_app(method, first_page(&message)) {
            client.send_value(&rpc::result(&id, answer));
            return;
        }
        // Work acts on the app: it is opened first if it isn't open. Nothing else opens it.
        if is_work(method) {
            if let Err(why) = self.ensure_app() {
                // The person doesn't let agents use the window: a session whose client can put a
                // question to them asks them to, and the call goes on once they have. Asked
                // apart, as their answer arrives on this session's connection.
                if self.agents_kept_out() && client.can_ask_person() {
                    let (server, client, workspace, method) = (self.clone(), client.clone(), workspace.clone(), method.to_string());
                    thread::spawn(move || {
                        if let Err(why) = server.ask_to_let_agents_in(&client) {
                            client.send_value(&rpc::error(&id, rpc::FAILED, &why));
                            return;
                        }
                        server.forward_work(&client, &workspace, id, message, &method);
                    });
                    return;
                }
                client.send_value(&rpc::error(&id, rpc::FAILED, &why));
                return;
            }
        }
        self.forward_work(client, workspace, id, message, method);
    }

    /// Sends a session's request on to its workspace's engine.
    fn forward_work(&self, client: &Arc<Client>, workspace: &Arc<Workspace>, id: Value, message: Map<String, Value>, method: &str) {
        if is_work(method) {
            *lock(&client.last_work) = Some(Instant::now());
            lock(&self.activity).record(Instant::now());
        }
        // Every server adds tools of its own: the workspace or library tools, or a live server's
        // app_open.
        let add_tools = method == "tools/list" && first_page(&message);
        if workspace.forward(client, id, message, add_tools) {
            self.requests.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(super) fn initialize_client(&self, client: &Arc<Client>, id: Option<Value>, message: &Map<String, Value>) {
        let Some(id) = id else { return };
        let params = message.get("params");
        if let Some(info) = params.and_then(|p| p.get("clientInfo")) {
            let field = |key: &str| info.get(key).and_then(Value::as_str).unwrap_or("");
            *lock(&client.name) = format!("{} {}", field("name"), field("version")).trim().to_string();
        }
        // Kept to know which of the engine's requests the session can be asked.
        *lock(&client.capabilities) = params.and_then(|p| p.get("capabilities")).and_then(Value::as_object).cloned().unwrap_or_default();
        // Wait for the engine only while it is starting (or woken from idle): when it has failed the
        // session hears at once. A live server doesn't open the desktop app for a session that
        // connects: it answers as its engine did.
        let mut reply = if self.common.spec.live.is_some() {
            self.live_init()
        } else {
            match self.shared.wait_ready(START_TIMEOUT) {
                Ok(engine) => engine.init.clone().unwrap_or_default(),
                Err(why) => {
                    self.common.log.write(&format!("Session {} refused. {why}", client.id));
                    client.send_value(&rpc::error(&id, rpc::FAILED, &why));
                    return;
                }
            }
        };
        let asked = params.and_then(|p| p.get("protocolVersion")).and_then(Value::as_str);
        let offered = reply.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
        if let Some(asked) = asked.filter(|asked| MCP_VERSIONS.contains(asked) && *asked < offered) {
            reply.insert("protocolVersion".to_string(), json!(asked));
        }
        if let Some(capabilities) = reply.get_mut("capabilities").and_then(Value::as_object_mut) {
            route::keep_routable(capabilities);
            // The lists a live server answers from the last time may change once the app is open,
            // and any server's with the next one, of a newer version of the app or of the hub: the
            // server says so, or the session's bridge does, and the session must listen.
            for (_, capability, _) in LISTS {
                if let Some(declared) = capabilities.get_mut(capability) {
                    if !declared.is_object() {
                        *declared = json!({});
                    }
                    declared["listChanged"] = json!(true);
                }
            }
        }
        let mut notes: Vec<String> = Vec::new();
        if self.common.spec.live.is_none() {
            notes.push(SHARED_INSTRUCTIONS.to_string());
        }
        if self.common.spec.library_tools {
            notes.push(LIBRARY_INSTRUCTIONS.to_string());
        }
        if let Some(live) = &self.common.spec.live {
            notes.push(live_instructions(live));
        }
        notes.extend(self.common.spec.note.as_ref().and_then(|note| note()));
        if !notes.is_empty() {
            let own = reply.get("instructions").and_then(Value::as_str).unwrap_or("");
            let instructions = format!("{own}\n\n{}", notes.join("\n\n")).trim().to_string();
            reply.insert("instructions".to_string(), json!(instructions));
        }
        client.send_value(&rpc::result(&id, Value::Object(reply)));
        client.initialized.store(true, Ordering::Relaxed);
        self.common.log.write(&format!("Session {} connected ({})", client.id, lock(&client.name)));
    }

    pub(super) fn handle_own(self: &Arc<Self>, client: &Arc<Client>, id: Option<Value>, method: &str, params: Option<&Value>) {
        let id = id.unwrap_or(Value::Null);
        match HubMethod::parse(method) {
            Some(HubMethod::Status) => client.send_value(&rpc::result(&id, json!(self.status()))),
            Some(HubMethod::Workspace) => client.send_value(&rpc::result(&id, self.rejoin(client, params))),
            // The desktop app wants the library: whichever engine has it lets it go.
            Some(HubMethod::CloseLibrary) => {
                let mut outcome = Ok(());
                for workspace in self.workspaces() {
                    let open = lock(&workspace.engine).library.is_some();
                    if open {
                        outcome = outcome.and(workspace.switch_library(None));
                    }
                }
                client.send_value(&rpc::result(&id, json!({ "ok": outcome.is_ok(), "error": outcome.err() })));
            }
            Some(HubMethod::Shutdown) => {
                client.send_value(&rpc::result(&id, json!({ "stopping": true })));
                self.common.log.write("Shutdown requested");
                self.stop_engines(SHUTDOWN_GRACE);
                thread::spawn(|| {
                    thread::sleep(Duration::from_millis(300));
                    std::process::exit(0);
                });
            }
            None => {
                let name = method.strip_prefix(HubMethod::PREFIX).unwrap_or(method);
                client.send_value(&rpc::error(&id, rpc::NO_METHOD, &format!("Unknown hub method: {name}")));
            }
        }
    }

    pub(super) fn status(&self) -> Status {
        let session_names: Vec<String> =
            lock(&self.common.clients).iter().filter(|c| c.initialized.load(Ordering::Relaxed)).map(|c| lock(&c.name).clone()).collect();
        let workspaces = self.workspaces();
        let pending = workspaces.iter().map(|workspace| lock(&workspace.pending).len()).sum();
        // The private ones; the shared engine is the server's own, below.
        let private = workspaces.iter().filter(|workspace| workspace.is_private()).map(|workspace| workspace.status()).collect();
        let (engine_memory, programs) = self.shared.processes();
        let chats = self.shared.chats();
        let activity = lock(&self.activity).last_hour(Instant::now());
        let memory = proc::running(std::process::id()).map_or(0, |server| server.memory);
        let spec = &self.common.spec;
        let live = spec.live.as_ref().map(|live| LiveStatus { control: live.control, app_open: live.app_open(), open: proc::display_command(&live.open) });
        let engine = lock(&self.shared.engine);
        Status {
            app: spec.app.clone(),
            port: spec.port,
            pid: std::process::id(),
            memory,
            version: VERSION.to_string(),
            started_at: self.started_at,
            engine: EngineStatus {
                state: engine.state,
                pid: engine.pid,
                started_at: engine.started_at,
                // Starting again after an idle stop is not a restart, and neither is a live server's
                // first start, which a request wakes too.
                restarts: engine.generation.saturating_sub(engine.wakeups + u64::from(spec.live.is_none())),
                server: engine.init.as_ref().map(rpc::server_label).unwrap_or_default(),
                command: proc::display_command(&spec.engine),
                idle_stop: spec.idle_stop.map_or(0, |limit| limit.as_secs()),
                quiet_stop: spec.quiet_stop.map_or(0, |limit| limit.as_secs()),
                memory: engine_memory,
                programs,
            },
            library: engine.library.clone(),
            sessions: session_names.len(),
            session_names,
            chats,
            requests: self.requests.load(Ordering::Relaxed),
            activity,
            pending,
            last_error: engine.last_error.clone(),
            stderr_tail: engine.stderr_tail.iter().cloned().collect(),
            workspaces: private,
            live,
        }
    }

    /// The app's name as sessions know it: the desktop app's for a live server.
    pub(super) fn app_name(&self) -> String {
        self.common.spec.live.as_ref().map_or_else(|| self.common.spec.app.clone(), |live| live.name.clone())
    }

    /// What a session is told, once, when another is working on the same shared engine.
    pub(super) fn busy_notice(&self, others: &[String]) -> String {
        let who = others.join(", ");
        let app = self.app_name();
        match &self.common.spec.live {
            Some(_) => format!(
                "Another AI session ({who}) is working in {app} right now, in the same window. Ask the user whether to wait until it has finished. \
                 Then send the call again: {ONCE}."
            ),
            None => format!(
                "Another AI session ({who}) is working in {app} right now, and shares its open documents, selection and undo history with you. \
                 Ask the user whether to wait until it has finished, or to work apart on a private engine of your own (workspace_open). \
                 Then send the call again: {ONCE}."
            ),
        }
    }

    /// `app_release`: the session has finished with the app. Unless another session has used it
    /// recently, its engine stops now instead of after the idle wait; a private workspace it
    /// leaves empty ends now.
    pub(super) fn call_app_release(&self, client: &Arc<Client>) -> String {
        // It no longer counts as using the app, and has nothing more to be told.
        *lock(&client.last_work) = None;
        lock(&client.owed).take();
        let workspace = self.workspace_of(client);
        let app = self.app_name();
        if workspace.is_private() {
            let name = workspace.name.clone();
            let _ = self.move_to(client, &self.shared.clone());
            return if self.end_workspace_now(&workspace) {
                format!("Released: workspace `{name}` has ended, with its engine. This session is back on the shared engine.")
            } else {
                format!("Released: this session left workspace `{name}`, which goes on with its other sessions. It is back on the shared engine.")
            };
        }
        // Sessions that used it within the quiet limit are still using it; those that worked longer
        // ago would have it stopped for them by now anyway, and are told on their next call.
        let others = workspace.others_working(client, self.common.spec.quiet_stop);
        if !others.is_empty() {
            return format!("Released. {} also used {app} recently, so it keeps running for them; it stops by itself once nobody uses it.", others.join(", "));
        }
        let text = match &self.common.spec.live {
            Some(_) => format!("Released: this server has let go of {app}, which stays open with its documents. The next call attaches to it again."),
            None => format!("Released: the {app} engine has stopped, freeing its memory and letting the app be updated. The next call starts it again, without the documents that were open."),
        };
        let earlier: Vec<Arc<Client>> = workspace.members().into_iter().filter(|other| other.id != client.id && lock(&other.last_work).is_some()).collect();
        if !workspace.stop_now(&format!("Session {} released the app: stopping the engine", client.id)) {
            return format!("Released: the {app} engine wasn't running.");
        }
        if self.common.spec.live.is_none() {
            for other in earlier {
                *lock(&other.owed) = Some(format!(
                    "The {app} engine was stopped, as another session had finished with it: documents that were open in it are gone. Send the call again to start a new one."
                ));
            }
        }
        text
    }
}
