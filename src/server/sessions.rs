//! The sessions' side: each connection's reader, the hub's own methods, and the shared engine's
//! notices to the sessions using it.

use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// How many requests of a session may wait for their turn. With more, what it sends is read once
/// there is room.
const REQUEST_QUEUE: usize = 1024;

/// Does something of a session's. Broken off by a fault in the hub, it ends the session's connection:
/// left open, what the session asked for, or asks for next, would never be answered. Its bridge
/// connects again. Returns whether it was done. (The log has the fault: see `log_faults`.)
fn or_hang_up(client: &Client, what: impl FnOnce()) -> bool {
    let done = catch_unwind(AssertUnwindSafe(what)).is_ok();
    if !done {
        client.disconnect();
    }
    done
}

/// Whether a request for a list asks for its first page.
fn first_page(message: &Map<String, Value>) -> bool {
    message.get("params").and_then(|p| p.get("cursor")).is_none_or(Value::is_null)
}

/// Whether a request is work: a tool call, a read or a prompt. Only work counts as a session
/// working, and only work opens a live server's app.
pub(super) fn is_work(method: &str) -> bool {
    matches!(method, "tools/call" | "resources/read" | "prompts/get")
}

impl Server {
    /// Serves a connection until it closes. It is `in_use` from its acceptance (in `run`) until it
    /// closes, or has been answered on the status and has asked for nothing else; and again from its
    /// first other request.
    pub(super) fn serve_client(self: Arc<Self>, stream: TcpStream, in_use: InUse) {
        let mut in_use = Some(in_use);
        let _ = stream.set_nodelay(true);
        let mut stream = Connection::from(stream);
        let mut reader = BufReader::new(Incoming::hello(stream.clone()));

        // The first line must be the hub token: it keeps other programs (and web pages) out.
        // Read with a size limit: whoever hasn't shown the token yet can't make us buffer more than this.
        let hello = read_line(&mut (&mut reader).take(HELLO_LIMIT)).and_then(|line| serde_json::from_str::<Value>(&line).ok());
        let allowed = hello.as_ref().and_then(protocol::token_of).is_some_and(token::matches);
        if !allowed {
            let _ = stream.write_all(format!("{}\n", protocol::DENIED).as_bytes());
            // A client may send its next line before it reads the refusal. Arriving after the
            // connection is closed, that line is answered with a reset, and Windows then drops the
            // refusal the client hadn't read yet: the client would hear no answer at all. So the
            // refusal goes with the end of the stream, and what the client still sends is read and
            // dropped until it closes its side.
            let _ = stream.shutdown(Shutdown::Write);
            let _ = std::io::copy(&mut (&mut reader).take(HELLO_LIMIT), &mut std::io::sink());
            return;
        }
        reader.get_mut().allowed();

        let id = self.next_client.fetch_add(1, Ordering::Relaxed) + 1;
        let client = Arc::new(Client::on(id, &stream, &self.uses));
        lock(&self.common.clients).push(client.clone());

        // What it asks for may have to wait (for the engine, the app, the person): it is done in
        // order by a thread of its own, started with the first of it, while this one goes on hearing
        // what else the session says.
        let mut worker: Option<SyncSender<Request>> = None;
        let mut hear = |message: Map<String, Value>| {
            let Some(request) = self.hear(&client, message) else { return };
            let worker = worker.get_or_insert_with(|| {
                let (requests, arriving) = mpsc::sync_channel(REQUEST_QUEUE);
                let (server, client) = (self.clone(), client.clone());
                thread::spawn(move || arriving.iter().all(|request| or_hang_up(&client, || server.handle_request(&client, request))));
                requests
            });
            if worker.send(request).is_err() {
                client.disconnect();
            }
        };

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
            let heard = or_hang_up(&client, || match message {
                Ok(Value::Object(message)) => hear(message),
                Ok(Value::Array(batch)) => {
                    for item in batch {
                        if let Value::Object(message) = item {
                            hear(message);
                        }
                    }
                }
                _ => client.send_value(&rpc::error(&Value::Null, rpc::NOT_JSON, "Invalid JSON")),
            });
            if !heard {
                break;
            }
            // Whoever only asked the status has been answered. On a busy computer it may be seconds
            // before the end of its connection is seen, and more keep asking.
            if !used {
                in_use = None;
            }
        }

        lock(&self.common.clients).retain(|c| c.id != client.id);
        if client.stalled.load(Ordering::SeqCst) {
            self.common.log.write(&format!("Session {} stopped reading what it was sent: disconnected", client.id));
        }
        // Nothing of it goes on to an engine from now on. Its requests may be with any: it may have
        // moved while they were under way.
        client.drop_held();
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

