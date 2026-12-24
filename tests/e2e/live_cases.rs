//! Live servers: the ones that work in the app the person has open. When they open it, what they do
//! while it is closed or keeps agents out, and what they leave alone.

use crate::scenarios::Test;
use crate::support::{arg, content, let_go_of, listed, servers_in, text, told_another_is_working, use_test_client, TestHub};
use serde_json::{json, Value};
use std::time::Duration;
use std::{fs, thread};

pub const ALL: &[Test] = &[
    ("a_tool_with_the_agent_link_stays_windowless", a_tool_with_the_agent_link_stays_windowless),
    ("a_tool_that_hangs_on_its_help_is_started_as_before", a_tool_that_hangs_on_its_help_is_started_as_before),
    ("a_live_server_with_the_agent_link_works_in_the_window", a_live_server_with_the_agent_link_works_in_the_window),
    ("a_live_server_opens_the_app_only_for_work", a_live_server_opens_the_app_only_for_work),
    ("a_live_engine_started_without_a_window_starts_again_in_it", a_live_engine_started_without_a_window_starts_again_in_it),
    ("a_live_server_asks_the_person_to_let_agents_in", a_live_server_asks_the_person_to_let_agents_in),
    ("the_person_is_asked_once_for_all_the_calls_that_wait", the_person_is_asked_once_for_all_the_calls_that_wait),
    ("a_client_that_cant_ask_the_person_hears_what_to_turn_on", a_client_that_cant_ask_the_person_hears_what_to_turn_on),
    ("a_live_server_opens_the_app_when_a_command_needs_it", a_live_server_opens_the_app_when_a_command_needs_it),
    ("a_live_server_is_turned_on_and_off_on_its_own", a_live_server_is_turned_on_and_off_on_its_own),
    ("a_tool_that_outlives_its_app_does_not_reopen_it_for_lists", a_tool_that_outlives_its_app_does_not_reopen_it_for_lists),
    ("a_live_server_has_no_private_engines", a_live_server_has_no_private_engines),
];

/// FigCraft's tool keeps running when FigCraft is closed, and reaches it again on each call.
fn a_tool_that_outlives_its_app_does_not_reopen_it_for_lists() {
    let hub = TestHub::new("a_tool_that_outlives_its_app_does_not_reopen_it_for_lists");
    hub.engines_outlive_their_app();
    let (_, live_port, control) = hub.add_live_app("fake");
    let mut a = hub.connect("fake-live");
    a.initialize("client-a");
    a.tool("app_open", json!({}));
    hub.wait_for_server(live_port, "the engine", |status| status["engine"]["state"] == "ready");
    let tools = ["echo", "rendezvous", "announce", "crash", "app_open", "app_release"];
    assert_eq!(tool_names(&a.call("tools/list", json!({}))), tools);

    // Closed: the engine still runs, but lists are answered as before, without opening the app.
    hub.close_app(control);
    let status = hub.wait_for_server(live_port, "the app to be closed", |status| status["live"]["appOpen"] == false);
    assert_eq!(status["engine"]["state"], "ready", "{status}");
    assert_eq!(tool_names(&a.call("tools/list", json!({}))), tools);
    assert_eq!(a.call("prompts/list", json!({}))["result"], json!({ "prompts": [] }));
    let mut b = hub.connect("fake-live");
    assert_eq!(b.initialize("client-b")["serverInfo"]["name"], "fake-engine");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(hub.app_starts().len(), 1, "lists don't open the app");

    // A command opens it again, and the same engine reaches it.
    let echoed = b.tool("echo", json!({ "text": "back" }));
    assert_eq!(content(&echoed)["text"], "back", "{echoed}");
    assert_eq!(hub.app_starts().len(), 2);
    assert_eq!(hub.engine_starts().len(), 1);
}

