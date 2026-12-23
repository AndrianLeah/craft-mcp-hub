//! The tests: what an AI client and the person using the hub see, through `crafthub serve` and
//! `crafthub connect` as clients use them.

use crate::support::{arg, kill_hard, latest_child, port_in_use, servers_in, skip, use_test_client, wait_for, wait_gone, Process, Raw, Session, TestHub};
use serde_json::{json, Value};
use std::fs;
use std::thread;
use std::time::Duration;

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
    ("library_open_restarts_the_engine_on_the_library", library_open_restarts_the_engine_on_the_library),
    ("the_engine_gets_the_folders_it_may_use", the_engine_gets_the_folders_it_may_use),
    ("a_tool_with_the_agent_link_stays_windowless", a_tool_with_the_agent_link_stays_windowless),
    ("a_tool_that_hangs_on_its_help_is_started_as_before", a_tool_that_hangs_on_its_help_is_started_as_before),
    ("a_live_server_with_the_agent_link_works_in_the_window", a_live_server_with_the_agent_link_works_in_the_window),
    ("a_live_server_opens_the_app_only_for_work", a_live_server_opens_the_app_only_for_work),
    ("a_live_engine_started_without_a_window_starts_again_in_it", a_live_engine_started_without_a_window_starts_again_in_it),
    ("a_live_server_asks_the_person_to_let_agents_in", a_live_server_asks_the_person_to_let_agents_in),
    ("the_person_is_asked_once_for_all_the_calls_that_wait", the_person_is_asked_once_for_all_the_calls_that_wait),
    ("a_client_that_cant_ask_the_person_hears_what_to_turn_on", a_client_that_cant_ask_the_person_hears_what_to_turn_on),
    ("turning_an_app_off_stops_its_server", turning_an_app_off_stops_its_server),
    ("zed_settings_keep_their_comments", zed_settings_keep_their_comments),
    ("a_server_nothing_uses_stops_and_the_next_session_starts_it", a_server_nothing_uses_stops_and_the_next_session_starts_it),
    ("a_quiet_session_does_not_keep_the_engine_running", a_quiet_session_does_not_keep_the_engine_running),
    ("requests_wake_a_quiet_engine_on_its_library", requests_wake_a_quiet_engine_on_its_library),
    ("everything_an_engine_started_ends_with_it", everything_an_engine_started_ends_with_it),
    ("an_engine_s_child_is_its_own_when_its_id_was_used_before", an_engine_s_child_is_its_own_when_its_id_was_used_before),
    ("a_process_is_told_from_a_later_one_with_its_id", a_process_is_told_from_a_later_one_with_its_id),
    ("an_engine_that_ignores_its_closed_input_is_ended", an_engine_that_ignores_its_closed_input_is_ended),
    ("a_server_ended_hard_leaves_nothing_running", a_server_ended_hard_leaves_nothing_running),
    ("a_signal_stops_the_server_and_its_engines", a_signal_stops_the_server_and_its_engines),
    ("turning_an_app_off_ends_every_engine_and_what_they_started", turning_an_app_off_ends_every_engine_and_what_they_started),
    ("a_cancelled_request_doesnt_keep_the_engine_running", a_cancelled_request_doesnt_keep_the_engine_running),
    ("an_engine_that_never_gets_ready_is_ended", an_engine_that_never_gets_ready_is_ended),
    ("a_quiet_live_server_keeps_the_apps_documents", a_quiet_live_server_keeps_the_apps_documents),
    ("a_quiet_private_engine_is_stopped_and_its_session_told", a_quiet_private_engine_is_stopped_and_its_session_told),
    ("an_engines_questions_reach_the_session_they_are_for", an_engines_questions_reach_the_session_they_are_for),
    ("an_older_client_gets_its_own_protocol_version", an_older_client_gets_its_own_protocol_version),
    ("a_session_is_told_once_that_another_is_working", a_session_is_told_once_that_another_is_working),
    ("a_session_that_is_done_frees_the_app", a_session_that_is_done_frees_the_app),
    ("a_live_session_that_is_done_lets_the_app_be", a_live_session_that_is_done_lets_the_app_be),
    ("a_live_server_opens_the_app_when_a_command_needs_it", a_live_server_opens_the_app_when_a_command_needs_it),
    ("a_live_server_is_turned_on_and_off_on_its_own", a_live_server_is_turned_on_and_off_on_its_own),
    ("a_tool_that_outlives_its_app_does_not_reopen_it_for_lists", a_tool_that_outlives_its_app_does_not_reopen_it_for_lists),
    ("a_session_can_work_apart_on_a_private_engine", a_session_can_work_apart_on_a_private_engine),
    ("an_empty_private_workspace_ends", an_empty_private_workspace_ends),
    ("a_library_is_open_in_one_engine_at_a_time", a_library_is_open_in_one_engine_at_a_time),
    ("a_private_engine_that_does_not_start_leaves_the_session_where_it_was", a_private_engine_that_does_not_start_leaves_the_session_where_it_was),
    ("a_live_server_has_no_private_engines", a_live_server_has_no_private_engines),
    ("a_session_goes_back_to_its_workspace_when_the_server_restarts", a_session_goes_back_to_its_workspace_when_the_server_restarts),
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
    let client_file = hub.user.join("e2e-client").join("mcp.json");
    fs::create_dir_all(client_file.parent().unwrap()).unwrap();
    hub.run(&["clients", "off", "claude-code"]);
    hub.run(&["clients", "add", "e2e", "--file", arg(&client_file)]);
    hub.run(&["clients", "on", "e2e"]);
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
    let listed: Value = serde_json::from_str(&hub.run(&["list", "fake-live", "--json"])).unwrap();
    assert_eq!(listed[0]["state"], "Ready", "{listed}");
    assert_eq!(listed[0]["liveOf"], "fake", "{listed}");
    assert_eq!(listed[0]["control"], control, "{listed}");

    // Both at once, each turned off on its own.
    hub.run(&["on", "fake"]);
    hub.run(&["off", "fake-live"]);
    let servers = servers_in(&client_file);
    assert_eq!(servers["fake-live"], Value::Null, "{servers}");
    assert_eq!(servers["fake"]["args"], json!(["connect", "fake"]), "{servers}");
    assert!(!port_in_use(live_port), "the live server still runs");

    // Removing the app forgets its live server too.
    hub.run(&["on", "fake-live"]);
    hub.run(&["remove", "fake"]);
    assert_eq!(servers_in(&client_file), json!({}));
    assert!(!port_in_use(live_port), "the live server still runs");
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
    let status = hub.wait_for_server(live_port, "the engine to rest", |status| status["engine"]["state"] == "idle");
    assert_eq!(status["live"]["appOpen"], false, "{status}");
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

