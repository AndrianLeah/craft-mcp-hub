//! The tests: what an AI client and the person using the hub see, through `crafthub serve` and
//! `crafthub connect` as clients use them.

use crate::support::{
    arg, content, initialize_request, kill_hard, let_go_of, log, server_starts, text, text_json, told_another_is_working, wait_for, Raw, Session, TestHub,
};
use crafthub::protocol;
use serde_json::{json, Value};
use std::time::Duration;
use std::{fs, thread};

pub type Test = (&'static str, fn());

pub const ALL: &[Test] = &[
    ("two_sessions_share_one_engine", two_sessions_share_one_engine),
    ("the_status_document_is_spelled_as_ever", the_status_document_is_spelled_as_ever),
    ("a_second_server_for_the_same_app_ends_at_once", a_second_server_for_the_same_app_ends_at_once),
    ("progress_reaches_the_session_that_asked", progress_reaches_the_session_that_asked),
    ("notifications_reach_every_session", notifications_reach_every_session),
    ("the_token_is_required", the_token_is_required),
    ("a_crashed_engine_is_restarted", a_crashed_engine_is_restarted),
    ("an_engine_that_exits_between_requests_waits_for_the_next_one", an_engine_that_exits_between_requests_waits_for_the_next_one),
    ("the_bridge_reconnects_when_the_server_restarts", the_bridge_reconnects_when_the_server_restarts),
    ("the_bridge_follows_the_server_to_another_port", the_bridge_follows_the_server_to_another_port),
    ("the_engine_gets_the_folders_it_may_use", the_engine_gets_the_folders_it_may_use),
    ("an_engines_questions_reach_the_session_they_are_for", an_engines_questions_reach_the_session_they_are_for),
    ("an_older_client_gets_its_own_protocol_version", an_older_client_gets_its_own_protocol_version),
    ("a_session_is_told_once_that_another_is_working", a_session_is_told_once_that_another_is_working),
];

fn rendezvous(id: &str, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "rendezvous", "arguments": { "text": text } } })
}

fn two_sessions_share_one_engine() {
    let hub = TestHub::new("two_sessions_share_one_engine");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    let init_a = a.initialize("client-a");
    let mut b = hub.connect("fake");
    let init_b = b.initialize("client-b");
    // Both hear the engine's own answer to initialize, with the hub's word on libraries added.
    assert_eq!(init_a["serverInfo"]["name"], "fake-engine");
    assert_eq!(init_a, init_b);
    assert!(init_a["instructions"].as_str().is_some_and(|text| text.contains("library_open")), "{init_a}");

    // The engine's tools, then the hub's library and workspace tools.
    let tools = a.call("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"].as_array().expect("a list of tools").iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "echo",
            "rendezvous",
            "announce",
            "crash",
            "library_list",
            "library_open",
            "library_close",
            "workspace_list",
            "workspace_open",
            "workspace_leave",
            "app_release"
        ]
    );

    // b starts working once a has: it is told so once, then goes on. Then a, whose next call comes
    // while b works, is told too. (Finished calls, so each one's work has reached the server; and
    // both told before the requests below, which would otherwise be answered with the notice.)
    a.tool("echo", json!({ "text": "working" }));
    told_another_is_working(&mut b);
    assert_eq!(b.tool("echo", json!({ "text": "working too" }))["isError"], false);
    told_another_is_working(&mut a);

    // The same id from both sessions at once. The engine sees two different ids, and each answer
    // goes back to the session that asked, under the id it asked with. (The engine keeps both
    // answers until it has both requests, then answers the later one first.)
    a.send(&rendezvous("same", "from a"));
    b.send(&rendezvous("same", "from b"));
    let answer_a = a.answer(&json!("same"));
    let answer_b = b.answer(&json!("same"));
    let (seen_a, seen_b) = (content(&answer_a["result"]), content(&answer_b["result"]));
    assert_eq!(seen_a["text"], "from a", "{answer_a}");
    assert_eq!(seen_b["text"], "from b", "{answer_b}");
    assert_ne!(seen_a["engineId"], seen_b["engineId"]);
    assert_ne!(seen_a["engineId"], "same");

    // One engine for both.
    assert_eq!(seen_a["pid"], seen_b["pid"]);
    assert_eq!(hub.engine_starts().len(), 1);
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["sessions"], 2, "{status}");
    assert_eq!(status["engine"]["restarts"], 0, "{status}");
    let mut names: Vec<&str> = status["sessionNames"].as_array().expect("session names").iter().filter_map(Value::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["client-a 1.0", "client-b 1.0"]);
    // Who uses the engine, for the panel's map: each chat's client, neither working now.
    let mut chats: Vec<(String, bool, bool)> = status["chats"]
        .as_array()
        .expect("the chats")
        .iter()
        .map(|chat| (chat["client"].as_str().unwrap_or_default().to_string(), chat["working"] == true, chat["idleFor"].is_u64()))
        .collect();
    chats.sort();
    assert_eq!(chats, [("client-a 1.0".to_string(), false, true), ("client-b 1.0".to_string(), false, true)]);
    // And the work asked of it in the last hour: the four calls that reached the engine (the two
    // answered with the notice didn't).
    let activity = status["activity"].as_array().expect("the activity");
    assert_eq!(activity.len(), 60);
    assert_eq!(activity.iter().filter_map(Value::as_u64).sum::<u64>(), 4, "{status}");
}