fn a_live_server_is_turned_on_and_off_on_its_own() {
    let hub = TestHub::new("a_live_server_is_turned_on_and_off_on_its_own");
    let client_file = use_test_client(&hub);
    let (_, live_port, control) = hub.add_live_app("fake");

    // On: registered under its own name, next to (not instead of) the app's windowless server.
    hub.run(&["on", "fake-live"]);
    let servers = servers_in(&client_file);
    assert_eq!(servers["fake-live"]["args"], json!(["connect", "fake-live"]), "{servers}");
    assert_eq!(servers["fake"], Value::Null, "the app itself stays off: {servers}");
    // Its server runs, and the app isn't opened for that, nor for a full round trip.
    hub.wait_for_server(live_port, "the live server", |status| status["app"] == "fake-live" && status["engine"]["state"] == "idle");
    let checked = hub.run(&["check", "fake-live"]);
    assert!(checked.contains("OK") && checked.contains("2 tools"), "{checked}");
    assert!(hub.app_starts().is_empty());
    let shown = listed(&hub, "fake-live");
    assert_eq!(shown["state"], "Ready", "{shown}");
    assert_eq!(shown["liveOf"], "fake", "{shown}");
    assert_eq!(shown["control"], control, "{shown}");

    // Both at once, each turned off on its own.
    hub.run(&["on", "fake"]);
    hub.run(&["off", "fake-live"]);
    let servers = servers_in(&client_file);
    assert_eq!(servers["fake-live"], Value::Null, "{servers}");
    assert_eq!(servers["fake"]["args"], json!(["connect", "fake"]), "{servers}");
    assert!(let_go_of(live_port), "the live server still runs");

    // Removing the app forgets its live server too.
    hub.run(&["on", "fake-live"]);
    hub.run(&["remove", "fake"]);
    assert_eq!(servers_in(&client_file), json!({}));
    assert!(let_go_of(live_port), "the live server still runs");
    let said = hub.run_failing(&["on", "fake-live"]);
    assert!(said.contains("not an app the hub knows"), "{said}");
}

/// The names of the tools in a `tools/list` answer.
fn tool_names(answer: &Value) -> Vec<String> {
    answer["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of tools: {answer}"))
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .map(String::from)
        .collect()
}

