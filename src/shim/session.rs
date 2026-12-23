//! What the bridge knows of its client's session, and what follows from each thing that happens to
//! it: a line from the client, one from the server, the connection lost, another one made.
//!
//! Nothing here reads, writes or waits. The bridge's two threads (one for each side) take each step
//! under one lock, and write afterwards what the step says. So what happens between two steps finds
//! the session whole, and a request is answered once, whichever thread sees first that the server
//! has gone.

use crate::protocol::{self, HubMethod, CANCELLED, SHARED};
use crate::rpc;
use serde::Deserialize;
use serde_json::{json, Value};

/// The lists a client may have asked for, as the capabilities name them.
const LISTS: [&str; 3] = ["tools", "prompts", "resources"];

/// The two fields of a message the bridge needs. Reading only these skips over the rest of the
/// message instead of building it in memory, which matters for answers that carry whole images.
#[derive(Default, Deserialize)]
struct Head {
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    method: Option<String>,
}

impl Head {
    fn of(line: &str) -> Head {
        serde_json::from_str(line).unwrap_or_default()
    }
}

/// A line to write, and to whom. `S` is a connection to a server.
#[derive(Debug, Clone, PartialEq)]
pub enum Write<S> {
    Client(String),
    Server {
        to: S,
        line: String,
        /// The request it is, if it is one the client waits on: [`Session::not_sent`] takes it when
        /// the line can't be written.
        request: Option<Value>,
    },
}

/// The client's `initialize`.
struct Init {
    line: String,
    id: Value,
    answered: bool,
}

/// The private workspace a session is in, and which server has it.
struct Private {
    name: String,
    instance: Option<String>,
}

/// What brings the session to where it was on another connection.
#[derive(Debug, PartialEq)]
pub struct Resume {
    /// The parameters of the client's `initialize`.
    pub initialize: Value,
    /// Those of the `hub/workspace` requests to make next, in order. The answer to the last says
    /// where the session is.
    pub places: Vec<Value>,
}

pub struct Session<S> {
    app: String,
    /// The connection to the server; `None` while there is none.
    server: Option<S>,
    /// The ids of the requests the client waits on.
    waiting: Vec<Value>,
    /// The ids of the server's questions that the client hasn't answered.
    asked: Vec<Value>,
    /// Its `initialize`, until a server refuses it: then there is nothing to repeat to another.
    init: Option<Init>,
    /// The lists it was told it would hear the changes of.
    lists: Vec<&'static str>,
    /// The server the session has worked on the shared engine of, by its `instance`, as that
    /// server said. One of an earlier version doesn't say.
    shared: Option<String>,
    /// `None` on the shared engine.
    private: Option<Private>,
}

impl<S: Clone> Session<S> {
    pub fn new(app: &str, server: S) -> Session<S> {
        Session {
            app: app.to_string(),
            server: Some(server),
            waiting: Vec::new(),
            asked: Vec::new(),
            init: None,
            lists: Vec::new(),
            shared: None,
            private: None,
        }
    }

    /// The client said this.
    pub fn client_said(&mut self, line: String) -> Vec<Write<S>> {
        // Several messages at once (MCP 2025-03-26 only): each goes on as one of its own, as the
        // server answers each on its own.
        if line.trim_start().starts_with('[') {
            if let Ok(batch) = serde_json::from_str::<Vec<Value>>(&line) {
                return batch.into_iter().filter(Value::is_object).flat_map(|message| self.message_from_client(message.to_string())).collect();
            }
        }
        self.message_from_client(line)
    }