/// What the stand-in engine put in a tool's answer.
fn content(result: &Value) -> &Value {
    &result["structuredContent"]
}

/// The text of a tool's answer, read as JSON (the hub's library tools answer that way).
fn text_json(result: &Value) -> Value {
    let text = result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no text in {result}"));
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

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
    let programs = |status: &Value| status.pointer("/engine/programs/0").is_some() && status.pointer("/workspaces/0/programs/0").is_some();
    let status = hub.wait_for_server(port, "both engines' programs", programs);
    assert_eq!(told_by_kind(&status).to_string(), STATUS, "{status}");
    let listed = text_json(&b.tool("workspace_list", json!({})));
    assert_eq!(told_by_kind(&listed).to_string(), WORKSPACES, "{listed}");

    let mut live = hub.connect("fake-live");
    live.initialize("client-a");
    let status = hub.wait_for_server(live_port, "the live server", |status| status["engine"]["state"] == "idle");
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
    let log = fs::read_to_string(hub.home.join("logs").join("fake.log")).unwrap_or_default();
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

fn initialize_request() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "raw", "version": "1.0" } } })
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

    // A wrong token: refused, and the connection closed.
    let mut wrong = Raw::open(port).expect("the server takes connections");
    wrong.send(&json!({ "hub": "hello", "token": "0".repeat(64), "v": 1 }));
    assert_eq!(wrong.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(wrong.read(), None);

    // MCP straight away, without the token: the same.
    let mut none = Raw::open(port).expect("the server takes connections");
    none.send(&initialize_request());
    assert_eq!(none.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(none.read(), None);

    // The token is all it takes.
    let mut right = Raw::open(port).expect("the server takes connections");
    right.send(&json!({ "hub": "hello", "token": hub.token().expect("the hub has a token"), "v": 1 }));
    right.send(&initialize_request());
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
    let before = content(&a.tool("echo", json!({ "text": "before" })))["pid"].clone();

    // The engine dies halfway through a request: the session hears it at once.
    let answer = a.call("tools/call", json!({ "name": "crash", "arguments": {} }));
    assert_eq!(answer["error"]["code"], -32000, "{answer}");

    // The server starts it again, and the same session carries on with the new one.
    hub.wait_for_server(port, "the engine to restart", |status| status["engine"]["state"] == "ready" && status["engine"]["restarts"] == 1);
    let after = content(&a.tool("echo", json!({ "text": "after" })))["pid"].clone();
    assert_ne!(before, after);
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
    let after = content(&a.tool("echo", json!({ "text": "after" })))["pid"].clone();
    assert_ne!(before, after);
    assert_eq!(hub.engine_starts().len(), 2);
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["engine"]["restarts"], 0, "a start on request is a wake-up, not a restart: {status}");
}

fn the_bridge_reconnects_when_the_server_restarts() {
    let hub = TestHub::new("the_bridge_reconnects_when_the_server_restarts");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let before = hub.status(port).expect("the server answers");

    // A request the engine is holding when the server goes away is answered, not left hanging.
    let held = a.request("tools/call", json!({ "name": "rendezvous", "arguments": { "text": "nobody comes" } }));
    hub.run(&["restart", "fake"]);
    let answer = a.answer(&held);
    assert!(answer["error"]["message"].as_str().is_some_and(|message| message.contains("restarted")), "{answer}");

    // The bridge finds the new server and does the handshake again by itself.
    let after = hub.wait_for_server(port, "the bridge to reconnect", |status| status["sessions"] == 1);
    assert_ne!(after["pid"], before["pid"]);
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
    assert!(!port_in_use(old), "the server still runs on its old port");
    // The bridge looks the port up again, finds the server there and does the handshake again.
    hub.wait_for_server(new, "the bridge to reconnect on the new port", |status| status["sessions"] == 1);
    let result =
        wait_for("the session to work again", || a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "moved" } })).get("result").cloned());
    assert_eq!(content(&result)["text"], "moved");
}

fn library_open_restarts_the_engine_on_the_library() {
    let hub = TestHub::new("library_open_restarts_the_engine_on_the_library");
    let port = hub.add_app("fake");
    // A library, and one the app's settings remember that is gone.
    let library = hub.user.join("Photos").join("Spain");
    fs::create_dir_all(&library).unwrap();
    fs::write(library.join("catalog.snap"), "").unwrap();
    let gone = hub.user.join("Photos").join("Gone");
    let settings = hub.app_settings("fake");
    fs::create_dir_all(&settings).unwrap();
    let recent = json!({ "library": { "libraryPath": library, "recentLibraries": [library, gone] } });
    fs::write(settings.join("ui.json"), recent.to_string()).unwrap();
    let (library, gone) = (arg(&library).to_string(), arg(&gone).to_string());

    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    // The engine starts with no library open.
    assert!(!hub.engine_args().contains(&"--library".to_string()), "{:?}", hub.engine_args());

    let listed = text_json(&a.tool("library_list", json!({})));
    assert_eq!(
        listed,
        json!({ "open": null, "libraries": [
            { "name": "Spain", "path": library, "available": true },
            { "name": "Gone", "path": gone, "available": false },
        ] })
    );

    // Opening one restarts the engine on it, for every session.
    let opened = a.tool("library_open", json!({ "path": library }));
    assert_eq!(opened["isError"], false, "{opened}");
    assert_eq!(hub.engine_starts().len(), 2);
    assert!(hub.engine_args().ends_with(&["--library".to_string(), library.clone()]), "{:?}", hub.engine_args());
    assert_eq!(hub.status(port).expect("the server answers")["library"], library);
    assert_eq!(content(&b.tool("echo", json!({ "text": "and me?" })))["library"], library);
    assert_eq!(text_json(&b.tool("library_list", json!({})))["open"], library);

    // A folder that isn't a library is refused, and the engine keeps the one it has.
    let refused = a.tool("library_open", json!({ "path": arg(&hub.user) }));
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(hub.engine_starts().len(), 2);

    // Closing it goes back to no library.
    let closed = b.tool("library_close", json!({}));
    assert_eq!(closed["isError"], false, "{closed}");
    assert_eq!(hub.engine_starts().len(), 3);
    assert!(!hub.engine_args().contains(&"--library".to_string()), "{:?}", hub.engine_args());
    assert_eq!(hub.status(port).expect("the server answers")["library"], Value::Null);
    // Whoever had opened it hears so first.
    assert_eq!(a.tool("echo", json!({ "text": "still there?" }))["isError"], true);
    assert_eq!(content(&a.tool("echo", json!({ "text": "and now?" })))["library"], Value::Null);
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

/// Plain `mcp` of a tool with the agent link sends the calls to the app's open window, or opens
/// it, once the person lets agents use the app: the windowless server keeps its engine without a
/// window. A known app's profile doesn't say so; the tool's help does.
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

/// The app's entry in the test client's settings file.
fn registered(file: &std::path::Path) -> Value {
    let text = fs::read_to_string(file).unwrap_or_default();
    serde_json::from_str::<Value>(&text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))["mcpServers"]["fake"].clone()
}