fn a_live_server_opens_the_app_when_a_command_needs_it() {
    let hub = TestHub::new("a_live_server_opens_the_app_when_a_command_needs_it");
    let (_, live_port, control) = hub.add_live_app("fake");
    let docs = hub.user.join("Docs");
    fs::create_dir_all(&docs).unwrap();
    hub.run(&["root", "fake", arg(&docs)]);

    // The first session ever: the app is closed, and the tool can't start without it, so the
    // session is told to open it, and given app_open alone. Nothing is opened for connecting.
    let mut a = hub.connect("fake-live");
    let init = a.initialize("client-a");
    assert_eq!(init["serverInfo"]["name"], "fake-live", "{init}");
    assert_eq!(init["capabilities"]["tools"]["listChanged"], true, "{init}");
    assert!(init["instructions"].as_str().is_some_and(|text| text.contains("app_open") && text.contains("`fake`")), "{init}");
    assert_eq!(tool_names(&a.call("tools/list", json!({}))), ["app_open", "app_release"]);
    assert!(hub.app_starts().is_empty());
    assert!(hub.engine_starts().is_empty(), "the engine only ran long enough to find the app closed");

    // A command opens the app, with its control port and folders, and the engine attaches to it.
    let echoed = a.tool("echo", json!({ "text": "hello" }));
    assert_eq!(content(&echoed)["text"], "hello", "{echoed}");
    assert_eq!(content(&echoed)["attached"], control, "{echoed}");
    let opened = hub.app_starts();
    assert_eq!(opened.len(), 1);
    let docs = arg(&docs);
    let port = control.to_string();
    assert_eq!(opened[0]["args"], json!(["--control", port, "--automation-read-root", docs, "--automation-write-root", docs]));
    // The tool is not given the folders: attached, the app enforces its own.
    assert_eq!(hub.engine_args(), ["mcp", "--attach", port.as_str()]);
    // The engine's tools are not the ones the session was given: it hears so, and lists them again.
    a.expect("the tools to change", |message| message["method"] == "notifications/tools/list_changed");
    assert_eq!(tool_names(&a.call("tools/list", json!({}))), ["echo", "rendezvous", "announce", "crash", "app_open", "app_release"]);
    let status = hub.status(live_port).expect("the live server answers");
    assert_eq!(status["live"]["appOpen"], true, "{status}");
    assert_eq!(status["engine"]["state"], "ready", "{status}");

    // The person closes the app: that is no failure, and nothing opens it again on its own.
    hub.close_app(control);
    let status = hub.wait_for_server(live_port, "the engine to rest", |status| status["engine"]["state"] == "idle" && status["live"]["appOpen"] == false);
    assert_eq!(status["engine"]["restarts"], 0, "{status}");
    // Its tools are still listed, from the last time, and so is the engine's answer to initialize.
    assert_eq!(tool_names(&a.call("tools/list", json!({}))), ["echo", "rendezvous", "announce", "crash", "app_open", "app_release"]);
    let mut b = hub.connect("fake-live");
    let init_b = b.initialize("client-b");
    assert_eq!(init_b["serverInfo"]["name"], "fake-engine", "{init_b}");
    assert!(init_b["instructions"].as_str().is_some_and(|text| text.contains("Live hub server")), "{init_b}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(hub.app_starts().len(), 1, "listing and connecting don't open the app");

    // b starts working while a has just been: it is told so once, and the app isn't opened for that.
    told_another_is_working(&mut b);
    assert_eq!(hub.app_starts().len(), 1);
    // The next command opens it again.
    let echoed = b.tool("echo", json!({ "text": "again" }));
    assert_eq!(content(&echoed)["text"], "again", "{echoed}");
    assert_eq!(hub.app_starts().len(), 2);
    let opened = b.tool("app_open", json!({}));
    let said = opened["content"][0]["text"].as_str().unwrap_or_default();
    assert!(said.contains("was open already"), "{opened}");

    // The windowless server says where the app's live server is.
    let mut c = hub.connect("fake");
    let init_c = c.initialize("client-c");
    assert!(init_c["instructions"].as_str().is_some_and(|text| text.contains("`fake-live`")), "{init_c}");
}

fn a_live_server_with_the_agent_link_works_in_the_window() {
    let hub = TestHub::new("a_live_server_with_the_agent_link_works_in_the_window");
    let live_port = hub.add_window_app("fake");
    hub.let_agents_in(true);

    // A command opens the app plainly: a window started with a control port never accepts agents.
    let mut a = hub.connect("fake-live");
    a.initialize("client-a");
    let echoed = a.tool("echo", json!({ "text": "hello" }));
    assert_eq!(content(&echoed)["text"], "hello", "{echoed}");
    assert_eq!(content(&echoed)["window"], true, "the call went to the window: {echoed}");
    let opened = hub.app_starts();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0]["args"], json!([]));
    // The tool finds the window by itself, and is told to fail rather than work without one.
    assert_eq!(hub.engine_args()[..3], ["mcp", "--when-closed", "error"]);
    let status = hub.status(live_port).expect("the live server answers");
    assert_eq!(status["live"]["appOpen"], true, "{status}");
    // The doctor makes one call that reaches the app.
    let report = hub.run(&["doctor", "fake-live"]);
    assert!(report.contains("agent_folders reached the open app"), "{report}");

    // The person stops letting agents use the app: calls are refused, with what to turn on, and
    // never reach the tool, which would work without the window.
    hub.let_agents_in(false);
    let status = hub.wait_for_server(live_port, "the window to stop accepting agents", |status| status["live"]["appOpen"] == false);
    assert_eq!(status["engine"]["state"], "ready", "{status}");
    let refused = a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "no" } }));
    let why = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("Let AI agents use this window"), "{refused}");
    assert_eq!(hub.app_starts().len(), 1, "the app was open: it isn't opened again");
    let report = hub.run(&["doctor", "fake-live"]);
    assert!(report.contains("doesn't let agents use it"), "{report}");

    // And lets them again: the calls go to the window again.
    hub.let_agents_in(true);
    hub.wait_for_server(live_port, "the window to accept agents again", |status| status["live"]["appOpen"] == true);
    let echoed = a.tool("echo", json!({ "text": "again" }));
    assert_eq!(content(&echoed)["window"], true, "{echoed}");
}

/// Only work opens the app: a tool call, a read or a prompt. Nothing an AI client asks as it
/// connects does, such as the probe for a newer MCP that Claude Code sends before `initialize`:
/// with every app's live server on, opening an AI client would open every app.
fn a_live_server_opens_the_app_only_for_work() {
    let hub = TestHub::new("a_live_server_opens_the_app_only_for_work");
    let live_port = hub.add_window_app("fake");
    hub.let_agents_in(true);

    let mut a = hub.connect("fake-live");
    // The probe: a server of this MCP doesn't know it, which tells the client to use `initialize`.
    // The hub answers it itself, without the app or the engine.
    let probe = a.call("server/discover", json!({}));
    assert_eq!(probe["error"]["code"], -32601, "{probe}");
    assert!(hub.app_starts().is_empty(), "the probe opened the app");
    assert!(hub.engine_starts().is_empty(), "the probe started the engine");

    a.initialize("client-a");
    a.call("tools/list", json!({}));
    // A request that isn't work, unknown to the hub: the engine may answer it, the app isn't opened.
    let unknown = a.call("x/anything", json!({}));
    assert_eq!(unknown["error"]["code"], -32601, "{unknown}");
    assert!(hub.app_starts().is_empty(), "a request that isn't work opened the app");
    let status = hub.status(live_port).expect("the live server answers");
    assert_eq!(status["live"]["appOpen"], false, "{status}");

    // A tool call opens it, and works in its window.
    let echoed = a.tool("echo", json!({ "text": "hello" }));
    assert_eq!(content(&echoed)["window"], true, "{echoed}");
    assert_eq!(hub.app_starts().len(), 1);
}

