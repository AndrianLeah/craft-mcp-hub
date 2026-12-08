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
                if id == "hub-init" {
                    if let Some(error) = message.get("error") {
                        *lock(&self.exit_note) = Some(format!("The engine refused to initialize: {error}"));
                        self.kill_engine();
                        return;
                    }
                    let init = message.get("result").and_then(Value::as_object).cloned().unwrap_or_default();
                    let label = rpc::server_label(&init);
                    self.send_to_engine(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string());
                    if self.common.spec.live.is_some() {
                        self.remember_engine(&init);
                    }
                    {
                        let mut engine = lock(&self.engine);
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
                if let Some(method) = id.as_str().and_then(|id| id.strip_prefix("hub-list:")) {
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
                        tools.extend(self.common.own_tools());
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
            Ok(None) => return refuse(-32000, &route::Unrouted::Finished.message()),
            Err(why) => return refuse(-32000, &why.message()),
        };
        let session = format!("session {} ({})", client.id, lock(&client.name));
        if let Some(capability) = route::needed_capability(method) {
            if !route::declares(&lock(&client.capabilities), capability) {
                return refuse(-32601, &format!("The AI client {session} this request is for did not declare {capability} when it connected"));
            }
        }
        let n = self.common.next_asked.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut asked = lock(&self.asked);
            if !client.connected.load(Ordering::Relaxed) {
                drop(asked);
                return refuse(-32000, &format!("The AI client {session} this request is for has disconnected"));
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
    /// the engine was ready for it.
    pub(super) fn forward(&self, client: &Arc<Client>, id: Value, mut message: Map<String, Value>, add_tools: bool) -> bool {
        // A request that arrives while the engine starts (or is woken from idle) waits for it.
        if let Err(why) = self.wait_ready(START_TIMEOUT) {
            client.send_value(&rpc::error(&id, -32000, &why));
            return false;
        }
        let n = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let mut pending = Pending { client: client.clone(), orig_id: id.clone(), progress_token: None, add_tools };
        if let Some(meta) = message.get_mut("params").and_then(|p| p.get_mut("_meta")).and_then(Value::as_object_mut) {
            if let Some(token) = meta.get("progressToken").cloned() {
                pending.progress_token = Some(token);
                meta.insert("progressToken".to_string(), route::progress_token(n));
            }
        }
        lock(&self.pending).insert(n, pending);
        message.insert("id".to_string(), json!(n));
        if !self.send_to_engine(&Value::Object(message).to_string()) {
            lock(&self.pending).remove(&n);
            client.send_value(&rpc::error(&id, -32000, &format!("The {} engine is not answering", self.common.spec.app)));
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
            self.send_to_engine(&rpc::error(&engine_id, -32000, "The AI client session this request was put to has disconnected").to_string());
        }
    }
}