fn turning_an_app_off_stops_its_server() {
    let hub = TestHub::new("turning_an_app_off_stops_its_server");
    // An AI client of the test's own, instead of the real ones.
    let client_file = hub.user.join("e2e-client").join("mcp.json");
    fs::create_dir_all(client_file.parent().unwrap()).unwrap();
    hub.run(&["clients", "off", "claude-code"]);
    hub.run(&["clients", "add", "e2e", "--file", arg(&client_file)]);
    hub.run(&["clients", "on", "e2e"]);
    let port = hub.add_app("fake");

    // On: registered with the client, and its server running.
    hub.run(&["on", "fake"]);
    let entry = registered(&client_file);
    assert_eq!(entry["args"], json!(["connect", "fake"]), "{entry}");
    // The same program, though perhaps by another path (macOS's temporary folder is behind a link).
    let command = entry["command"].as_str().unwrap_or_else(|| panic!("no command in {entry}"));
    assert_eq!(fs::canonicalize(command).ok(), fs::canonicalize(hub.program()).ok(), "{entry}");
    hub.wait_for_server(port, "the server", |status| status["app"] == "fake" && status["engine"]["state"] == "ready");
    let listed: Value = serde_json::from_str(&hub.run(&["list", "fake", "--json"])).unwrap();
    assert_eq!(listed[0]["state"], "On", "{listed}");
    let mut a = hub.connect("fake");
    a.initialize("client-a");

    // Off: out of the client, and nothing listens on the port any more.
    hub.run(&["off", "fake"]);
    assert_eq!(registered(&client_file), Value::Null);
    assert!(!port_in_use(port), "the server still runs");
    let listed: Value = serde_json::from_str(&hub.run(&["list", "fake", "--json"])).unwrap();
    assert_eq!(listed[0]["state"], "Off", "{listed}");
    // A session that was open is told the server is gone, instead of waiting on it.
    let answer = a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "still there?" } }));
    assert!(answer.get("error").is_some(), "{answer}");
}

/// A built-in client whose settings have comments: Zed's, as Zed starts them. Turning an app on
/// adds only its entry, and turning it off gives back the file as it was.
fn zed_settings_keep_their_comments() {
    let hub = TestHub::new("zed_settings_keep_their_comments");
    // %APPDATA%\Zed on Windows; ~/.config/zed on macOS, and the XDG config folder on Linux.
    let dir = if cfg!(windows) { hub.user.join("AppData").join("Roaming").join("Zed") } else { hub.user.join(".config").join("zed") };
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    let before = "// Zed settings\n//\n// For information on how to configure Zed, see the Zed\n// documentation: https://zed.dev/docs/configuring-zed\n{\n  \"ui_font_size\": 16, // big\n  \"buffer_font_size\": 15\n}\n";
    fs::write(&file, before).unwrap();
    hub.run(&["clients", "off", "claude-code"]);
    let clients: Value = serde_json::from_str(&hub.run(&["clients", "--json"])).unwrap();
    let zed = clients.as_array().unwrap().iter().find(|client| client["id"] == "zed").cloned().unwrap_or_default();
    assert_eq!(zed["found"], true, "{zed}");
    hub.run(&["clients", "on", "zed"]);
    hub.add_app("fake");

    hub.run(&["on", "fake"]);
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.starts_with("// Zed settings\n//\n// For information"), "{after}");
    assert!(after.contains("\"ui_font_size\": 16, // big"), "{after}");
    let parsed: Value = serde_json::from_str(&after.lines().filter(|line| !line.starts_with("//")).collect::<Vec<_>>().join("\n").replace(", // big", ","))
        .unwrap_or_else(|e| panic!("not JSON once the comments are out ({e}): {after}"));
    let entry = &parsed["context_servers"]["fake"];
    assert_eq!(entry["args"], json!(["connect", "fake"]), "{after}");
    let command = entry["command"].as_str().unwrap_or_else(|| panic!("no command in {after}"));
    assert_eq!(fs::canonicalize(command).ok(), fs::canonicalize(hub.program()).ok(), "{after}");
    let listed: Value = serde_json::from_str(&hub.run(&["list", "fake", "--json"])).unwrap();
    assert_eq!(listed[0]["state"], "On", "{listed}");

    hub.run(&["off", "fake"]);
    let off = fs::read_to_string(&file).unwrap();
    assert!(!off.contains("\"fake\""), "{off}");
    assert!(off.starts_with("// Zed settings\n") && off.contains("\"ui_font_size\": 16, // big"), "{off}");
}

/// A request over a connection of its own, without the bridge and without initializing.
fn raw_request(port: u16, token: &str, request: Value) -> Value {
    let mut raw = Raw::open(port).expect("the server takes connections");
    raw.send(&json!({ "hub": "hello", "token": token, "v": 1 }));
    raw.send(&request);
    raw.answer(&request["id"]).expect("an answer")
}

/// The text of a tool's answer.
fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no text in {result}"))
}