fn a_live_server_asks_the_person_to_let_agents_in() {
    let hub = TestHub::new("a_live_server_asks_the_person_to_let_agents_in");
    let live_port = hub.add_window_app("fake");
    hub.let_agents_in(true);
    let mut a = hub.connect("fake-live");
    a.initialize_with("client-a", json!({ "elicitation": {} }));
    a.tool("echo", json!({ "text": "open" }));
    hub.let_agents_in(false);
    hub.wait_for_server(live_port, "the window to stop accepting agents", |status| status["live"]["appOpen"] == false);

    // The app is open and keeps agents out: the person is asked, through the session's client, to
    // let them in, and the call goes on once they have.
    let call = a.request("tools/call", json!({ "name": "echo", "arguments": { "text": "asked" } }));
    let asked = a.expect("the question to the person", |message| message["method"] == "elicitation/create");
    let question = asked["params"]["message"].as_str().unwrap_or_default();
    assert!(question.contains("Let AI agents use this window"), "{asked}");
    hub.let_agents_in(true);
    a.send(&json!({ "jsonrpc": "2.0", "id": asked["id"], "result": { "action": "accept", "content": {} } }));
    let answer = a.answer(&call);
    assert_eq!(content(&answer["result"])["window"], true, "{answer}");

    // Declined: the call is refused, with what to turn on.
    hub.let_agents_in(false);
    hub.wait_for_server(live_port, "the window to stop accepting agents", |status| status["live"]["appOpen"] == false);
    let call = a.request("tools/call", json!({ "name": "echo", "arguments": { "text": "declined" } }));
    let asked = a.expect("the question to the person", |message| message["method"] == "elicitation/create");
    a.send(&json!({ "jsonrpc": "2.0", "id": asked["id"], "result": { "action": "decline" } }));
    let answer = a.answer(&call);
    let why = answer["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("didn't let AI agents") && why.contains("Preferences › AI agents"), "{answer}");
    assert_eq!(hub.app_starts().len(), 1);
}

/// Calls sent together while the window keeps agents out wait for one answer, or for the window to
/// let agents in, whichever comes first. Only the session that was asked can answer.
fn the_person_is_asked_once_for_all_the_calls_that_wait() {
    let hub = TestHub::new("the_person_is_asked_once_for_all_the_calls_that_wait");
    let live_port = hub.add_window_app("fake");
    hub.let_agents_in(true);
    let mut a = hub.connect("fake-live");
    a.initialize_with("client-a", json!({ "elicitation": {} }));
    let mut b = hub.connect("fake-live");
    b.initialize("client-b");
    a.tool("echo", json!({ "text": "open" }));
    hub.let_agents_in(false);
    hub.wait_for_server(live_port, "the window to stop accepting agents", |status| status["live"]["appOpen"] == false);

    let is_question = |message: &Value| message["method"] == "elicitation/create";
    let first = a.request("tools/call", json!({ "name": "echo", "arguments": { "text": "first" } }));
    let second = a.request("tools/call", json!({ "name": "echo", "arguments": { "text": "second" } }));
    let asked = a.expect("the question to the person", is_question);
    // What needs no app goes on meanwhile.
    assert!(a.call("tools/list", json!({})).get("result").is_some());
    // Another session's answer isn't the person's.
    b.send(&json!({ "jsonrpc": "2.0", "id": asked["id"], "result": { "action": "decline" } }));
    b.call("ping", json!({}));

    // Turned on, and the question still open: the calls go on, and it is withdrawn.
    hub.let_agents_in(true);
    assert_eq!(content(&a.answer(&first)["result"])["window"], true);
    assert_eq!(content(&a.answer(&second)["result"])["window"], true);
    let withdrawn = |asked: &Value| {
        let id = asked["id"].clone();
        move |message: &Value| message["method"] == "notifications/cancelled" && message["params"]["requestId"] == id
    };
    a.expect("the question to be withdrawn", withdrawn(&asked));
    assert!(!a.unclaimed().iter().any(is_question), "asked once");

    // The person stops the only call that waits: nothing is left to ask for, nor to do later.
    hub.let_agents_in(false);
    hub.wait_for_server(live_port, "the window to stop accepting agents", |status| status["live"]["appOpen"] == false);
    let call = a.request("tools/call", json!({ "name": "echo", "arguments": { "text": "given up" } }));
    let asked = a.expect("the question to the person", is_question);
    a.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": call } }));
    a.expect("the question to be withdrawn", withdrawn(&asked));
    hub.let_agents_in(true);
    a.send(&json!({ "jsonrpc": "2.0", "id": asked["id"], "result": { "action": "accept", "content": {} } }));
    a.tool("echo", json!({ "text": "after" }));
    assert!(!a.unclaimed().iter().any(|message| message["id"] == call), "{:?}", a.unclaimed());
}

fn a_client_that_cant_ask_the_person_hears_what_to_turn_on() {
    let hub = TestHub::new("a_client_that_cant_ask_the_person_hears_what_to_turn_on");
    let live_port = hub.add_window_app("fake");
    hub.let_agents_in(true);
    let mut a = hub.connect("fake-live");
    // As some clients say that they can't.
    a.initialize_with("client-a", json!({ "elicitation": null }));
    a.tool("echo", json!({ "text": "open" }));
    hub.let_agents_in(false);
    hub.wait_for_server(live_port, "the window to stop accepting agents", |status| status["live"]["appOpen"] == false);
    let answer = a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "hello" } }));
    assert!(answer["error"]["message"].as_str().is_some_and(|why| why.contains("Preferences › AI agents")), "{answer}");
}