/// A status with what changes from run to run told only by its kind: a number there is becomes 1,
/// and texts that hold paths, versions or names of the system become a word.
fn told_by_kind(status: &Value) -> Value {
    let some = |text: &str, word: &str| if text.is_empty() { json!("") } else { json!(word) };
    match status {
        Value::Array(items) => items.iter().map(told_by_kind).collect(),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| {
                    let told = match (key.as_str(), value) {
                        ("pid" | "port" | "memory" | "startedAt" | "control", Value::Number(n)) => json!(u64::from(n.as_u64() != Some(0))),
                        ("idleFor", Value::Number(_)) => json!(1),
                        ("activity", Value::Array(minutes)) => json!([minutes.len(), minutes.iter().filter_map(Value::as_u64).sum::<u64>()]),
                        ("command" | "open", Value::String(text)) => some(text, "a command line"),
                        ("version", Value::String(text)) => some(text, "a version"),
                        ("lastError", Value::String(text)) => some(text, "an error"),
                        ("stderrTail", Value::Array(lines)) => json!(lines.len()),
                        ("programs", Value::Array(programs)) => programs
                            .iter()
                            .take(1)
                            .map(told_by_kind)
                            .map(|mut program| {
                                program["name"] = some(program["name"].as_str().unwrap_or(""), "a program");
                                program
                            })
                            .collect(),
                        _ => told_by_kind(value),
                    };
                    (key.clone(), told)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Servers and panels of different versions run side by side after an update, so the status keeps
/// its keys, their order and what each holds.
fn the_status_document_is_spelled_as_ever() {
    let hub = TestHub::new("the_status_document_is_spelled_as_ever");
    let (port, live_port, _) = hub.add_live_app("fake");
    hub.engines_start_a_child();
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    b.tool("workspace_open", json!({}));
    a.tool("echo", json!({ "text": "hi" }));
    // (What a session has just been answered may not count for a moment yet.)
    let programs = |status: &Value| {
        let holds_some = |at: &str| status.pointer(at).and_then(Value::as_u64).is_some_and(|memory| memory > 0);
        holds_some("/engine/programs/0/memory") && holds_some("/workspaces/0/programs/0/memory") && status["requests"] != 0
    };
    let status = hub.wait_for_server(port, "both engines' programs", programs);
    assert_eq!(told_by_kind(&status).to_string(), STATUS, "{status}");
    let listed = text_json(&b.tool("workspace_list", json!({})));
    assert_eq!(told_by_kind(&listed).to_string(), WORKSPACES, "{listed}");

    let mut live = hub.connect("fake-live");
    live.initialize("client-a");
    let status = hub.wait_for_server(live_port, "the live server", |status| status["engine"]["state"] == "idle" && status["sessions"] == 1);
    assert_eq!(told_by_kind(&status).to_string(), LIVE_STATUS, "{status}");
}

const STATUS: &str = concat!(
    r#"{"app":"fake","port":1,"pid":1,"memory":1,"version":"a version","startedAt":1,"#,
    r#""engine":{"state":"ready","pid":1,"startedAt":1,"restarts":0,"server":"fake-engine 1.0","command":"a command line","#,
    r#""idleStop":600,"quietStop":1800,"memory":1,"programs":[{"pid":1,"name":"a program","memory":1,"startedAt":1}]},"#,
    r#""library":null,"sessions":2,"sessionNames":["client-a 1.0","client-b 1.0"],"chats":[{"client":"client-a 1.0","working":false,"idleFor":1}],"#,
    r#""requests":1,"activity":[60,1],"pending":0,"lastError":"","stderrTail":1,"#,
    r#""workspaces":[{"name":"w1","state":"ready","pid":1,"startedAt":1,"sessions":1,"library":null,"#,
    r#""chats":[{"client":"client-b 1.0","working":false,"idleFor":null}],"memory":1,"programs":[{"pid":1,"name":"a program","memory":1,"startedAt":1}]}],"#,
    r#""live":null}"#
);

const WORKSPACES: &str = concat!(
    r#"{"current":"w1","workspaces":[{"name":"shared","state":"ready","pid":1,"startedAt":1,"sessions":1,"library":null},"#,
    r#"{"name":"w1","state":"ready","pid":1,"startedAt":1,"sessions":1,"library":null}]}"#
);

const LIVE_STATUS: &str = concat!(
    r#"{"app":"fake-live","port":1,"pid":1,"memory":1,"version":"a version","startedAt":1,"#,
    r#""engine":{"state":"idle","pid":0,"startedAt":1,"restarts":0,"server":"","command":"a command line","#,
    r#""idleStop":600,"quietStop":1800,"memory":0,"programs":[]},"#,
    r#""library":null,"sessions":1,"sessionNames":["client-a 1.0"],"chats":[{"client":"client-a 1.0","working":false,"idleFor":null}],"#,
    r#""requests":0,"activity":[60,0],"pending":0,"lastError":"an error","stderrTail":1,"workspaces":[],"#,
    r#""live":{"control":1,"appOpen":false,"open":"a command line"}}"#
);

fn a_second_server_for_the_same_app_ends_at_once() {
    let hub = TestHub::new("a_second_server_for_the_same_app_ends_at_once");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let first = hub.status(port).expect("the server answers")["pid"].clone();

    // Sessions that start at the same moment may each start a server, as this one is started
    // here. It ends at once: it doesn't wait for the port and take it over when the first one
    // stops, even after the app was turned off.
    hub.run(&["serve", "fake"]);
    let log = log(&hub, "fake");
    assert!(log.contains("already serves fake"), "{log}");
    // The first server and its engine carry on.
    assert_eq!(hub.status(port).expect("the server answers")["pid"], first);
    assert_eq!(content(&a.tool("echo", json!({ "text": "still here" })))["text"], "still here");
    assert_eq!(hub.engine_starts().len(), 1);
}

fn echo_with_progress(session: &mut Session, token: Value, steps: u64) -> Value {
    let id = session.request("tools/call", json!({ "name": "echo", "arguments": { "text": "working", "steps": steps }, "_meta": { "progressToken": token } }));
    session.answer(&id)
}

fn progress_reaches_the_session_that_asked() {
    let hub = TestHub::new("progress_reaches_the_session_that_asked");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");

    // Each session's progress comes back under the token it gave (the engine saw another one),
    // before the answer.
    let answer = echo_with_progress(&mut a, json!("token-a"), 3);
    assert!(answer.get("result").is_some(), "{answer}");
    told_another_is_working(&mut b);
    let answer = echo_with_progress(&mut b, json!(42), 2);
    assert!(answer.get("result").is_some(), "{answer}");

    // Progress sent to the wrong session would have arrived before that session's next answer.
    a.tool("echo", json!({ "text": "anything else?" }));
    let progress_a = a.notifications("notifications/progress");
    let progress_b = b.notifications("notifications/progress");
    assert_eq!(progress_a.len(), 3, "{progress_a:?}");
    assert_eq!(progress_b.len(), 2, "{progress_b:?}");
    for (step, progress) in progress_a.iter().enumerate() {
        assert_eq!(progress["params"]["progressToken"], "token-a");
        assert_eq!(progress["params"]["progress"], step as u64 + 1);
    }
    assert!(progress_b.iter().all(|progress| progress["params"]["progressToken"] == 42), "{progress_b:?}");
}

fn notifications_reach_every_session() {
    let hub = TestHub::new("notifications_reach_every_session");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    // Connected, but it hasn't finished the handshake: the engine's notifications aren't for it yet.
    let mut c = hub.connect("fake");

    a.tool("announce", json!({ "text": "hello, everyone" }));
    for session in [&mut a, &mut b] {
        session.expect("the announcement", |message| message["method"] == "notifications/message" && message["params"]["data"] == "hello, everyone");
    }
    // A notification sent its way would have arrived before this answer.
    let pong = c.call("ping", json!({}));
    assert!(pong.get("result").is_some(), "{pong}");
    assert_eq!(c.unclaimed(), Vec::<Value>::new());
}

fn the_token_is_required() {
    let hub = TestHub::new("the_token_is_required");
    let port = hub.add_app("fake");
    // Another hub, with a token of its own, set up for the same port before the first one's
    // server takes it.
    let other = TestHub::new("the_token_is_required-other");
    other.add_app_at("fake", port);
    let mut a = hub.connect("fake");
    a.initialize("client-a");

    // Another token: the server's proof isn't made with it, and one made with it is refused. The
    // connection is closed.
    let mut wrong = Raw::open(port).expect("the server takes connections");
    assert!(!wrong.greet(&"0".repeat(64)));
    wrong.send(&protocol::proof(&"0".repeat(64)));
    assert_eq!(wrong.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(wrong.read(), None);

    // MCP straight away, without a greeting: the same.
    let mut none = Raw::open(port).expect("the server takes connections");
    none.send(&initialize_request(json!(1), "raw"));
    assert_eq!(none.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(none.read(), None);

    // Nor is the token itself taken, as it was up to 1.3.0: this hub never was of those versions.
    let token = hub.token().expect("the hub has a token");
    let mut earlier = Raw::open(port).expect("the server takes connections");
    earlier.send(&protocol::earlier_hello(&token));
    assert_eq!(earlier.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(earlier.read(), None);

    // The token is all it takes.
    let mut right = Raw::open(port).expect("the server takes connections");
    assert!(right.greet(&token));
    right.send(&initialize_request(json!(1), "raw"));
    let answer = right.answer(&json!(1)).expect("an answer");
    assert_eq!(answer["result"]["serverInfo"]["name"], "fake-engine", "{answer}");

    // A bridge of the other hub is turned away, and says why.
    let said = other.run_failing(&["connect", "fake"]);
    assert!(said.contains("token differs"), "{said}");
}

fn a_crashed_engine_is_restarted() {
    let hub = TestHub::new("a_crashed_engine_is_restarted");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("echo", json!({ "text": "before" }));

    // The engine dies halfway through a request: the session hears it at once.
    let answer = a.call("tools/call", json!({ "name": "crash", "arguments": {} }));
    assert_eq!(answer["error"]["code"], -32000, "{answer}");

    // The server starts it again, and the same session carries on with the new one.
    hub.wait_for_server(port, "the engine to restart", |status| status["engine"]["state"] == "ready" && status["engine"]["restarts"] == 1);
    assert_eq!(content(&a.tool("echo", json!({ "text": "after" })))["text"], "after");
    assert_eq!(hub.engine_starts().len(), 2);
}

/// An app's updater closes its engine while nobody is using it: started again at once, the engine
/// would hold the app's files while the update replaces them. It starts on the next request.
fn an_engine_that_exits_between_requests_waits_for_the_next_one() {
    let hub = TestHub::new("an_engine_that_exits_between_requests_waits_for_the_next_one");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let before = content(&a.tool("echo", json!({ "text": "before" })))["pid"].clone();

    kill_hard(before.as_u64().expect("the engine said its process id"));
    let status = hub.wait_for_server(port, "the engine to rest", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
    assert_eq!(status["engine"]["restarts"], 0, "{status}");
    // Longer than the pause before a failed engine's first restart.
    thread::sleep(Duration::from_secs(3));
    assert_eq!(hub.engine_starts().len(), 1, "nothing started it again");

    // The next request starts it. The session's documents went with the engine that exited: it
    // hears so once, then the new engine answers it.
    let told = a.tool("echo", json!({ "text": "where was I?" }));
    assert_eq!(told["isError"], true, "{told}");
    assert_eq!(text(&told), "The fake engine exited on its own: documents that were open in it are gone. Send the call again to go on.");
    assert_eq!(content(&a.tool("echo", json!({ "text": "after" })))["text"], "after");
    assert_eq!(hub.engine_starts().len(), 2);
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["engine"]["restarts"], 0, "a start on request is a wake-up, not a restart: {status}");
}

fn the_bridge_reconnects_when_the_server_restarts() {
    let hub = TestHub::new("the_bridge_reconnects_when_the_server_restarts");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");

    // A request the engine is holding when the server goes away is answered, not left hanging.
    let held = a.request("tools/call", json!({ "name": "rendezvous", "arguments": { "text": "nobody comes" } }));
    hub.wait_for_server(port, "the request to reach the engine", |status| status["pending"] == 1);
    hub.run(&["restart", "fake"]);
    let answer = a.answer(&held);
    assert!(answer["error"]["message"].as_str().is_some_and(|message| message.contains("restarted")), "{answer}");

    // The bridge finds the new server and does the handshake again by itself.
    let after = hub.wait_for_server(port, "the bridge to reconnect", |status| status["sessions"] == 1);
    assert_eq!(server_starts(&hub, "fake"), 2);
    assert_eq!(after["sessionNames"], json!(["client-a 1.0"]));
    // Until the bridge has its new connection in hand, a request is told to come back shortly.
    let result = wait_for("the session to work again", || {
        let answer = a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "again" } }));
        answer.get("result").filter(|result| result["isError"] == false).cloned()
    });
    assert_eq!(content(&result)["text"], "again");
    assert_eq!(hub.engine_starts().len(), 2);
    // The client sent one initialize; it never sees the bridge's own.
    assert!(a.unclaimed().iter().all(|message| message.get("result").is_none()), "{:?}", a.unclaimed());
}

fn the_bridge_follows_the_server_to_another_port() {
    let hub = TestHub::new("the_bridge_follows_the_server_to_another_port");
    let old = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");

    // The person moves the app to another port while a session is open.
    let new = hub.move_app("fake");
    assert!(let_go_of(old), "the server still runs on its old port");
    // The bridge looks the port up again, finds the server there and does the handshake again.
    hub.wait_for_server(new, "the bridge to reconnect on the new port", |status| status["sessions"] == 1);
    let result =
        wait_for("the session to work again", || a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "moved" } })).get("result").cloned());
    assert_eq!(content(&result)["text"], "moved");
}