fn a_session_can_work_apart_on_a_private_engine() {
    let hub = TestHub::new("a_session_can_work_apart_on_a_private_engine");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    let shared = content(&b.tool("echo", json!({ "text": "shared" })))["pid"].clone();

    // An engine of its own: another process, started for it, while the other session stays on
    // the shared one.
    let opened = a.tool("workspace_open", json!({}));
    assert_eq!(opened["isError"], false, "{opened}");
    assert_eq!(
        text(&opened),
        "This session is in workspace `w1` now: a private engine, apart from the other sessions. Other sessions can join it with \
         workspace_open {\"name\": \"w1\"}; workspace_leave goes back to the shared engine."
    );
    let private = content(&a.tool("echo", json!({ "text": "apart" })))["pid"].clone();
    assert_ne!(private, shared);
    assert_eq!(hub.engine_starts().len(), 2);
    assert_eq!(content(&b.tool("echo", json!({ "text": "still shared" })))["pid"], shared);

    // What its engine says reaches only the sessions in its workspace. (Sent to the other one, it
    // would have arrived before that session's next answer.)
    a.tool("announce", json!({ "text": "only for w1" }));
    a.expect("the announcement", |message| message["method"] == "notifications/message" && message["params"]["data"] == "only for w1");
    assert!(b.call("ping", json!({})).get("result").is_some());
    assert_eq!(b.notifications("notifications/message"), Vec::<Value>::new());

    // Another session joins it by name, and shares its engine.
    let joined = b.tool("workspace_open", json!({ "name": "w1" }));
    assert_eq!(text(&joined), "This session is in workspace `w1` now, with 1 other session.");
    assert_eq!(content(&b.tool("echo", json!({ "text": "together" })))["pid"], private);
    b.tool("announce", json!({ "text": "for both" }));
    for session in [&mut a, &mut b] {
        session.expect("the announcement", |message| message["method"] == "notifications/message" && message["params"]["data"] == "for both");
    }
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["sessions"], 2, "{status}");
    let workspace = &status["workspaces"][0];
    assert_eq!(
        (&workspace["name"], &workspace["state"], &workspace["pid"], &workspace["sessions"]),
        (&json!("w1"), &json!("ready"), &json!(private), &json!(2)),
        "{status}"
    );
    // Both have worked in it, a moment ago, and neither is working now.
    let chats: Vec<(&str, bool, bool)> = workspace["chats"]
        .as_array()
        .expect("the chats")
        .iter()
        .map(|chat| (chat["client"].as_str().unwrap_or_default(), chat["working"] == true, chat["idleFor"].as_u64().is_some_and(|secs| secs < 60)))
        .collect();
    assert_eq!(chats, [("client-a 1.0", false, true), ("client-b 1.0", false, true)], "{status}");
    assert_eq!(status["chats"], json!([]), "{status}");
    let listed = text_json(&a.tool("workspace_list", json!({})));
    assert_eq!(listed["current"], "w1", "{listed}");
    let counts: Vec<(&str, u64)> =
        listed["workspaces"].as_array().expect("a list").iter().map(|w| (w["name"].as_str().unwrap_or(""), w["sessions"].as_u64().unwrap_or(9))).collect();
    assert_eq!(counts, [("shared", 0), ("w1", 2)], "{listed}");

    // Back to the shared engine; the workspace goes on with the session left in it.
    let left = b.tool("workspace_leave", json!({}));
    assert_eq!(text(&left), "This session is on the shared engine now. Workspace `w1` goes on with its other sessions.");
    assert_eq!(content(&b.tool("echo", json!({ "text": "back" })))["pid"], shared);
    assert_eq!(text(&b.tool("workspace_leave", json!({}))), "This session is already on the shared engine.");
    assert_eq!(text(&a.tool("workspace_open", json!({ "name": "w1" }))), "This session is already in workspace `w1`.");

    // A workspace that isn't there is refused, saying which are.
    let unknown = b.tool("workspace_open", json!({ "name": "w9" }));
    assert_eq!(unknown["isError"], true, "{unknown}");
    assert_eq!(text(&unknown), "There is no workspace `w9`. Open now: shared (1 session), w1 (1 session). workspace_open without a name starts a new one.");
}

fn an_empty_private_workspace_ends() {
    let hub = TestHub::new("an_empty_private_workspace_ends");
    let port = hub.add_app("fake");
    // 1.2 seconds with no session, instead of 10 minutes: for idle engines and private workspaces.
    hub.stop_idle_engines_after(0.02);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("workspace_open", json!({}));
    let left = a.tool("workspace_leave", json!({}));
    assert_eq!(
        text(&left),
        "This session is on the shared engine now. Workspace `w1` has no session now: it ends in 1 second, with its unsaved documents, unless one joins it."
    );
    hub.wait_for_server(port, "the empty workspace to end", |status| status["workspaces"] == json!([]));

    // Asked for after it ended, it says so.
    let ended = a.tool("workspace_open", json!({ "name": "w1" }));
    assert_eq!(ended["isError"], true, "{ended}");
    let said = text(&ended);
    assert!(said.starts_with("Workspace `w1` ended "), "{said}");
    assert!(
        said.ends_with(" ago, 1 second after its last session left; its unsaved documents are gone. workspace_open without a name starts a new one."),
        "{said}"
    );

    // A session that goes away leaves its workspace empty too. Names are never used twice.
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    assert!(text(&b.tool("workspace_open", json!({}))).starts_with("This session is in workspace `w2` now"));
    hub.wait_for_server(port, "the second workspace to run", |status| status["workspaces"][0]["sessions"] == 1);
    drop(b);
    hub.wait_for_server(port, "the workspace of a session that left to end", |status| status["workspaces"] == json!([]));
}

fn a_library_is_open_in_one_engine_at_a_time() {
    let hub = TestHub::new("a_library_is_open_in_one_engine_at_a_time");
    let port = hub.add_app("fake");
    let library = |name: &str| {
        let dir = hub.user.join("Photos").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("catalog.snap"), "").unwrap();
        arg(&dir).to_string()
    };
    let (spain, vienna) = (library("Spain"), library("Vienna"));
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    assert_eq!(a.tool("library_open", json!({ "path": spain }))["isError"], false);
    let shared = content(&a.tool("echo", json!({ "text": "shared" })))["pid"].clone();

    // The shared engine has it, so a private one can't open it.
    b.tool("workspace_open", json!({}));
    let refused = b.tool("library_open", json!({ "path": spain }));
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(
        text(&refused),
        format!(
            "`{spain}` is open in the shared engine: a library can be open in one engine at a time. Work on it there (workspace_leave), or close it there \
             first (library_close)."
        )
    );

    // Another library opens in the private engine alone: the shared one runs on, on its own.
    assert_eq!(b.tool("library_open", json!({ "path": vienna }))["isError"], false);
    assert_eq!(content(&b.tool("echo", json!({ "text": "private" })))["library"], vienna);
    let seen = content(&a.tool("echo", json!({ "text": "shared" }))).clone();
    assert_eq!((&seen["pid"], &seen["library"]), (&shared, &json!(spain)), "{seen}");
    let refused = a.tool("library_open", json!({ "path": vienna }));
    assert_eq!(
        text(&refused),
        format!(
            "`{vienna}` is open in workspace `w1`: a library can be open in one engine at a time. Work on it there (workspace_open {{\"name\": \"w1\"}}), \
             or close it there first (library_close)."
        )
    );

    // The desktop app wants its library: every engine lets go of its own.
    hub.run(&["close-library", "fake"]);
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["library"], Value::Null, "{status}");
    assert_eq!(status["workspaces"][0]["library"], Value::Null, "{status}");
}

