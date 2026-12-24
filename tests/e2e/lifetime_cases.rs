//! How long servers and engines run: what stops them when nothing uses them, and that nothing they
//! started stays behind, however they end.

use crate::scenarios::Test;
use crate::support::{
    arg, content, kill_hard, latest_child, let_go_of, library_at, listed, log, port_in_use, seen, servers_in, skip, text, text_json, told_another_is_working,
    use_test_client, wait_for, wait_gone, Process, Raw, TestHub,
};
use serde_json::{json, Value};
use std::time::Duration;
use std::{fs, thread};

pub const ALL: &[Test] = &[
    ("turning_an_app_off_stops_its_server", turning_an_app_off_stops_its_server),
    ("a_server_nothing_uses_stops_and_the_next_session_starts_it", a_server_nothing_uses_stops_and_the_next_session_starts_it),
    ("a_quiet_session_does_not_keep_the_engine_running", a_quiet_session_does_not_keep_the_engine_running),
    ("requests_wake_a_quiet_engine_on_its_library", requests_wake_a_quiet_engine_on_its_library),
    ("everything_an_engine_started_ends_with_it", everything_an_engine_started_ends_with_it),
    ("an_engine_s_child_is_its_own_when_its_id_was_used_before", an_engine_s_child_is_its_own_when_its_id_was_used_before),
    ("a_process_is_told_from_a_later_one_with_its_id", a_process_is_told_from_a_later_one_with_its_id),
    ("an_engine_that_ignores_its_closed_input_is_ended", an_engine_that_ignores_its_closed_input_is_ended),
    ("a_server_ended_hard_leaves_nothing_running", a_server_ended_hard_leaves_nothing_running),
    ("a_signal_stops_the_server_and_its_engines", a_signal_stops_the_server_and_its_engines),
    ("a_port_a_program_being_started_has_a_copy_of_is_let_go_of", a_port_a_program_being_started_has_a_copy_of_is_let_go_of),
    ("turning_an_app_off_ends_every_engine_and_what_they_started", turning_an_app_off_ends_every_engine_and_what_they_started),
    ("a_cancelled_request_doesnt_keep_the_engine_running", a_cancelled_request_doesnt_keep_the_engine_running),
    ("an_engine_that_never_gets_ready_is_ended", an_engine_that_never_gets_ready_is_ended),
    ("a_quiet_live_server_keeps_the_apps_documents", a_quiet_live_server_keeps_the_apps_documents),
    ("a_quiet_private_engine_is_stopped_and_its_session_told", a_quiet_private_engine_is_stopped_and_its_session_told),
    ("a_session_that_is_done_frees_the_app", a_session_that_is_done_frees_the_app),
    ("a_live_session_that_is_done_lets_the_app_be", a_live_session_that_is_done_lets_the_app_be),
];

fn turning_an_app_off_stops_its_server() {
    let hub = TestHub::new("turning_an_app_off_stops_its_server");
    let client_file = use_test_client(&hub);
    let port = hub.add_app("fake");

    // On: registered with the client, and its server running.
    hub.run(&["on", "fake"]);
    let entry = servers_in(&client_file)["fake"].clone();
    assert_eq!(entry["args"], json!(["connect", "fake"]), "{entry}");
    // The same program, though perhaps by another path (macOS's temporary folder is behind a link).
    let command = entry["command"].as_str().unwrap_or_else(|| panic!("no command in {entry}"));
    assert_eq!(fs::canonicalize(command).ok(), fs::canonicalize(hub.program()).ok(), "{entry}");
    hub.wait_for_server(port, "the server", |status| status["app"] == "fake" && status["engine"]["state"] == "ready");
    let shown = listed(&hub, "fake");
    assert_eq!(shown["state"], "On", "{shown}");
    let mut a = hub.connect("fake");
    a.initialize("client-a");

    // Off: out of the client, and nothing listens on the port any more.
    hub.run(&["off", "fake"]);
    assert_eq!(servers_in(&client_file), json!({}));
    assert!(let_go_of(port), "the server still runs");
    let shown = listed(&hub, "fake");
    assert_eq!(shown["state"], "Off", "{shown}");
    // A session that was open is told the server is gone, instead of waiting on it.
    let answer = a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "still there?" } }));
    assert!(answer.get("error").is_some(), "{answer}");
}