fn the_engine_gets_the_folders_it_may_use() {
    let hub = TestHub::new("the_engine_gets_the_folders_it_may_use");
    hub.add_app("fake");
    // `check` starts the server and makes a full round trip through it.
    let checked = hub.run(&["check", "fake"]);
    assert!(checked.contains("OK") && checked.contains("11 tools") && checked.contains("fake-engine 1.0"), "{checked}");
    // Until folders are chosen: any file, so no folder options, as when its tool runs on its own.
    assert_eq!(hub.engine_args(), ["mcp"]);

    // Two folders: the server restarts with both, each for reading and for writing.
    let (one, two) = (hub.user.join("One"), hub.user.join("Two"));
    for folder in [&one, &two] {
        fs::create_dir_all(folder).unwrap();
    }
    let (one, two) = (arg(&one), arg(&two));
    hub.run(&["root", "fake", one, two]);
    assert_eq!(
        hub.engine_args(),
        ["mcp", "--automation-read-root", one, "--automation-read-root", two, "--automation-write-root", one, "--automation-write-root", two]
    );

    // No restriction: no folder options at all.
    hub.run(&["root", "fake", "--anywhere"]);
    assert_eq!(hub.engine_args(), ["mcp"]);
    assert_eq!(hub.engine_starts().len(), 3);
}