    fn message_from_client(&mut self, line: String) -> Vec<Write<S>> {
        let Head { id, method } = Head::of(&line);
        let mut request = None;
        match (method.as_deref(), id) {
            // An answer. Nobody is left to take one to a question withdrawn, or lost with its server.
            (None, Some(id)) => {
                if !forget(&mut self.asked, |asked| *asked == id) {
                    return Vec::new();
                }
            }
            // The bridge waits for the answer itself: another server may be the one to give it.
            (Some("initialize"), Some(id)) => self.init = Some(Init { line: line.clone(), id, answered: false }),
            (Some(_), Some(id)) => {
                if self.server.is_none() {
                    let why = format!("the connection to the {} server was lost and is being made again: try again in a few seconds", self.app);
                    return vec![Write::Client(rpc::error(&id, rpc::FAILED, &why).to_string())];
                }
                self.waiting.push(id.clone());
                request = Some(id);
            }
            // A request the client gives up on won't be answered: not one to answer if the server goes.
            (Some(CANCELLED), None) => {
                if let Some(id) = cancelled(&line) {
                    forget(&mut self.waiting, |waiting| *waiting == id);
                }
            }
            _ => {}
        }
        self.server.clone().map(|to| Write::Server { to, line, request }).into_iter().collect()
    }

    /// A request couldn't be written to the server it was for. What the client is told, unless the
    /// request has been answered meanwhile, as one lost with that server.
    pub fn not_sent(&mut self, request: &Value) -> Option<String> {
        forget(&mut self.waiting, |waiting| waiting == request).then(|| self.lost_answer(request))
    }

    /// The server said this. What the client is to hear, if it is for the client.
    pub fn server_said(&mut self, line: String) -> Option<String> {
        let Head { id, method } = Head::of(&line);
        match (method.as_deref(), id) {
            // Which workspace the session is in now: for the bridge only.
            (Some(method), None) if method == HubMethod::Workspace.as_str() => {
                self.moved(&field(&line, "params"));
                return None;
            }
            (Some(CANCELLED), None) => {
                if let Some(id) = cancelled(&line) {
                    forget(&mut self.asked, |asked| *asked == id);
                }
            }
            (Some(_), Some(id)) => self.asked.push(id),
            (None, Some(id)) => self.answered(&id, &line),
            _ => {}
        }
        Some(line)
    }

    /// The server answered a request of the client's.
    fn answered(&mut self, id: &Value, line: &str) {
        if self.init.as_ref().is_some_and(|init| !init.answered && init.id == *id) {
            let result = field(line, "result");
            self.lists = LISTS.into_iter().filter(|list| result["capabilities"][list]["listChanged"] == true).collect();
            self.init = self.init.take().filter(|_| result.is_object()).map(|init| Init { answered: true, ..init });
            return;
        }
        forget(&mut self.waiting, |waiting| waiting == id);
    }

    /// The server says where the session is now. For the shared engine it says which server it is
    /// once the session has worked there, for as long as it hasn't let go of the app.
    fn moved(&mut self, said: &Value) {
        let Some(name) = said.get("name").and_then(Value::as_str) else { return };
        let instance = said.get("instance").and_then(Value::as_str).map(str::to_owned);
        if name == SHARED {
            self.private = None;
            self.shared = instance;
        } else {
            self.private = Some(Private { name: name.to_owned(), instance });
        }
    }

    /// The connection to the server is gone. What the client is told: its requests won't be
    /// answered, but for an `initialize`, which another server answers, and nobody is left to take
    /// its answers to the server's questions.
    pub fn lost(&mut self) -> Vec<String> {
        self.server = None;
        let waiting = std::mem::take(&mut self.waiting);
        let asked = std::mem::take(&mut self.asked);
        let answers = waiting.iter().map(|request| self.lost_answer(request));
        let withdrawn = asked.iter().map(|id| protocol::cancelled(id, "The connection to the server that asked was lost").to_string());
        answers.chain(withdrawn).collect()
    }

    fn lost_answer(&self, request: &Value) -> String {
        // The server may be the same one, which may have done what it was asked.
        let why = format!(
            "the connection to the {} server was lost during the request (the server may have restarted): look at what was done before sending it again",
            self.app
        );
        rpc::error(request, rpc::FAILED, &why).to_string()
    }