    /// Deals with what waits for nothing: the hub's own requests, answers, a request given up on, a
    /// ping. Returns anything else, to be done in its turn; a request is on hold from now.
    fn hear(self: &Arc<Self>, client: &Arc<Client>, message: Map<String, Value>) -> Option<Request> {
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        let Some(method) = message.get("method").and_then(Value::as_str).map(str::to_owned) else {
            self.workspace_of(client).touch();
            self.take_answer(client, message);
            return None;
        };
        if method.starts_with(HubMethod::PREFIX) {
            self.handle_own(client, id, &method, message.get("params"));
            return None;
        }
        // Only work counts as use, for the engine's idle stop: a session connecting, its requests,
        // its answers and its cancellations; not its pings nor its other notifications, which an AI
        // client may send for as long as it runs.
        match (method.as_str(), &id) {
            // The engine's roots are the hub's, not any one session's.
            (INITIALIZED | "notifications/roots/list_changed", _) => return None,
            (protocol::CANCELLED, _) => {
                self.workspace_of(client).touch();
                let wanted = message.get("params").and_then(|p| p.get("requestId"));
                if !wanted.is_some_and(|wanted| client.pass_on(wanted, || {})) {
                    let _ = self.workspaces().iter().any(|workspace| workspace.cancel(client, &message));
                }
                return None;
            }
            ("ping", Some(id)) => {
                client.send_value(&rpc::result(id, json!({})));
                return None;
            }
            // A client's probe for a newer MCP than the hub speaks, sent before `initialize` (Claude
            // Code does): not knowing the method tells the client to use `initialize`. The hub
            // answers it, as it answers `initialize`: it would otherwise wake the engine, or open a
            // live server's app, for every client that starts.
            ("server/discover", Some(id)) => {
                let why = "Method not found: server/discover. This server speaks MCP through initialize.";
                client.send_value(&rpc::error(id, rpc::NO_METHOD, why));
                return None;
            }
            _ => {}
        }
        if let Some(id) = &id {
            self.workspace_of(client).touch();
            client.hold(id);
        }
        Some(Request { id, method, message })
    }

    /// Does what a session asks for: answers it, or sends it on to the session's workspace's engine.
    fn handle_request(self: &Arc<Self>, client: &Arc<Client>, request: Request) {
        if request.method == "initialize" {
            return self.initialize_client(client, request);
        }
        let workspace = self.workspace_of(client);
        let Some(id) = &request.id else {
            workspace.send_to_engine(&Value::Object(request.message).to_string());
            return;
        };
        // Given up on while it waited for its turn.
        if !client.holds(id) {
            return;
        }
        if request.method == "tools/call" {
            let params = request.message.get("params");
            let name = params.and_then(|p| p.get("name")).and_then(Value::as_str).unwrap_or("");
            let own = HubTool::parse(name).filter(|tool| tool.answered(&self.common.spec));
            // Before the first call that reaches the engine, or the app, or takes the engine to
            // another library: the hub's other tools are nobody else's business.
            let meets_the_others = own.is_none_or(|tool| matches!(tool, HubTool::AppOpen | HubTool::LibraryOpen | HubTool::LibraryClose));
            let notice = if meets_the_others { self.busy_notice(client, &workspace) } else { None };
            let answer = match (notice, own) {
                (Some(notice), _) => Some(Err(notice)),
                (None, Some(tool)) => Some(self.call_own(tool, client, id, &workspace, params.and_then(|p| p.get("arguments")).unwrap_or(&Value::Null))),
                (None, None) => None,
            };
            if let Some(answer) = answer {
                client.answer(id, &rpc::result(id, tool_result(answer)));
                return;
            }
        }
        if self.common.spec.live.is_some() {
            self.forward_to_app(client, request);
        } else {
            self.forward_work(client, &workspace, request);
        }
    }

    /// A session's answer: to a question of the server's own, or to a request an engine put to it.
    fn take_answer(&self, client: &Arc<Client>, message: Map<String, Value>) {
        // Only the session that was asked can answer.
        let mut own = lock(&self.own_asks);
        let asked = message.get("id").and_then(Value::as_u64).filter(|n| own.get(n).is_some_and(|ask| ask.client == client.id));
        if let Some(ask) = asked.and_then(|n| own.remove(&n)) {
            let _ = ask.answer.send(message);
            return;
        }
        drop(own);
        // The request may be from an engine the session has since left.
        let _ = self.workspaces().iter().any(|workspace| workspace.answer_engine(client, &message));
    }