/// What an engine asks its client goes to the session whose request it is working on, or is
/// refused saying why; what it may ask the hub itself (its folders, a ping) the hub answers.
fn an_engines_questions_reach_the_session_they_are_for() {
    let hub = TestHub::new("an_engines_questions_reach_the_session_they_are_for");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize_with("client-a", json!({ "sampling": {} }));
    let mut b = hub.connect("fake");
    b.initialize("client-b");

    let sampling = json!({ "messages": [{ "role": "user", "content": { "type": "text", "text": "Say hi" } }], "maxTokens": 10 });
    let call = a.request("tools/call", json!({ "name": "ask", "arguments": { "method": "sampling/createMessage", "params": sampling } }));
    let asked = a.expect("the engine's question", |message| message["method"] == "sampling/createMessage");
    assert_eq!(asked["params"]["messages"][0]["content"]["text"], "Say hi", "{asked}");
    a.send(
        &json!({ "jsonrpc": "2.0", "id": asked["id"], "result": { "role": "assistant", "content": { "type": "text", "text": "hi from a" }, "model": "test" } }),
    );
    let answered = a.answer(&call);
    assert_eq!(content(&answered["result"])["result"]["content"]["text"], "hi from a", "{answered}");

    // A session that can't answer such a question isn't asked it: the engine hears why.
    told_another_is_working(&mut b);
    let refused = b.tool("ask", json!({ "method": "sampling/createMessage", "params": sampling }));
    assert!(content(&refused)["error"]["message"].as_str().is_some_and(|why| why.contains("did not declare sampling")), "{refused}");
    assert_eq!(b.notifications("sampling/createMessage"), Vec::<Value>::new());

    // The folders it may use, and a ping, are the hub's to answer.
    let roots = b.tool("ask", json!({ "method": "roots/list" }));
    assert_eq!(content(&roots)["result"], json!({ "roots": [] }), "{roots}");
    let pong = b.tool("ask", json!({ "method": "ping" }));
    assert_eq!(content(&pong)["result"], json!({}), "{pong}");
}

