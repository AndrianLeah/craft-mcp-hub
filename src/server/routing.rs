//! Messages between a workspace's engine and its sessions: requests forwarded with their ids
//! rewritten, answers sent back to whoever asked, and the engine's own requests put to a session.

use super::*;

impl Workspace {
    pub(super) fn handle_engine_message(&self, mut message: Map<String, Value>, raw: &str) {
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        let method = message.get("method").and_then(Value::as_str).map(str::to_owned);
        match (id, method) {
            // An answer: to our own initialize, or to a session's request.
            (Some(id), None) => {
                if id == ENGINE_INIT_ID {
                    if let Some(error) = message.get("error") {
                        *lock(&self.exit_note) = Some(format!("The engine refused to initialize: {error}"));
                        self.kill_engine();
                        return;
                    }
                    let init = message.get("result").and_then(Value::as_object).cloned().unwrap_or_default();
                    let label = rpc::server_label(&init);
                    // Not one that was asked to exit as it came up.
                    let expected = |engine: &Engine| engine.state == EngineState::Starting && engine.ending.is_none();
                    if !expected(&lock(&self.engine)) {
                        return;
                    }
                    self.send_to_engine(&initialized().to_string());
                    if self.common.spec.live.is_some() {
                        self.remember_engine(&init);
                    }
                    {
                        let mut engine = lock(&self.engine);
                        if !expected(&engine) {
                            return;
                        }
                        engine.init = Some(init);
                        engine.state = EngineState::Ready;
                        engine.last_error.clear();
                        // The quiet time starts now, with the engine ready, not when it was asked
                        // to start: a private workspace whose engine took longer to start than the
                        // idle limit would otherwise end before the session that opened it, still
                        // waking up, could join it.
                        engine.last_activity = Instant::now();
                    }
                    self.engine_changed.notify_all();
                    self.log(&format!("Engine ready: {label}"));
                    return;
                }
                if let Some(method) = listed(&id) {
                    if let Some(result) = message.get("result") {
                        self.remember_list(method, result.clone());
                    }
                    return;
                }
                let Some(pending) = id.as_u64().and_then(|n| lock(&self.pending).remove(&n)) else { return };
                self.touch();
                message.insert("id".to_string(), pending.orig_id.clone());
                if pending.add_tools {
                    if let Some(tools) = message.get_mut("result").and_then(|r| r.get_mut("tools")).and_then(Value::as_array_mut) {
                        tools.extend(own_tools(&self.common.spec));
                    }
                }
                pending.client.send_value(&Value::Object(message));
            }
            // A request from the engine to its client: the server answers what it can itself, and
            // puts the rest to the session it is for.
            (Some(id), Some(method)) => match method.as_str() {
                "ping" => {
                    self.send_to_engine(&rpc::result(&id, json!({})).to_string());
                }
                "roots/list" => {
                    self.send_to_engine(&rpc::result(&id, route::roots_list(&self.common.spec.roots)).to_string());
                }
                _ => self.ask_session(id, &method, message),
            },
            (None, Some(method)) => match method.as_str() {
                "notifications/progress" => {
                    let token = message.get("params").and_then(|p| p.get("progressToken"));
                    let Some(n) = token.and_then(route::request_of_token) else { return };
                    let target = lock(&self.pending).get(&n).map(|p| (p.client.clone(), p.progress_token.clone()));
                    let Some((client, Some(original))) = target else { return };
                    if let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) {
                        params.insert("progressToken".to_string(), original);
                    }
                    client.send_value(&Value::Object(message));
                }
                // The engine gives up on a request it put to a session: that session hears of it,
                // under the id it knows the request by.
                "notifications/cancelled" => {
                    let wanted = message.get("params").and_then(|p| p.get("requestId")).cloned();
                    let found = {
                        let mut asked = lock(&self.asked);
                        let n = asked.iter().find(|(_, a)| Some(&a.engine_id) == wanted.as_ref()).map(|(n, _)| *n);
                        n.and_then(|n| asked.remove(&n).map(|a| (n, a.client)))
                    };
                    let Some((n, client)) = found else { return };
                    if let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) {
                        params.insert("requestId".to_string(), json!(n));
                    }
                    client.send_value(&Value::Object(message));
                }
                _ => {
                    for session in self.members() {
                        session.send(raw);
                    }
                }
            },
            (None, None) => {}
        }
    }

    /// Puts a request of the engine's to the session it is for, under an id of the server's, or
    /// tells the engine why it can't.
    pub(super) fn ask_session(&self, engine_id: Value, method: &str, mut message: Map<String, Value>) {
        let refuse = |code: i64, why: &str| {
            self.log(&format!("{method} from the engine refused: {why}"));
            self.send_to_engine(&rpc::error(&engine_id, code, why).to_string());
        };
        let named = route::named_request(message.get("params"));
        let (client, related) = {
            let pending = lock(&self.pending);
            let in_flight: Vec<(u64, u64)> = pending.iter().map(|(n, p)| (*n, p.client.id)).collect();
            let client = route::pick_session(named, &in_flight).map(|session| pending.values().find(|p| p.client.id == session).map(|p| p.client.clone()));
            (client, named.and_then(|n| pending.get(&n)).map(|p| p.orig_id.clone()))
        };
        let client = match client {
            Ok(Some(client)) => client,
            Ok(None) => return refuse(rpc::FAILED, &route::Unrouted::Finished.message()),
            Err(why) => return refuse(rpc::FAILED, &why.message()),
        };
        let session = format!("session {} ({})", client.id, lock(&client.name));
        if let Some(capability) = route::needed_capability(method) {
            if !route::declares(&lock(&client.capabilities), capability) {
                return refuse(rpc::NO_METHOD, &format!("The AI client {session} this request is for did not declare {capability} when it connected"));
            }
        }
        let n = self.common.next_asked.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut asked = lock(&self.asked);
            if !client.connected.load(Ordering::Relaxed) {
                drop(asked);
                return refuse(rpc::FAILED, &format!("The AI client {session} this request is for has disconnected"));
            }
            asked.insert(n, Asked { client: client.clone(), engine_id });
        }
        self.log(&format!("{method} from the engine put to {session}"));
        // The session knows the request this belongs to by its own id, not the server's.
        let meta = message.get_mut("params").and_then(|p| p.get_mut("_meta")).and_then(Value::as_object_mut);
        if let (Some(meta), Some(related)) = (meta, related) {
            if meta.contains_key("relatedRequestId") {
                meta.insert("relatedRequestId".to_string(), related);
            }
        }
        message.insert("id".to_string(), json!(n));
        client.send_value(&Value::Object(message));
    }

    /// A session's answer to a request of the engine's: back to the engine, under the engine's id.
    /// Only the session the request was put to can answer it.
    /// Returns whether the request was this engine's.
    pub(super) fn answer_engine(&self, client: &Client, message: &Map<String, Value>) -> bool {
        let Some(n) = message.get("id").and_then(Value::as_u64) else { return false };
        let asked = {
            let mut asked = lock(&self.asked);
            if asked.get(&n).is_none_or(|a| a.client.id != client.id) {
                return false;
            }
            asked.remove(&n)
        };
        let Some(asked) = asked else { return false };
        let mut message = message.clone();
        message.insert("id".to_string(), asked.engine_id);
        self.send_to_engine(&Value::Object(message).to_string());
        true
    }

    /// A session gives up on a request of its own: the engine hears so, under its id for it.
    /// Returns whether the request was this engine's.
    pub(super) fn cancel(&self, client: &Client, message: &Map<String, Value>) -> bool {
        let wanted = message.get("params").and_then(|p| p.get("requestId"));
        // No longer under way: an engine doesn't answer a cancelled request (and one that still
        // does is answered to nobody), so it mustn't keep the engine from its idle stop or count
        // when the engine's own requests are routed.
        let ours = {
            let mut pending = lock(&self.pending);
            let found = pending.iter().find(|(_, p)| p.client.id == client.id && Some(&p.orig_id) == wanted).map(|(n, _)| *n);
            found.filter(|n| pending.remove(n).is_some())
        };
        let Some(n) = ours else { return false };
        let mut message = message.clone();
        if let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) {
            params.insert("requestId".to_string(), json!(n));
            self.send_to_engine(&Value::Object(message).to_string());
        }
        true
    }

    /// Sends a session's request to the engine, under an id of the server's, once the engine is
    /// ready. `add_tools`: a first page of tools, to which the hub's own are added. Returns whether
    /// it was sent: not when the engine isn't ready, nor when the session has to hear first that the
    /// engine it worked in is gone.
    pub(super) fn forward(&self, client: &Arc<Client>, id: Value, mut message: Map<String, Value>, method: &str, add_tools: bool) -> bool {
        let n = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let work = is_work(method);
        let mut pending = Pending { client: client.clone(), orig_id: id.clone(), progress_token: None, add_tools, work };
        if let Some(meta) = message.get_mut("params").and_then(|p| p.get_mut("_meta")).and_then(Value::as_object_mut) {
            if let Some(token) = meta.get("progressToken").cloned() {
                pending.progress_token = Some(token);
                meta.insert("progressToken".to_string(), route::progress_token(n));
            }
        }
        message.insert("id".to_string(), json!(n));
        let line = Value::Object(message).to_string();

        // A request that arrives while the engine starts (or is woken from idle) waits for it.
        let engine = match self.wait_ready(START_TIMEOUT) {
            Ok(engine) => engine,
            Err(why) => {
                client.send_value(&rpc::error(&id, rpc::FAILED, &why));
                return false;
            }
        };
        // Looked at here, with the engine held: the call may be what started it, or have waited for
        // it through a library change. (A live server's sessions have their documents in the app.)
        if work && self.common.spec.live.is_none() {
            let loss = if method == "tools/call" { client.take_loss(&self.name, engine.generation, &engine.gone) } else { None };
            if let Some(told) = loss {
                drop(engine);
                client.send_value(&rpc::result(&id, tool_result(Err(told))));
                return false;
            }
            client.works_in(&self.name, engine.generation);
        }
        lock(&self.pending).insert(n, pending);
        let sent = self.send_to_engine(&line);
        drop(engine);
        if !sent {
            lock(&self.pending).remove(&n);
            client.send_value(&rpc::error(&id, rpc::FAILED, &format!("The {} engine is not answering", self.common.spec.app)));
        }
        true
    }

    /// A session has gone: its requests are dropped, and the engine hears that the ones it put to
    /// it won't be answered.
    pub(super) fn forget_session(&self, client: &Client) {
        lock(&self.pending).retain(|_, pending| pending.client.id != client.id);
        let mut unanswered = Vec::new();
        {
            let mut asked = lock(&self.asked);
            client.connected.store(false, Ordering::Relaxed);
            asked.retain(|_, a| {
                let mine = a.client.id == client.id;
                if mine {
                    unanswered.push(a.engine_id.clone());
                }
                !mine
            });
        }
        for engine_id in unanswered {
            self.send_to_engine(&rpc::error(&engine_id, rpc::FAILED, "The AI client session this request was put to has disconnected").to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{spec, Session, Stage};
    use super::*;

    fn request(id: u64, method: &str) -> Map<String, Value> {
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": { "name": "echo" } });
        message.as_object().cloned().unwrap()
    }

    /// Has a session send a request; whether it reached the engine.
    fn send(stage: &Stage, from: &Session, id: u64, method: &str) -> bool {
        stage.workspace.forward(&from.client, json!(id), request(id, method), method, false)
    }

    /// The engine a session worked in ends, and the next one is ready.
    fn start_again(stage: &Stage) {
        stage.engine(|engine| {
            engine.generation += 1;
            engine.gone = "It is gone.".to_string();
        });
    }

    #[test]
    fn a_session_hears_once_that_the_engine_it_worked_in_is_gone() {
        let stage = Stage::new(spec(false, false));
        let (worked, connected) = (stage.session(1), stage.session(2));
        assert!(send(&stage, &worked, 1, "tools/call"));
        assert_eq!(stage.engine_gets()["method"], "tools/call");
        assert!(send(&stage, &worked, 2, "tools/call"), "on the same engine");
        stage.engine_gets();

        start_again(&stage);
        // Its lists are asked for all the same, and a read goes through: only a tool call has an
        // answer that can say it.
        assert!(send(&stage, &worked, 3, "tools/list"));
        assert!(send(&stage, &worked, 4, "resources/read"));
        assert_eq!((stage.engine_gets()["method"].clone(), stage.engine_gets()["method"].clone()), (json!("tools/list"), json!("resources/read")));
        assert!(!send(&stage, &worked, 5, "tools/call"));
        let told = worked.gets();
        assert_eq!((&told["id"], &told["result"]["isError"]), (&json!(5), &json!(true)), "{told}");
        assert_eq!(told["result"]["content"][0]["text"], "It is gone.");
        stage.engine_gets_nothing();
        assert!(send(&stage, &worked, 6, "tools/call"), "only once");
        // One that had only connected lost nothing.
        assert!(send(&stage, &connected, 7, "tools/call"));
        worked.gets_nothing();
        connected.gets_nothing();
    }

    /// The case a check before the wait would miss: the call would run on the other library.
    #[test]
    fn a_call_that_waited_through_a_library_change_is_told_and_not_run() {
        let stage = Stage::new(spec(true, false));
        let worked = stage.session(1);
        send(&stage, &worked, 1, "tools/call");
        stage.engine_gets();
        stage.engine(|engine| engine.state = EngineState::Starting);
        let (workspace, client) = (stage.workspace.clone(), worked.client.clone());
        let call = thread::spawn(move || workspace.forward(&client, json!(2), request(2, "tools/call"), "tools/call", false));
        worked.gets_nothing();
        start_again(&stage);
        stage.engine(|engine| engine.state = EngineState::Ready);
        assert!(!call.join().unwrap());
        assert_eq!(worked.gets()["result"]["content"][0]["text"], "It is gone.");
        stage.engine_gets_nothing();
    }

    #[test]
    fn a_session_whose_request_failed_with_the_engine_knows_that_it_is_gone() {
        let stage = Stage::new(spec(false, false));
        let (asked, other) = (stage.session(1), stage.session(2));
        send(&stage, &other, 1, "tools/call");
        let n = stage.engine_gets()["id"].clone();
        stage.workspace.handle_engine_message(json!({ "id": n, "result": {} }).as_object().cloned().unwrap(), "");
        other.gets();
        send(&stage, &asked, 2, "tools/call");
        stage.engine_gets();
        stage.workspace.drop_pending("The engine exited (code 3)");
        assert_eq!(asked.gets()["error"]["message"], "The engine exited (code 3)");

        start_again(&stage);
        assert!(send(&stage, &asked, 3, "tools/call"));
        assert!(!send(&stage, &other, 4, "tools/call"));
    }

    /// Its documents are in the open app, which stays.
    #[test]
    fn a_live_servers_sessions_lose_nothing_with_its_engine() {
        let stage = Stage::new(spec(false, true));
        let session = stage.session(1);
        send(&stage, &session, 1, "tools/call");
        start_again(&stage);
        assert!(send(&stage, &session, 2, "tools/call"));
        session.gets_nothing();
    }

    /// After a restart of the server, or in one workspace and not in another.
    #[test]
    fn what_a_session_lost_is_told_in_the_workspace_it_lost_it_in() {
        let stage = Stage::new(spec(false, false));
        let session = stage.session(1);
        session.client.lost("w1", "w1 came back empty.".to_string());
        assert!(send(&stage, &session, 1, "tools/call"));
        assert_eq!(session.client.take_loss("w1", 1, "").as_deref(), Some("w1 came back empty."));
        assert_eq!(session.client.take_loss("w1", 1, ""), None);
        // Done with it: nothing more to hear.
        session.client.let_go(SHARED);
        start_again(&stage);
        assert!(send(&stage, &session, 2, "tools/call"));
    }
}