/// A request over a connection of its own, without the bridge and without initializing.
fn raw_request(port: u16, token: &str, request: Value) -> Value {
    let mut raw = Raw::open(port).expect("the server takes connections");
    raw.send(&json!({ "hub": "hello", "token": token, "v": 1 }));
    raw.send(&request);
    raw.answer(&request["id"]).expect("an answer")
}

/// The server and its shared engine, from its status, as they are now.
fn pids(hub: &TestHub, port: u16) -> (Process, Process) {
    let status = hub.wait_for_server(port, "the engine to be ready", |status| status["engine"]["state"] == "ready");
    (seen(&status["pid"]), seen(&status["engine"]["pid"]))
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
    assert!(let_go_of(port));
    let log = log(&hub, "fake");
    assert!(log.contains("Nothing has used this server for 1 second: it stops."), "{log}");
    // `crafthub list` says it plainly; the app is as ready for the next session as ever.
    let shown = listed(&hub, "fake");
    assert_eq!(shown["state"], "Ready", "{shown}");
    assert_eq!(shown["detail"], "starts with the next session", "{shown}");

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
    let shown = listed(&hub, "fake");
    assert_eq!(shown["detail"], "idle: starts on the next request", "{shown}");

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
    // 3 seconds: the library must be opened, and the three requests below made, before the engine
    // counts as quiet, also on a slow machine running every test at once.
    hub.stop_quiet_engines_after(0.05);
    let library = library_at(hub.user.join("Photos").join("Spain"));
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

/// Every way an engine stops ends the programs it started too: a library change, a private
/// workspace ending, a crash, the server stopping.
fn everything_an_engine_started_ends_with_it() {
    let hub = TestHub::new("everything_an_engine_started_ends_with_it");
    let port = hub.add_app("fake");
    hub.stop_idle_engines_after(0.02);
    hub.engines_start_a_child();
    let library = library_at(hub.user.join("Photos").join("Spain"));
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

    // A private workspace that ends takes its engine's child along. Another session stays on the
    // shared engine, which would otherwise be unused meanwhile, and stopped.
    let mut b = hub.connect("fake");
    b.initialize("client-b");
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
    drop((a, b));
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
    let log = log(&hub, "fake");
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

/// A program that is being started has a copy of the port until it runs: a check that a server let
/// go of it failed now and then, when another test was starting one (macOS and Linux, 2026-12-24).
fn a_port_a_program_being_started_has_a_copy_of_is_let_go_of() {
    #[cfg(windows)]
    skip("on Windows a program being started has no copy of what is open");
    #[cfg(unix)]
    {
        use std::io::{Read, Write};
        use std::os::unix::{net::UnixStream, process::CommandExt};

        let port = crate::support::free_port();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).expect("the port is free");
        let (mut here, mut there) = UnixStream::pair().expect("a pair of connections");
        there.set_read_timeout(Some(Duration::from_secs(10))).expect("a time to wait");
        let mut program = std::process::Command::new("true");
        // It says that it is there, and runs when it is told to.
        // SAFETY: only writes and reads, which are async-signal-safe.
        unsafe {
            program.pre_exec(move || {
                there.write_all(b"x")?;
                there.read_exact(&mut [0])
            });
        }
        let starting = thread::spawn(move || program.status());
        here.read_exact(&mut [0]).expect("it is being started");
        drop(listener);
        assert!(port_in_use(port), "it has a copy of the port");
        here.write_all(b"x").expect("it waits to be told");
        assert!(let_go_of(port));
        assert!(starting.join().expect("it was started").is_ok_and(|status| status.success()));
    }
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
    let log = log(&hub, "fake");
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
    assert!(let_go_of(port));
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
    let log = log(&hub, "fake");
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
    let log = log(&hub, "fake-live");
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