fn a_private_engine_that_does_not_start_leaves_the_session_where_it_was() {
    let hub = TestHub::new("a_private_engine_that_does_not_start_leaves_the_session_where_it_was");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let shared = content(&a.tool("echo", json!({ "text": "shared" })))["pid"].clone();

    hub.refuse_engine_starts();
    let failed = a.tool("workspace_open", json!({}));
    assert_eq!(failed["isError"], true, "{failed}");
    // The engine's own reason comes in between.
    let said = text(&failed);
    assert!(said.starts_with("The private engine did not start: The engine exited (code 3)"), "{said}");
    assert!(said.ends_with(". This session is still on `shared`."), "{said}");
    assert_eq!(content(&a.tool("echo", json!({ "text": "still here" })))["pid"], shared);
    hub.wait_for_server(port, "the failed workspace to go", |status| status["workspaces"] == json!([]));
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

fn a_session_goes_back_to_its_workspace_when_the_server_restarts() {
    let hub = TestHub::new("a_session_goes_back_to_its_workspace_when_the_server_restarts");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    a.tool("workspace_open", json!({}));
    let before = content(&a.tool("echo", json!({ "text": "apart" })))["pid"].clone();
    // The server tells the bridge which workspace its session is in; the client never sees it.
    assert_eq!(a.notifications("hub/workspace"), Vec::<Value>::new());

    // Both bridges reconnect, and the one that was in w1 puts its session back in it, on a new
    // engine.
    hub.run(&["restart", "fake"]);
    let after = hub.wait_for_server(port, "both sessions back, one of them in w1", |status| {
        status["sessions"] == 2 && status["workspaces"][0]["name"] == "w1" && status["workspaces"][0]["sessions"] == 1
    });
    assert_eq!(after["workspaces"][0]["chats"].as_array().map(Vec::len), Some(1), "{after}");

    // Its next tool call is told, once, that the workspace came back empty.
    let told =
        wait_for("the session to work again", || a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "again" } })).get("result").cloned());
    assert_eq!(told["isError"], true, "{told}");
    assert_eq!(text(&told), "The fake server restarted, and workspace `w1` came back empty: the documents open in it are gone. Send the call again to go on.");
    let again = content(&a.tool("echo", json!({ "text": "again" })))["pid"].clone();
    assert_ne!(again, before);
    assert_eq!(again, after["workspaces"][0]["pid"]);

    // The other session is on the shared engine, as before, and is owed nothing.
    let shared = wait_for("the other session to work again", || {
        b.call("tools/call", json!({ "name": "echo", "arguments": { "text": "shared" } })).get("result").cloned()
    });
    assert_eq!(content(&shared)["pid"], after["engine"]["pid"], "{shared}");
    // A new workspace doesn't take the name of the one put back.
    assert!(text(&b.tool("workspace_open", json!({}))).starts_with("This session is in workspace `w2` now"));
}

/// The server and its shared engine, from its status, as they are now.
fn pids(hub: &TestHub, port: u16) -> (Process, Process) {
    let status = hub.wait_for_server(port, "the engine to be ready", |status| status["engine"]["state"] == "ready");
    (seen(&status["pid"]), seen(&status["engine"]["pid"]))
}

fn pid(value: &Value) -> u64 {
    value.as_u64().unwrap_or_else(|| panic!("not a process id: {value}"))
}

/// The process whose id this is, as it is now (see `Process`): taken when the test learns the id,
/// while it surely is the one meant.
fn seen(value: &Value) -> Process {
    Process::seen(pid(value))
}

fn a_server_nothing_uses_stops_and_the_next_session_starts_it() {
    let hub = TestHub::new("a_server_nothing_uses_stops_and_the_next_session_starts_it");
    let port = hub.add_app("fake");
    // 1.2 seconds instead of 10 minutes.
    hub.stop_idle_engines_after(0.02);
    use_test_client(&hub);
    hub.run(&["on", "fake"]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let first = content(&a.tool("echo", json!({ "text": "hello" })))["pid"].clone();
    let first_engine = seen(&first);

    // While a session is connected the server and its engine stay, however quiet the session is
    // (for 30 minutes, see a_quiet_session_does_not_keep_the_engine_running).
    thread::sleep(Duration::from_secs(3));
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["engine"]["state"], "ready", "{status}");
    assert_eq!(content(&a.tool("echo", json!({ "text": "still you?" })))["pid"], first);

    // Once it has left, nothing is left running: the server stops its engine and exits. Its
    // status, asked all along as the panel does, doesn't count as using it.
    let server = seen(&status["pid"]);
    drop(a);
    wait_for("the server to exit", || hub.status(port).is_none().then_some(()));
    wait_gone("the server and its engine", &[server, first_engine]);
    assert!(!port_in_use(port));
    let log = fs::read_to_string(hub.home.join("logs").join("fake.log")).unwrap_or_default();
    assert!(log.contains("Nothing has used this server for 1 second: it stops."), "{log}");
    // `crafthub list` says it plainly; the app is as ready for the next session as ever.
    let listed: Value = serde_json::from_str(&hub.run(&["list", "fake", "--json"])).unwrap();
    assert_eq!(listed[0]["state"], "Ready", "{listed}");
    assert_eq!(listed[0]["detail"], "starts with the next session", "{listed}");

    // The next session starts a new server, and its engine.
    let mut b = hub.connect("fake");
    let init = b.initialize("client-b");
    assert_eq!(init["serverInfo"]["name"], "fake-engine", "{init}");
    let second = content(&b.tool("echo", json!({ "text": "awake" })))["pid"].clone();
    assert_ne!(first, second);
    assert_ne!(hub.status(port).expect("the server answers")["pid"], json!(server.id));
}