fn an_older_client_gets_its_own_protocol_version() {
    let hub = TestHub::new("an_older_client_gets_its_own_protocol_version");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    let older = a.call("initialize", json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "older", "version": "1.0" } }));
    assert_eq!(older["result"]["protocolVersion"], "2025-03-26", "{older}");
    let mut b = hub.connect("fake");
    let current = b.call("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "current", "version": "1.0" } }));
    assert_eq!(current["result"]["protocolVersion"], "2025-06-18", "{current}");
}

fn a_session_is_told_once_that_another_is_working() {
    let hub = TestHub::new("a_session_is_told_once_that_another_is_working");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    let first = content(&a.tool("echo", json!({ "text": "working" })))["pid"].clone();

    // b starts while a has just worked: it is told who, and what to ask the user.
    let told = told_another_is_working(&mut b);
    assert_eq!(
        text(&told),
        "Another AI session (client-a) is working in fake right now, and shares its open documents, selection and undo history with you. Ask the \
         user whether to wait until it has finished, or to work apart on a private engine of your own (workspace_open). Then send the call again: \
         this notice comes only once."
    );
    // Once: the call sent again goes through, and so do the next ones, on the same engine.
    assert_eq!(content(&b.tool("echo", json!({ "text": "sharing, then" })))["pid"], first);
    assert_eq!(b.tool("echo", json!({ "text": "still sharing" }))["isError"], false);

    // Sessions that join a private workspace share it on purpose: no notice there.
    a.tool("workspace_open", json!({}));
    a.tool("echo", json!({ "text": "apart" }));
    b.tool("workspace_open", json!({ "name": "w1" }));
    assert_eq!(b.tool("echo", json!({ "text": "together" }))["isError"], false);

    // A session connected but never working doesn't count: the session that joins after it isn't
    // told anything.
    let mut c = hub.connect("fake");
    c.initialize("client-c");
    let mut d = hub.connect("fake");
    d.initialize("client-d");
    assert_eq!(d.tool("echo", json!({ "text": "alone" }))["isError"], false);
    drop(c);
}
