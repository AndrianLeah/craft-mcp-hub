//! The bridge when its server goes away, or can't be there at all: what its client is told, and how
//! its session goes on.

use crate::scenarios::Test;
use crate::support::{kill_hard, use_test_client, wait_for, Session, TestHub};
use serde_json::{json, Value};
use std::fs;
use std::time::{Duration, Instant};

pub const ALL: &[Test] = &[
    ("every_request_of_a_batch_is_answered_also_when_the_server_goes", every_request_of_a_batch_is_answered_also_when_the_server_goes),
    ("a_question_left_open_when_the_server_goes_is_withdrawn", a_question_left_open_when_the_server_goes_is_withdrawn),
    ("a_chat_with_an_app_that_was_uninstalled_is_told_so_at_once", a_chat_with_an_app_that_was_uninstalled_is_told_so_at_once),
];

fn call(id: &str, tool: &str, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": { "text": text } } })
}

fn error_of(answer: &Value) -> &str {
    answer["error"]["message"].as_str().unwrap_or_default()
}

/// Calls echo until the session works again, as while its bridge reconnects it is told to try again.
fn echo_once_back(session: &mut Session) -> Value {
    wait_for("the session to work again", || session.call("tools/call", json!({ "name": "echo", "arguments": { "text": "back" } })).get("result").cloned())
}

/// Only MCP 2025-03-26 has batches: each of its requests is one that must be answered, by the engine
/// or, when the server goes, by the bridge.
fn every_request_of_a_batch_is_answered_also_when_the_server_goes() {
    let hub = TestHub::new("every_request_of_a_batch_is_answered_also_when_the_server_goes");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.send(&json!([call("first", "echo", "one"), { "jsonrpc": "2.0", "method": "notifications/progress" }, call("held", "rendezvous", "nobody comes")]));
    assert_eq!(a.answer(&json!("first"))["result"]["structuredContent"]["text"], "one");
    let status = hub.wait_for_server(port, "the other request to reach the engine", |status| status["pending"] == 1);

    kill_hard(status["pid"].as_u64().unwrap());
    let lost = a.answer(&json!("held"));
    assert!(error_of(&lost).contains("lost during"), "{lost}");
    // The bridge has no server now: it starts one only after 2 seconds.
    a.send(&json!([call("early-1", "echo", "x"), call("early-2", "echo", "y")]));
    for id in ["early-1", "early-2"] {
        let answer = a.answer(&json!(id));
        assert!(error_of(&answer).contains("try again"), "{answer}");
    }
    echo_once_back(&mut a);
}

/// A question an engine put to the person stays on their screen until it is withdrawn, and the new
/// server would take no notice of their answer.
fn a_question_left_open_when_the_server_goes_is_withdrawn() {
    let hub = TestHub::new("a_question_left_open_when_the_server_goes_is_withdrawn");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize_with("client-a", json!({ "sampling": {} }));
    let ask = |a: &mut Session| {
        a.request("tools/call", json!({ "name": "ask", "arguments": { "method": "sampling/createMessage", "params": { "messages": [], "maxTokens": 10 } } }));
        a.expect("the engine's question", |message| message["method"] == "sampling/createMessage")["id"].clone()
    };
    // One that is answered is nobody's to withdraw.
    let answered = ask(&mut a);
    a.send(&json!({ "jsonrpc": "2.0", "id": answered, "result": { "role": "assistant", "content": { "type": "text", "text": "hi" }, "model": "test" } }));
    let open = ask(&mut a);

    hub.run(&["restart", "fake"]);
    let withdrawn = a.expect("the question to be withdrawn", |message| message["method"] == "notifications/cancelled");
    assert_eq!(withdrawn["params"]["requestId"], open, "{withdrawn}");
    echo_once_back(&mut a);
    assert_eq!(a.notifications("notifications/cancelled"), Vec::<Value>::new());
}

/// Still registered in the clients, as nothing told the hub that the app was uninstalled: each new
/// chat used to wait 20 seconds for a server that had ended at once, and wasn't told why.
fn a_chat_with_an_app_that_was_uninstalled_is_told_so_at_once() {
    let hub = TestHub::new("a_chat_with_an_app_that_was_uninstalled_is_told_so_at_once");
    let tool = hub.user.join(format!("own-tool{}", std::env::consts::EXE_SUFFIX));
    fs::copy(hub.engine(), &tool).unwrap();
    hub.add_app_with_tool("fake", &tool, "figcraft");
    fs::remove_file(&tool).unwrap();
    for id in ["fake", "fake-live"] {
        let began = Instant::now();
        let said = hub.run_failing(&["connect", id]);
        assert!(said.contains("is not installed"), "{said}");
        assert!(began.elapsed() < Duration::from_secs(10), "{id} waited {:?}", began.elapsed());
    }
}