fn a_quiet_session_does_not_keep_the_engine_running() {
    let hub = TestHub::new("a_quiet_session_does_not_keep_the_engine_running");
    let port = hub.add_app("fake");
    // 1.2 seconds without a request, instead of 30 minutes.
    hub.stop_quiet_engines_after(0.02);
    use_test_client(&hub);
    hub.run(&["on", "fake"]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let first = content(&a.tool("echo", json!({ "text": "hello" })))["pid"].clone();
    let first_engine = seen(&first);

    // The session stays connected and pings, as an AI client does for as long as it runs; pings
    // aren't requests, so the engine is stopped all the same. The server stays, for the session.
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_secs(3) {
        assert!(a.call("ping", json!({})).get("result").is_some());
        thread::sleep(Duration::from_millis(200));
    }
    let idle = hub.wait_for_server(port, "the engine to stop", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
    assert_eq!(idle["sessions"], 1, "{idle}");
    assert_eq!(idle["engine"]["quietStop"], 1, "{idle}");
    wait_gone("the quiet engine", &[first_engine]);
    let listed: Value = serde_json::from_str(&hub.run(&["list", "fake", "--json"])).unwrap();
    assert_eq!(listed[0]["detail"], "idle: starts on the next request", "{listed}");

    // The session's next tool call is told, once, that its documents are gone; the one after goes
    // to the new engine.
    let told = a.tool("echo", json!({ "text": "where was I?" }));
    assert_eq!(told["isError"], true, "{told}");
    assert_eq!(
        text(&told),
        "The fake engine was stopped after 1 second with no request, to free its memory and let the app be updated: documents that were open in it are \
         gone. Send the call again to go on."
    );
    let again = content(&a.tool("echo", json!({ "text": "again" })))["pid"].clone();
    assert_ne!(again, first);
}

/// A library open in an engine stopped for its quiet sessions is opened again by the request
/// that wakes it.
fn requests_wake_a_quiet_engine_on_its_library() {
    let hub = TestHub::new("requests_wake_a_quiet_engine_on_its_library");
    let port = hub.add_app("fake");
    hub.stop_quiet_engines_after(0.02);
    let library = hub.user.join("Photos").join("Spain");
    fs::create_dir_all(&library).unwrap();
    fs::write(library.join("catalog.snap"), "").unwrap();
    let library = arg(&library).to_string();

    // A session opens a library, then sends nothing: the engine is stopped, the library kept.
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let opened = a.tool("library_open", json!({ "path": library }));
    assert_eq!(opened["isError"], false, "{opened}");
    let idle = hub.wait_for_server(port, "the engine to stop", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
    assert_eq!(idle["library"], library, "{idle}");
    let starts = hub.engine_starts().len();

    // Any request wakes it, also one that never initialized. Requests that arrive while it starts
    // all wait for it instead of being refused, and it opens the library again.
    let token = hub.token().expect("the hub has a token");
    let callers: Vec<_> = (0..3)
        .map(|n| {
            let token = token.clone();
            let echo = json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": "echo", "arguments": { "text": "wake up" } } });
            thread::spawn(move || raw_request(port, &token, echo))
        })
        .collect();
    let answers: Vec<Value> = callers.into_iter().map(|caller| caller.join().expect("the request is answered")).collect();
    for answer in &answers {
        let seen = content(&answer["result"]);
        assert_eq!(seen["library"], library, "{answer}");
        assert_eq!(seen["pid"], content(&answers[0]["result"])["pid"], "one engine for them all: {answers:?}");
    }
    assert_eq!(hub.engine_starts().len(), starts + 1);
    assert!(hub.engine_args().ends_with(&["--library".to_string(), library.clone()]), "{:?}", hub.engine_args());

    // A crash is still a crash: the engine is restarted after the usual pause, and stopped again
    // since nobody uses it. Only the library change and the crash were restarts, however many
    // times the engine was woken.
    let crash = json!({ "jsonrpc": "2.0", "id": "crash", "method": "tools/call", "params": { "name": "crash", "arguments": {} } });
    let crashed = raw_request(port, &token, crash);
    assert_eq!(crashed["error"]["code"], -32000, "{crashed}");
    let idle = hub.wait_for_server(port, "the crashed engine to restart and stop again", |status| {
        status["engine"]["restarts"] == 2 && status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0
    });
    assert_eq!(idle["library"], library, "{idle}");
}

/// Every way an engine stops ends the programs it started too: a library change, a private
/// workspace ending, a crash, the server stopping.
/// The child of an engine is the one it wrote down since it started, also when an engine that
/// ended earlier had the same process id: Windows gives ids out again. These are the records of a
/// CI run where the private engine got the first engine's id.
fn an_engine_s_child_is_its_own_when_its_id_was_used_before() {
    let records = [
        json!({ "pid": 11988, "args": ["mcp"] }),
        json!({ "child": 14308, "of": 11988 }),
        json!({ "pid": 12340, "args": ["mcp", "--library", "Spain"] }),
        json!({ "child": 14052, "of": 12340 }),
        json!({ "pid": 11988, "args": ["mcp"] }),
        json!({ "child": 12168, "of": 11988 }),
    ];
    assert_eq!(latest_child(&records, 11988), Some(12168), "the new engine's child, not the ended one's");
    assert_eq!(latest_child(&records, 12340), Some(14052));
    // Started, and its child not written down yet: nothing, rather than the ended engine's.
    assert_eq!(latest_child(&records[..5], 11988), None);
    assert_eq!(latest_child(&records, 1), None);
    // The desktop app's start, with the same id, isn't an engine's.
    let app = [json!({ "pid": 7, "args": [] }), json!({ "child": 8, "of": 7 }), json!({ "app": true, "pid": 7 })];
    assert_eq!(latest_child(&app, 7), Some(8));
}

/// A process is told from another given its id later, as Windows does: something running under
/// the id isn't enough, it must have started when the one seen did.
fn a_process_is_told_from_a_later_one_with_its_id() {
    // A program that sleeps until it is ended, as an engine's child: this test program.
    let mut sleeper = std::process::Command::new(std::env::current_exe().expect("the test program"))
        .env(crate::engine::SLEEP_VAR, "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the sleeper starts");
    let it = Process::seen(u64::from(sleeper.id()));
    assert!(it.runs(), "{it:?}");
    // A process that had the id before it: something runs under the id, but not that process.
    let earlier = it.earlier_with_its_id();
    assert!(Process::seen(earlier.id).runs());
    assert!(!earlier.runs(), "{earlier:?} is taken for {it:?}, which has its id now");
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    wait_gone("the sleeper", &[it]);
}

fn everything_an_engine_started_ends_with_it() {
    let hub = TestHub::new("everything_an_engine_started_ends_with_it");
    let port = hub.add_app("fake");
    hub.stop_idle_engines_after(0.02);
    hub.engines_start_a_child();
    let library = hub.user.join("Photos").join("Spain");
    fs::create_dir_all(&library).unwrap();
    fs::write(library.join("catalog.snap"), "").unwrap();
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let (server, engine) = pids(&hub, port);
    let child = hub.child_of(&engine);
    assert!(child.runs());
    // The status lists it with what it holds, for the panel; and the engine's and the server's
    // own memory.
    let listed =
        |status: &Value, at: &str| status.pointer(at).and_then(Value::as_array).and_then(|programs| programs.iter().find(|p| p["pid"] == child.id).cloned());
    let status = hub.wait_for_server(port, "the engine's program in the status", |status| listed(status, "/engine/programs").is_some());
    let program = listed(&status, "/engine/programs").expect("listed");
    assert!(program["memory"].as_u64().is_some_and(|bytes| bytes > 0), "{status}");
    assert!(program["name"].as_str().is_some_and(|name| !name.is_empty()), "{status}");
    assert!(program["startedAt"].as_u64().is_some_and(|at| at > 0), "{status}");
    assert!(status["engine"]["memory"].as_u64().is_some_and(|bytes| bytes > 0), "{status}");
    assert!(status["memory"].as_u64().is_some_and(|bytes| bytes > 0), "{status}");

    // A library change restarts the engine: the old one goes with its child.
    assert_eq!(a.tool("library_open", json!({ "path": arg(&library) }))["isError"], false);
    wait_gone("the engine before the library change, and its child", &[engine, child]);
    let (_, engine) = pids(&hub, port);
    let child = hub.child_of(&engine);

    // A private workspace that ends takes its engine's child along.
    a.tool("workspace_open", json!({}));
    let private = seen(&hub.wait_for_server(port, "the private engine", |status| status["workspaces"][0]["state"] == "ready")["workspaces"][0]["pid"]);
    let private_child = hub.child_of(&private);
    let status = hub.wait_for_server(port, "the private engine's program in the status", |status| {
        status["workspaces"][0]["programs"].as_array().is_some_and(|programs| programs.iter().any(|p| p["pid"] == private_child.id))
    });
    assert!(status["workspaces"][0]["memory"].as_u64().is_some_and(|bytes| bytes > 0), "{status}");
    a.tool("workspace_leave", json!({}));
    wait_gone("the ended private engine and its child", &[private, private_child]);

    // An engine that crashes is restarted; the child it left is ended.
    let crashed = a.call("tools/call", json!({ "name": "crash", "arguments": {} }));
    assert!(crashed.get("error").is_some(), "{crashed}");
    wait_gone("the crashed engine and its child", &[engine, child]);
    let (_, engine) = pids(&hub, port);
    let child = hub.child_of(&engine);

    // Once nobody uses the server, it exits, and nothing of it is left.
    drop(a);
    wait_gone("the server, its engine and the engine's child", &[server, engine, child]);
}

fn an_engine_that_ignores_its_closed_input_is_ended() {
    let hub = TestHub::new("an_engine_that_ignores_its_closed_input_is_ended");
    let port = hub.add_app("fake");
    hub.stop_idle_engines_after(0.02);
    hub.engines_start_a_child();
    hub.engines_ignore_closed_input();
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let (server, engine) = pids(&hub, port);
    let child = hub.child_of(&engine);

    // Its input closed, it would stay for good: it is ended after a moment, with its child.
    drop(a);
    wait_gone("the engine that stays, its child and the server", &[engine, child, server]);
    let log = fs::read_to_string(hub.home.join("logs").join("fake.log")).unwrap_or_default();
    assert!(log.contains("input closed, staying anyway"), "{log}");
}

/// A server that is ended without a chance to stop its engines (a crash, `kill -9`, the task
/// manager) leaves nothing behind for long: on Windows its engines go with it, on Unix the next
/// server for the app ends them. Here the engine doesn't even exit when its input closes.
fn a_server_ended_hard_leaves_nothing_running() {
    let hub = TestHub::new("a_server_ended_hard_leaves_nothing_running");
    let port = hub.add_app("fake");
    hub.engines_start_a_child();
    hub.engines_ignore_closed_input();
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let (server, engine) = pids(&hub, port);
    let child = hub.child_of(&engine);

    kill_hard(server.id);
    wait_for("the server to be gone", || (!port_in_use(port)).then_some(()));
    if cfg!(windows) {
        // They ran in a job the system ended with the server.
        wait_gone("the engine and its child, with the server", &[engine, child]);
    }
    // The next server for the app ends whatever the last one left. (On Windows they are gone
    // already, and their process ids may be some other program's by now.)
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    if !cfg!(windows) {
        wait_gone("what the server ended hard left", &[engine, child]);
    }
    let (_, now) = pids(&hub, port);
    assert!(now.runs());
    drop(a);
}

/// SIGTERM (a logout, `kill`) stops a server's engines before the server goes. Windows has no such
/// signal for a server without a console: there its engines go with it however it ends.
fn a_signal_stops_the_server_and_its_engines() {
    if cfg!(windows) {
        skip("Windows ends programs without a signal");
    }
    let hub = TestHub::new("a_signal_stops_the_server_and_its_engines");
    let port = hub.add_app("fake");
    hub.engines_start_a_child();
    hub.engines_ignore_closed_input();
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let (server, engine) = pids(&hub, port);
    let child = hub.child_of(&engine);

    let _ = std::process::Command::new("kill").args(["-TERM", &server.id.to_string()]).status();
    wait_gone("the server, its engine and the engine's child", &[server, engine, child]);
    let log = fs::read_to_string(hub.home.join("logs").join("fake.log")).unwrap_or_default();
    assert!(log.contains("stopping the engines, then the server"), "{log}");
    drop(a);
}

fn turning_an_app_off_ends_every_engine_and_what_they_started() {
    let hub = TestHub::new("turning_an_app_off_ends_every_engine_and_what_they_started");
    let port = hub.add_app("fake");
    hub.engines_start_a_child();
    use_test_client(&hub);
    hub.run(&["on", "fake"]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    b.tool("workspace_open", json!({}));
    let (server, engine) = pids(&hub, port);
    let private = seen(&hub.wait_for_server(port, "the private engine", |status| status["workspaces"][0]["state"] == "ready")["workspaces"][0]["pid"]);
    let everything = [server, engine, hub.child_of(&engine), private, hub.child_of(&private)];

    hub.run(&["off", "fake"]);
    wait_gone("the server, both engines and their children", &everything);
    assert!(!port_in_use(port));
    drop((a, b));
}

/// A session gives up on a request the engine is holding (the person pressed Esc). The engine won't
/// answer it, so it doesn't count as work under way: the quiet stop still comes.
fn a_cancelled_request_doesnt_keep_the_engine_running() {
    let hub = TestHub::new("a_cancelled_request_doesnt_keep_the_engine_running");
    let port = hub.add_app("fake");
    hub.stop_quiet_engines_after(0.02);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let held = a.request("tools/call", json!({ "name": "rendezvous", "arguments": { "text": "nobody comes" } }));
    a.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": held, "reason": "the person changed their mind" } }));
    let idle = hub.wait_for_server(port, "the engine to stop", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
    assert_eq!(idle["pending"], 0, "{idle}");
}

fn an_engine_that_never_gets_ready_is_ended() {
    let hub = TestHub::new("an_engine_that_never_gets_ready_is_ended");
    let port = hub.add_app("fake");
    hub.engines_never_get_ready();
    hub.engines_must_be_ready_within(1000);
    let mut a = hub.connect("fake");
    let answer = a.call("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "client-a", "version": "1.0" } }));
    let said = answer["error"]["message"].as_str().unwrap_or_else(|| panic!("no error: {answer}"));
    assert!(said.contains("The engine did not get ready within 1 second: it was ended"), "{said}");
    let status = hub.status(port).expect("the server answers");
    assert!(status["lastError"].as_str().is_some_and(|why| why.contains("did not get ready within 1 second")), "{status}");
    // The engine's process, as the server's log names it: on a slow machine the engine may be
    // ended before it has even written down that it started.
    let log = fs::read_to_string(hub.home.join("logs").join("fake.log")).unwrap_or_default();
    let started: u64 = log
        .split("Engine started (pid ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .and_then(|pid| pid.parse().ok())
        .unwrap_or_else(|| panic!("the engine was started: {log}"));
    // Seen now, it may already have ended: then nothing runs under its id, or a later program
    // does, which started after it.
    wait_gone("the engine that hung", &[Process::seen(started)]);
}

/// A live server's documents are in the open app, which stays: its quiet stop only detaches the
/// app's tool, and the session is told nothing.
fn a_quiet_live_server_keeps_the_apps_documents() {
    let hub = TestHub::new("a_quiet_live_server_keeps_the_apps_documents");
    let (_, live_port, _) = hub.add_live_app("fake");
    hub.stop_quiet_engines_after(0.02);
    let mut a = hub.connect("fake-live");
    a.initialize("client-a");
    assert_eq!(content(&a.tool("echo", json!({ "text": "in the app" })))["text"], "in the app");
    hub.wait_for_server(live_port, "the tool to detach", |status| status["engine"]["state"] == "idle");
    let again = a.tool("echo", json!({ "text": "still there?" }));
    assert_eq!(again["isError"], false, "{again}");
    assert_eq!(content(&again)["text"], "still there?");
    let log = fs::read_to_string(hub.home.join("logs").join("fake-live.log")).unwrap_or_default();
    assert!(log.contains("which stays open"), "{log}");
}

fn a_quiet_private_engine_is_stopped_and_its_session_told() {
    let hub = TestHub::new("a_quiet_private_engine_is_stopped_and_its_session_told");
    let port = hub.add_app("fake");
    // 3 seconds: the first call must reach the private engine before it counts as quiet, also on
    // a slow machine running every test at once.
    hub.stop_quiet_engines_after(0.05);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("workspace_open", json!({}));
    let first = content(&a.tool("echo", json!({ "text": "apart" })))["pid"].clone();
    let first_engine = seen(&first);
    hub.wait_for_server(port, "the private engine to stop", |status| status["workspaces"][0]["state"] == "idle");
    wait_gone("the quiet private engine", &[first_engine]);
    // The hub's own tools aren't the call that is told.
    let listed = text_json(&a.tool("workspace_list", json!({})));
    assert_eq!(listed["current"], "w1", "{listed}");
    let told = a.tool("echo", json!({ "text": "where was I?" }));
    assert_eq!(told["isError"], true, "{told}");
    assert!(text(&told).starts_with("The fake engine was stopped after 3 seconds with no request"), "{told}");
    let again = content(&a.tool("echo", json!({ "text": "again" })))["pid"].clone();
    assert_ne!(again, first);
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

/// A session's first call while another works in the same app is answered with the one-time
/// notice; returns it.
fn told_another_is_working(session: &mut Session) -> Value {
    let told = session.tool("echo", json!({ "text": "anyone here?" }));
    assert_eq!(told["isError"], true, "{told}");
    assert!(text(&told).starts_with("Another AI session ("), "{told}");
    told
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

fn a_session_that_is_done_frees_the_app() {
    let hub = TestHub::new("a_session_that_is_done_frees_the_app");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    // Connected, but it never asks the app for anything (as AI clients connect to every app).
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    let first = content(&a.tool("echo", json!({ "text": "working" })))["pid"].clone();
    let first_engine = seen(&first);

    // Done: the engine stops now, not after the idle wait. b never used it, so it doesn't hold it.
    let released = a.tool("app_release", json!({}));
    assert_eq!(released["isError"], false, "{released}");
    assert_eq!(
        text(&released),
        "Released: the fake engine has stopped, freeing its memory and letting the app be updated. The next call starts it again, without the \
         documents that were open."
    );
    hub.wait_for_server(port, "the engine to stop", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
    wait_gone("the released engine", &[first_engine]);
    // The next call starts it again, with nothing to be told: the session asked for it.
    let again = a.tool("echo", json!({ "text": "one more thing" }));
    assert_eq!(again["isError"], false, "{again}");
    assert_ne!(content(&again)["pid"], first);

    // While another session uses it, it keeps running for that one.
    told_another_is_working(&mut b);
    b.tool("echo", json!({ "text": "my turn" }));
    let released = a.tool("app_release", json!({}));
    assert_eq!(text(&released), "Released. client-b also used fake recently, so it keeps running for them; it stops by itself once nobody uses it.");
    assert_eq!(hub.status(port).expect("the server answers")["engine"]["state"], "ready");

    // In a private workspace it is alone in, the workspace ends.
    a.tool("workspace_open", json!({}));
    a.tool("echo", json!({ "text": "apart" }));
    let released = a.tool("app_release", json!({}));
    assert_eq!(text(&released), "Released: workspace `w1` has ended, with its engine. This session is back on the shared engine.");
    hub.wait_for_server(port, "the workspace to end", |status| status["workspaces"] == json!([]));
}

/// A live server's session that is done lets go of the app, which stays open.
fn a_live_session_that_is_done_lets_the_app_be() {
    let hub = TestHub::new("a_live_session_that_is_done_lets_the_app_be");
    let (_, live_port, control) = hub.add_live_app("fake");
    let mut a = hub.connect("fake-live");
    a.initialize("client-a");
    a.tool("echo", json!({ "text": "in the app" }));
    let released = a.tool("app_release", json!({}));
    assert_eq!(text(&released), "Released: this server has let go of fake, which stays open with its documents. The next call attaches to it again.");
    hub.wait_for_server(live_port, "the tool to let go", |status| status["engine"]["state"] == "idle");
    assert!(port_in_use(control), "the app is still open");
    assert_eq!(content(&a.tool("echo", json!({ "text": "back" })))["text"], "back");
}