    /// What to do on another connection before the session goes on on it; `None` when no server has
    /// taken the session yet, so that there is nothing to repeat.
    pub fn resume(&self) -> Option<Resume> {
        let init = self.init.as_ref().filter(|init| init.answered)?;
        let place = |name: &str, instance: Option<&String>| match instance {
            Some(instance) => json!({ "name": name, "instance": instance }),
            None => json!({ "name": name }),
        };
        // A server tells the session on its next call that what it had open on another is gone. It
        // is brought to its private workspace last, to be there.
        let shared = self.shared.as_ref().map(|instance| place(SHARED, Some(instance)));
        let private = self.private.as_ref().map(|private| place(&private.name, private.instance.as_ref()));
        let mut places: Vec<Value> = shared.into_iter().chain(private).collect();
        if places.is_empty() {
            places.push(json!({}));
        }
        Some(Resume { initialize: field(&init.line, "params"), places })
    }

    /// There is a connection to a server again, on which what [`Session::resume`] asked for has been
    /// done; `place` is what the server answered last about where the session is.
    pub fn reconnected(&mut self, server: S, place: Option<&Value>) -> Vec<Write<S>> {
        self.server = Some(server.clone());
        let Some(init) = &self.init else { return Vec::new() };
        if !init.answered {
            return vec![Write::Server { to: server, line: init.line.clone(), request: None }];
        }
        let said = |name: &str| place.and_then(|place| place.get(name)).and_then(Value::as_str);
        let instance = said("instance");
        let had = self.private.as_ref().map_or(self.shared.as_deref(), |private| private.instance.as_deref());
        let same = instance.is_some() && had == instance;
        match said("workspace") {
            Some(name) if name != SHARED => self.private = Some(Private { name: name.to_owned(), instance: instance.map(str::to_owned) }),
            // One of an earlier version, which will say no more.
            Some(_) if instance.is_none() => self.private = None,
            // It isn't back in its workspace, and has yet to hear so. The server says where it is once
            // it has, and works there: should that one go first, the next is asked for the same.
            _ => {}
        }
        if same {
            return Vec::new();
        }
        // Another server, maybe of a newer version of the app, or of the hub.
        self.lists.iter().map(|list| Write::Client(protocol::list_changed(list).to_string())).collect()
    }

    /// The private workspace the session is in.
    pub fn workspace(&self) -> Option<&str> {
        self.private.as_ref().map(|private| private.name.as_str())
    }
}

/// Takes out what `wanted` picks. Returns whether it was there.
fn forget<T>(from: &mut Vec<T>, wanted: impl Fn(&T) -> bool) -> bool {
    let found = from.iter().position(wanted);
    if let Some(at) = found {
        from.remove(at);
    }
    found.is_some()
}

/// A field of a message, `Null` when it isn't there.
fn field(line: &str, name: &str) -> Value {
    serde_json::from_str::<Value>(line).ok().and_then(|mut message| message.get_mut(name).map(Value::take)).unwrap_or_default()
}