fn a_live_engine_started_without_a_window_starts_again_in_it() {
    let hub = TestHub::new("a_live_engine_started_without_a_window_starts_again_in_it");
    let live_port = hub.add_window_app("fake");
    hub.let_agents_in(false);

    // The first session ever: the engine starts without the app to say what it has, while the
    // person doesn't let agents in. Some tools then work without a window for their whole run.
    let mut a = hub.connect("fake-live");
    a.initialize("client-a");
    hub.wait_for_server(live_port, "the engine to start", |status| status["engine"]["state"] == "ready");
    assert_eq!(hub.engine_starts().len(), 1);
    assert!(hub.app_starts().is_empty(), "connecting doesn't open the app");

    // Once a window accepts agents, the engine is started again before the call, which goes there.
    hub.let_agents_in(true);
    let echoed = a.tool("echo", json!({ "text": "hello" }));
    assert_eq!(content(&echoed)["window"], true, "{echoed}");
    assert_eq!(hub.engine_starts().len(), 2);
    assert_eq!(hub.app_starts().len(), 1);
}

/// Plain `mcp` of a tool with the agent link sends the calls to the app's open window, or opens
/// it, once the person lets agents use the app: the windowless server keeps its engine without a
/// window. A known app's profile doesn't say so; the tool's help does.
fn a_tool_with_the_agent_link_stays_windowless() {
    let hub = TestHub::new("a_tool_with_the_agent_link_stays_windowless");
    hub.tools_have_the_agent_link();
    hub.add_app_like("fake", "gridcraft");
    let checked = hub.run(&["check", "fake"]);
    assert!(checked.contains("OK"), "{checked}");
    assert_eq!(hub.engine_args(), ["mcp", "--headless"]);
}

/// The server asks the tool for its help before it listens on its port: it must stop waiting, and go
/// by what the tool said before, well before those who started it give up on it.
fn a_tool_that_hangs_on_its_help_is_started_as_before() {
    let hub = TestHub::new("a_tool_that_hangs_on_its_help_is_started_as_before");
    use_test_client(&hub);
    hub.tools_have_the_agent_link();
    hub.add_app_like("fake", "gridcraft");
    hub.run(&["on", "fake"]);
    hub.run(&["off", "fake"]);
    hub.tools_hang_on_their_help();
    hub.run(&["on", "fake"]);
    assert_eq!(hub.engine_starts().len(), 2);
    assert_eq!(hub.engine_args(), ["mcp", "--headless"]);
}

fn a_live_server_has_no_private_engines() {
    let hub = TestHub::new("a_live_server_has_no_private_engines");
    hub.add_live_app("fake");
    let mut a = hub.connect("fake-live");
    a.initialize("client-a");
    // Not listed; called anyway, refused without opening the app.
    let refused = a.tool("workspace_open", json!({}));
    assert_eq!(refused["isError"], true, "{refused}");
    let said = text(&refused);
    assert!(
        said.ends_with("(live) drives the one window on screen, so it has no private engines: use the windowless `fake` server for separate work."),
        "{said}"
    );
    assert!(hub.app_starts().is_empty());
}