    /// What a call is answered with, once, instead of being made while another session is working on
    /// the same shared engine (or in the same window): the session can then ask the user whether to
    /// wait or to work apart, rather than get in the other's way unknowingly. Sessions that joined a
    /// private workspace share it on purpose.
    fn busy_notice(&self, client: &Client, workspace: &Workspace) -> Option<String> {
        if workspace.is_private() || client.told_busy.load(Ordering::SeqCst) {
            return None;
        }
        let others = workspace.others_working(client, Some(BUSY_WINDOW));
        if others.is_empty() {
            return None;
        }
        client.told_busy.store(true, Ordering::SeqCst);
        let who = others.join(", ");
        let app = self.app_name();
        Some(match &self.common.spec.live {
            Some(_) => format!(
                "Another AI session ({who}) is working in {app} right now, in the same window. Ask the user whether to wait until it has finished. \
                 Then send the call again: {ONCE}."
            ),
            None => format!(
                "Another AI session ({who}) is working in {app} right now, and shares its open documents, selection and undo history with you. \
                 Ask the user whether to wait until it has finished, or to work apart on a private engine of your own (workspace_open). \
                 Then send the call again: {ONCE}."
            ),
        })
    }

    /// Does what one of the hub's own tools is for. `id` is the request's.
    fn call_own(&self, tool: HubTool, client: &Arc<Client>, id: &Value, workspace: &Arc<Workspace>, arguments: &Value) -> Result<String, String> {
        match tool {
            HubTool::LibraryList => workspace.call_library_list(),
            HubTool::LibraryOpen => self.call_library_open(client, workspace, arguments),
            HubTool::LibraryClose => workspace.call_library_close(client),
            HubTool::WorkspaceList => self.call_workspace_list(client),
            HubTool::WorkspaceOpen => self.call_workspace_open(client, id, arguments),
            HubTool::WorkspaceLeave => self.call_workspace_leave(client),
            HubTool::AppOpen => self.call_app_open(),
            HubTool::AppRelease => Ok(self.call_app_release(client)),
        }
    }

    /// A live server's part: sends a session's request on, with the desktop app open for it.
    fn forward_to_app(self: &Arc<Self>, client: &Arc<Client>, request: Request) {
        let Some(id) = &request.id else { return };
        // Lists never open the app: while it is closed, or the engine isn't running, they are
        // answered with what the engine said last time.
        if let Some(answer) = self.answer_without_app(&request.method, first_page(&request.message)) {
            client.answer(id, &rpc::result(id, answer));
            return;
        }
        // Work acts on the app: it is opened first if it isn't open. Nothing else opens it.
        if !is_work(&request.method) {
            return self.forward_work(client, &self.shared, request);
        }
        // Looked at with the list held: whoever is asking the person takes from it when they answer.
        let mut waiting = lock(&client.awaiting_consent);
        if !waiting.is_empty() {
            waiting.push(request);
            return;
        }
        drop(waiting);
        match self.ensure_app() {
            Ok(_) => self.forward_work(client, &self.shared, request),
            // The person doesn't let agents use the window: a session whose client can put a
            // question to them asks them to, and the call goes on once they have.
            Err(_) if self.agents_kept_out() && client.can_ask_person() => {
                lock(&client.awaiting_consent).push(request);
                let (server, client) = (self.clone(), client.clone());
                thread::spawn(move || server.wait_for_consent(&client));
            }
            Err(why) => {
                client.answer(id, &rpc::error(id, rpc::FAILED, &why));
            }
        }
    }

    /// Asks the person to let agents use the app's window, for the calls of a session that wait for
    /// it, then sends these on, or says why not.
    fn wait_for_consent(&self, client: &Arc<Client>) {
        let outcome = loop {
            if let Some(outcome) = self.ask_to_let_agents_in(client) {
                break outcome;
            }
            let mut waiting = lock(&client.awaiting_consent);
            waiting.retain(|call| call.id.as_ref().is_some_and(|id| client.holds(id)));
            if waiting.is_empty() {
                return;
            }
            drop(waiting);
            // Another call came just as the question was withdrawn: it isn't refused for those that
            // were given up on, but has a question of its own if it still needs one.
            match self.ensure_app() {
                Err(_) if self.agents_kept_out() => {}
                outcome => break outcome.map(|_| ()),
            }
        };
        let calls = std::mem::take(&mut *lock(&client.awaiting_consent));
        for call in calls {
            match (&outcome, &call.id) {
                (Err(why), Some(id)) => {
                    client.answer(id, &rpc::error(id, rpc::FAILED, why));
                }
                _ => self.forward_work(client, &self.shared, call),
            }
        }
    }