/// The request a cancellation is for.
fn cancelled(line: &str) -> Option<Value> {
    field(line, "params").get_mut("requestId").map(Value::take)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::initialized;

    /// A session on the connection `old`, its connections told apart by a name.
    fn new() -> Session<&'static str> {
        Session::new("fake", "old")
    }

    fn request(id: Value, method: &str, params: Value) -> String {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
    }

    fn call(id: u64, tool: &str) -> String {
        request(json!(id), "tools/call", json!({ "name": tool, "arguments": { "id": 99, "method": "no" } }))
    }

    fn answer(id: Value, result: Value) -> String {
        rpc::result(&id, result).to_string()
    }

    /// A session whose `initialize` (id 0) the server has answered, and which has said that it heard so.
    fn begun() -> Session<&'static str> {
        let mut session = new();
        session.client_said(request(json!(0), "initialize", json!({ "clientInfo": { "name": "a" } })));
        assert!(session.server_said(answer(json!(0), json!({ "capabilities": { "tools": { "listChanged": true }, "prompts": {} } }))).is_some());
        assert_eq!(to_server(session.client_said(initialized().to_string())), [("old", initialized())]);
        session
    }

    /// The server says that the session is here now.
    fn moved(session: &mut Session<&'static str>, to: Value) {
        let said = json!({ "jsonrpc": "2.0", "method": "hub/workspace", "params": to });
        assert_eq!(session.server_said(said.to_string()), None, "for the bridge only");
    }

    /// The lines among `writes`, which are all for a server.
    fn to_server(writes: Vec<Write<&'static str>>) -> Vec<(&'static str, Value)> {
        let line = |write| match write {
            Write::Server { to, line, .. } => (to, serde_json::from_str(&line).unwrap()),
            write => panic!("not for a server: {write:?}"),
        };
        writes.into_iter().map(line).collect()
    }

    /// The ids of the requests these lines answer with an error.
    fn failed(lines: Vec<String>) -> Vec<Value> {
        let said = lines.iter().map(|line| serde_json::from_str::<Value>(line).unwrap());
        said.filter(|message| message.get("error").is_some()).map(|message| message["id"].clone()).collect()
    }

    fn to_client(writes: Vec<Write<&'static str>>) -> Vec<String> {
        let line = |write| match write {
            Write::Client(line) => line,
            write => panic!("not for the client: {write:?}"),
        };
        writes.into_iter().map(line).collect()
    }

    // The bridge's threads take a step each, then write: these are the orders that used to go wrong.

    #[test]
    fn a_request_the_server_goes_away_under_is_answered_once() {
        // The thread that reads the client is about to write it as the other finds the server gone.
        let mut session = begun();
        assert_eq!(to_server(session.client_said(call(1, "echo")))[0].0, "old");
        assert_eq!(failed(session.lost()), [json!(1)]);
        assert_eq!(session.not_sent(&json!(1)), None, "answered already");
        // Also when there is another server by then.
        session.reconnected("new", None);
        assert_eq!(session.not_sent(&json!(1)), None);

        // It fails to write it, before the other finds out.
        let mut session = begun();
        session.client_said(call(1, "echo"));
        assert!(session.not_sent(&json!(1)).is_some_and(|line| line.contains("lost during the request")));
        assert_eq!(session.lost(), Vec::<String>::new());

        // The answer got through.
        session.reconnected("new", None);
        session.client_said(call(1, "echo"));
        assert!(session.server_said(answer(json!(1), json!({}))).is_some());
        assert_eq!(session.lost(), Vec::<String>::new());
    }

    #[test]
    fn an_initialize_reaches_each_server_once_and_is_answered_by_one() {
        let initialize = request(json!(0), "initialize", json!({}));
        let sent_to = |to: &'static str| vec![(to, serde_json::from_str::<Value>(&initialize).unwrap())];

        // It comes as there is no server: neither sent nor answered, until there is one.
        let mut session = new();
        session.lost();
        assert_eq!(session.resume(), None, "nothing to repeat");
        assert_eq!(session.client_said(initialize.clone()), []);
        assert_eq!(to_server(session.reconnected("new", None)), sent_to("new"));

        // It comes while the next server is being found: before or after its connection is there.
        let mut session = new();
        session.lost();
        session.reconnected("new", None);
        assert_eq!(to_server(session.client_said(initialize.clone())), sent_to("new"));

        // It was for a server that went away: written or not, the next one answers.
        let mut session = new();
        assert_eq!(to_server(session.client_said(initialize.clone())), sent_to("old"));
        assert_eq!(session.lost(), Vec::<String>::new());
        assert_eq!(session.resume(), None);
        assert_eq!(to_server(session.reconnected("new", None)), sent_to("new"));
        assert!(session.server_said(answer(json!(0), json!({ "capabilities": {} }))).is_some());
        // Answered: from now on the bridge repeats it by itself.
        session.lost();
        assert_eq!(session.resume().map(|resume| resume.initialize), Some(json!({})));
        assert_eq!(session.reconnected("newer", None), [], "it was told of no lists");
    }

    #[test]
    fn a_session_no_server_took_has_nothing_to_repeat() {
        let mut session = new();
        session.client_said(request(json!(0), "initialize", json!({})));
        let refused = rpc::error(&json!(0), rpc::FAILED, "The engine exited (code 3)").to_string();
        assert_eq!(session.server_said(refused.clone()), Some(refused));
        session.lost();
        assert_eq!(session.resume(), None);
        assert_eq!(session.reconnected("new", None), []);
        // The client may well try again.
        assert_eq!(to_server(session.client_said(request(json!(1), "initialize", json!({})))).len(), 1);
    }

    #[test]
    fn with_no_server_a_request_is_told_to_come_back_and_the_rest_is_dropped() {
        let mut session = begun();
        session.lost();
        assert_eq!(failed(to_client(session.client_said(call(1, "echo")))), [json!(1)]);
        assert_eq!(session.client_said(initialized().to_string()), []);
        session.reconnected("new", None);
        assert_eq!(session.lost(), Vec::<String>::new(), "it was answered");
    }

    #[test]
    fn a_batch_goes_on_as_the_messages_in_it() {
        let mut session = begun();
        let batch = format!("  [{},{},5,{}]", call(1, "echo"), json!({ "jsonrpc": "2.0", "method": "notifications/progress" }), call(2, "echo"));
        let sent = to_server(session.client_said(batch.clone()));
        assert_eq!(sent.iter().map(|(_, message)| message["id"].clone()).collect::<Vec<_>>(), [json!(1), Value::Null, json!(2)]);
        session.server_said(answer(json!(1), json!({})));
        assert_eq!(failed(session.lost()), [json!(2)]);
        assert_eq!(failed(to_client(session.client_said(batch))), [json!(1), json!(2)]);
    }

    #[test]
    fn a_request_the_client_gave_up_on_is_not_answered() {
        let mut session = begun();
        session.client_said(call(1, "echo"));
        session.client_said(call(2, "echo"));
        assert_eq!(to_server(session.client_said(protocol::cancelled(&json!(1), "Esc").to_string())).len(), 1, "the server hears so");
        assert_eq!(failed(session.lost()), [json!(2)]);
    }

    #[test]
    fn what_is_not_json_goes_on_to_be_refused_by_the_server() {
        assert_eq!(new().client_said("{ not json".to_string()), [Write::Server { to: "old", line: "{ not json".into(), request: None }]);
    }

    #[test]
    fn questions_still_open_are_withdrawn_when_their_server_goes() {
        let mut session = begun();
        let ask = |session: &mut Session<&'static str>, id: u64| session.server_said(request(json!(id), "elicitation/create", json!({})));
        for id in [7, 8, 9] {
            assert!(ask(&mut session, id).is_some());
        }
        // One answered, one withdrawn by the server.
        assert_eq!(to_server(session.client_said(answer(json!(7), json!({ "action": "accept" })))).len(), 1);
        assert!(session.server_said(protocol::cancelled(&json!(8), "no longer").to_string()).is_some());
        let told: Vec<Value> = session.lost().iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!((&told[0]["method"], &told[0]["params"]["requestId"]), (&json!("notifications/cancelled"), &json!(9)));
        // An answer that was on its way isn't for the next server.
        session.reconnected("new", None);
        assert_eq!(session.client_said(answer(json!(9), json!({ "action": "accept" }))), []);
    }

    // Where the session is, and on which server.

    fn places(session: &Session<&'static str>) -> Vec<Value> {
        session.resume().unwrap().places
    }

    #[test]
    fn a_session_is_brought_back_to_where_it_was_saying_which_server_that_was() {
        let mut session = begun();
        assert_eq!(places(&session), [json!({})], "it only connected: nothing it had is gone");
        let shared = json!({ "name": "shared", "instance": "one" });
        moved(&mut session, shared.clone());
        assert_eq!(places(&session), std::slice::from_ref(&shared));
        // To the workspace it moved to, last: it is there that it goes on.
        let private = json!({ "name": "w1", "instance": "one" });
        moved(&mut session, private.clone());
        assert_eq!(places(&session), [shared.clone(), private]);
        moved(&mut session, shared.clone());
        assert_eq!(places(&session), [shared]);
        // It let go of the app: nothing there is its any more.
        moved(&mut session, json!({ "name": "shared" }));
        assert_eq!(places(&session), [json!({})]);
    }

    #[test]
    fn the_client_hears_that_its_lists_may_have_changed_unless_the_server_is_the_same() {
        let tools = [Write::Client(protocol::list_changed("tools").to_string())];
        let mut session = begun();
        moved(&mut session, json!({ "name": "shared", "instance": "one" }));
        assert_eq!(session.reconnected("again", Some(&json!({ "workspace": "shared", "instance": "one" }))), []);
        assert_eq!(session.reconnected("new", Some(&json!({ "workspace": "shared", "instance": "two" }))), tools, "of the prompts it was told nothing");
        // It isn't known to be the same.
        for unknown in [None, Some(&json!({ "workspace": "shared" }))] {
            assert_eq!(begun().reconnected("new", unknown), tools);
        }
        moved(&mut session, json!({ "name": "w1", "instance": "two" }));
        assert_eq!(session.reconnected("again", Some(&json!({ "workspace": "w1", "instance": "two" }))), []);
    }

    /// A server of an earlier version doesn't say which one it is: only a private workspace is asked for.
    #[test]
    fn a_server_that_does_not_say_which_one_it_is_is_asked_what_it_was_before() {
        let mut session = begun();
        moved(&mut session, json!({ "name": "w1" }));
        assert_eq!(places(&session), [json!({ "name": "w1" })]);
        // The next server didn't take it there.
        session.lost();
        session.reconnected("new", Some(&json!({ "workspace": "shared" })));
        assert_eq!((session.workspace(), places(&session)), (None, vec![json!({})]));
    }

    /// The server goes too while it is putting the session back: it says nothing, or that its private
    /// engine didn't come up. What it would have told the session goes with it.
    #[test]
    fn a_session_is_brought_to_its_workspace_until_it_has_heard_that_it_is_elsewhere() {
        for answer in [None, Some(json!({ "workspace": "shared", "instance": "two" }))] {
            let mut session = begun();
            let private = json!({ "name": "w1", "instance": "one" });
            moved(&mut session, private.clone());
            session.lost();
            session.reconnected("new", answer.as_ref());
            assert_eq!(places(&session), [private], "the next server is asked for it too");
            // It has heard so, and gone on.
            moved(&mut session, json!({ "name": "shared", "instance": "two.1" }));
            assert_eq!((session.workspace(), places(&session)), (None, vec![json!({ "name": "shared", "instance": "two.1" })]));
        }
    }

    #[test]
    fn a_session_is_told_once_what_it_lost_however_often_the_connection_goes() {
        let mut session = begun();
        moved(&mut session, json!({ "name": "shared", "instance": "one" }));
        moved(&mut session, json!({ "name": "w1", "instance": "one" }));
        session.lost();
        session.reconnected("new", Some(&json!({ "workspace": "w1", "instance": "two" })));
        // Its workspace is on the new server now. It hasn't gone back to the shared engine, to hear
        // that what it had there is gone.
        let shared = json!({ "name": "shared", "instance": "one" });
        assert_eq!(places(&session), [shared, json!({ "name": "w1", "instance": "two" })]);
        moved(&mut session, json!({ "name": "shared", "instance": "two" }));
        assert_eq!(places(&session), [json!({ "name": "shared", "instance": "two" })]);
    }
}