    /// Sends a session's request on to its workspace's engine.
    fn forward_work(&self, client: &Arc<Client>, workspace: &Workspace, request: Request) {
        let Request { id: Some(id), method, message } = request else { return };
        if is_work(&method) {
            *lock(&client.last_work) = Some(Instant::now());
            lock(&self.activity).record(Instant::now());
        }
        // Every server adds tools of its own: the workspace or library tools, or a live server's
        // app_open.
        let add_tools = method == "tools/list" && first_page(&message);
        if workspace.forward(client, id, message, &method, add_tools) {
            self.requests.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn initialize_client(&self, client: &Arc<Client>, request: Request) {
        let Some(id) = request.id else { return };
        let params = request.message.get("params");
        if let Some(info) = params.and_then(|p| p.get("clientInfo")) {
            let field = |key: &str| info.get(key).and_then(Value::as_str).unwrap_or("");
            *lock(&client.name) = format!("{} {}", field("name"), field("version")).trim().to_string();
        }
        // Kept to know which of the engine's requests the session can be asked.
        *lock(&client.capabilities) = params.and_then(|p| p.get("capabilities")).and_then(Value::as_object).cloned().unwrap_or_default();
        // Wait for the engine only while it is starting (or woken from idle): when it has failed the
        // session hears at once. A live server doesn't open the desktop app for a session that
        // connects: it answers as its engine did.
        let answer = if self.common.spec.live.is_some() {
            Ok(self.live_init())
        } else {
            self.shared.wait_ready(START_TIMEOUT).map(|engine| engine.init.clone().unwrap_or_default())
        };
        // A server that is stopping leaves it unanswered: the session's bridge repeats it to the
        // next one.
        if self.common.stopping.load(Ordering::Relaxed) {
            return client.disconnect();
        }
        let mut reply = match answer {
            Ok(reply) => reply,
            Err(why) => {
                self.common.log.write(&format!("Session {} refused. {why}", client.id));
                client.answer(&id, &rpc::error(&id, rpc::FAILED, &why));
                return;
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
        if client.answer(&id, &rpc::result(&id, Value::Object(reply))) {
            client.initialized.store(true, Ordering::Relaxed);
            self.common.log.write(&format!("Session {} connected ({})", client.id, lock(&client.name)));
        }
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
                        outcome = outcome.and(workspace.switch_library(None, None));
                    }
                }
                let outcome = outcome.and_then(|()| self.wait_for_retiring(|_| true));
                client.send_value(&rpc::result(&id, json!({ "ok": outcome.is_ok(), "error": outcome.err() })));
            }
            Some(HubMethod::Shutdown) => {
                client.send_value(&rpc::result(&id, json!({ "stopping": true })));
                self.common.log.write("Shutdown requested");
                let server = self.clone();
                thread::spawn(move || server.stop());
            }
            None => {
                let name = method.strip_prefix(HubMethod::PREFIX).unwrap_or(method);
                client.send_value(&rpc::error(&id, rpc::NO_METHOD, &format!("Unknown hub method: {name}")));
            }
        }
    }

    /// The app's name as sessions know it: the desktop app's for a live server.
    pub(super) fn app_name(&self) -> String {
        self.common.spec.live.as_ref().map_or_else(|| self.common.spec.app.clone(), |live| live.name.clone())
    }

    /// `app_release`: the session has finished with the app. Unless another session has used it
    /// recently, its engine stops now instead of after the idle wait; a private workspace it
    /// leaves empty ends now.
    pub(super) fn call_app_release(&self, client: &Arc<Client>) -> String {
        // It no longer counts as using the app, and has nothing more to be told.
        let workspace = self.workspace_of(client);
        *lock(&client.last_work) = None;
        workspace.let_go(client);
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
        let gone = workspace.gone("was stopped, as another session had finished with it");
        if !workspace.stop_now(&format!("Session {} released the app: stopping the engine", client.id), gone) {
            return format!("Released: the {app} engine wasn't running.");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_in_what_a_session_asks_for_ends_its_connection() {
        let ended = Arc::new(AtomicBool::new(false));
        let (out, _told) = mpsc::sync_channel(1);
        let hang_up = ended.clone();
        let client = Client::new(1, out, &Arc::default(), Box::new(move || hang_up.store(true, Ordering::SeqCst)));
        assert!(or_hang_up(&client, || {}));
        assert!(!ended.load(Ordering::SeqCst), "nothing went wrong");
        assert!(!or_hang_up(&client, || panic!("on purpose")));
        assert!(ended.load(Ordering::SeqCst), "it would wait for an answer that never comes");
    }
}
