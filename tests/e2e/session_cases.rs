//! Sessions and servers when something is off: a token file cut short, a server that goes away
//! under an open session, a session that leaves in the middle of a request or stops reading,
//! lines that aren't JSON, a request the client cancels. What must never happen: a session stuck
//! for good, another session hurt, an answer to a request the client gave up on.

use crate::scenarios::Test;
use crate::support::{
    content, echo_once_back, greet, initialize_request, kill_hard, let_go_of, let_in, listen_on, log, port_in_use, server_starts, use_test_client, wait_for,
    wait_gone, Process, Program, Session, TestHub, DEADLINE,
};
use crafthub::greeting::Greeting;
use crafthub::protocol;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const ALL: &[Test] = &[
    ("a_token_file_left_empty_is_replaced_and_everything_connects", a_token_file_left_empty_is_replaced_and_everything_connects),
    ("a_token_file_cut_short_is_replaced_and_everything_connects", a_token_file_cut_short_is_replaced_and_everything_connects),
    ("a_token_that_cant_be_kept_is_said_and_nothing_waits_for_it", a_token_that_cant_be_kept_is_said_and_nothing_waits_for_it),
    ("bridges_that_start_together_on_a_broken_token_file_all_connect", bridges_that_start_together_on_a_broken_token_file_all_connect),
    ("a_request_cancelled_before_a_restart_gets_no_answer", a_request_cancelled_before_a_restart_gets_no_answer),
    ("a_request_cancelled_while_it_waits_for_the_engine_never_runs", a_request_cancelled_while_it_waits_for_the_engine_never_runs),
    ("a_session_that_starts_as_the_server_restarts_gets_the_next_ones_answer", a_session_that_starts_as_the_server_restarts_gets_the_next_ones_answer),
    ("an_engines_answer_to_a_cancelled_request_reaches_nobody", an_engines_answer_to_a_cancelled_request_reaches_nobody),
    ("a_session_open_when_the_app_is_turned_off_doesnt_turn_it_on_again", a_session_open_when_the_app_is_turned_off_doesnt_turn_it_on_again),
    ("a_server_that_dies_while_the_app_is_on_is_started_again_by_its_session", a_server_that_dies_while_the_app_is_on_is_started_again_by_its_session),
    ("a_session_that_arrives_as_its_server_stops_starts_a_new_one", a_session_that_arrives_as_its_server_stops_starts_a_new_one),
    ("a_check_made_as_the_server_stops_waits_for_the_next_one", a_check_made_as_the_server_stops_waits_for_the_next_one),
    ("a_server_whose_port_is_another_programs_gives_up_on_it", a_server_whose_port_is_another_programs_gives_up_on_it),
    ("a_server_slow_to_answer_is_still_the_apps_own", a_server_slow_to_answer_is_still_the_apps_own),
    ("a_status_question_left_open_does_not_keep_an_unused_server", a_status_question_left_open_does_not_keep_an_unused_server),
    ("an_unused_server_writes_what_it_has_answered_before_it_stops", an_unused_server_writes_what_it_has_answered_before_it_stops),
    ("a_server_told_to_stop_is_heard_out", a_server_told_to_stop_is_heard_out),
    ("a_session_that_leaves_mid_request_leaves_nothing_pending", a_session_that_leaves_mid_request_leaves_nothing_pending),
    ("a_session_that_stops_reading_is_disconnected_and_the_others_carry_on", a_session_that_stops_reading_is_disconnected_and_the_others_carry_on),
    ("lines_that_are_not_json_get_a_parse_error_and_the_connection_goes_on", lines_that_are_not_json_get_a_parse_error_and_the_connection_goes_on),
    ("a_greeting_past_the_limit_is_refused_even_with_the_right_token", a_greeting_past_the_limit_is_refused_even_with_the_right_token),
    ("a_connection_that_never_shows_the_token_is_let_go", a_connection_that_never_shows_the_token_is_let_go),
    ("the_doctor_reports_a_stopped_app", the_doctor_reports_a_stopped_app),
    ("the_doctor_checks_a_running_app_end_to_end", the_doctor_checks_a_running_app_end_to_end),
    ("the_doctor_names_another_program_on_the_port_and_a_free_one", the_doctor_names_another_program_on_the_port_and_a_free_one),
];

/// A connection of the test's own to a server, which can send what no client would: lines that
/// aren't JSON, bytes that aren't text, a first line with no end. (The harness's `Raw` sends JSON
/// only.)
struct Wire {
    reader: BufReader<TcpStream>,
    stream: TcpStream,
}

/// Whether a read gave up waiting, rather than finding the connection closed.
fn timed_out(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

impl Wire {
    fn open(port: u16) -> Wire {
        let stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(5)).expect("the server takes connections");
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        stream.set_write_timeout(Some(DEADLINE)).unwrap();
        stream.set_nodelay(true).unwrap();
        Wire { reader: BufReader::new(stream.try_clone().unwrap()), stream }
    }

    /// A connection the server has let in.
    fn hello(hub: &TestHub, port: u16) -> Wire {
        let mut wire = Wire::open(port);
        assert!(greet(&hub.token().expect("the hub has a token"), &mut wire.reader, &wire.stream), "the server lets it in");
        wire
    }

    fn write(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).expect("the server reads what it is sent");
    }

    fn line(&mut self, line: &str) {
        self.write(format!("{line}\n").as_bytes());
    }

    fn send(&mut self, message: &Value) {
        self.line(&message.to_string());
    }

    /// The next message, or `None` once the server has closed the connection. Fails the test when
    /// nothing comes in time.
    fn read(&mut self) -> Option<Value> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(serde_json::from_str(&line).unwrap_or(Value::String(line))),
            Err(e) if timed_out(&e) => panic!("the server neither said anything nor closed the connection within {DEADLINE:?}"),
            // Closed with what this side still sent unread: a reset.
            Err(_) => None,
        }
    }

    /// The answer to the request with this id.
    fn answer(&mut self, id: &Value) -> Value {
        loop {
            let message = self.read().unwrap_or_else(|| panic!("the server closed the connection before answering {id}"));
            if message.get("id") == Some(id) && message.get("method").is_none() {
                return message;
            }
        }
    }

    /// Reads, dropping what arrives, until the server closes the connection. Fails the test when
    /// it doesn't.
    fn read_to_end(&mut self) {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match self.reader.read(&mut buffer) {
                Ok(0) => return,
                Ok(_) => continue,
                Err(e) if timed_out(&e) => panic!("the server did not close the connection within {DEADLINE:?}"),
                Err(_) => return,
            }
        }
    }
}

// ------------------------------------------------------------ the token

fn a_token_file_left_empty_is_replaced_and_everything_connects() {
    connects_on_a_broken_token_file("a_token_file_left_empty_is_replaced_and_everything_connects", "");
}

fn a_token_file_cut_short_is_replaced_and_everything_connects() {
    connects_on_a_broken_token_file("a_token_file_cut_short_is_replaced_and_everything_connects", "abc");
}

/// A token file that holds no token (a disk that filled up, an editor that emptied it): every
/// program used to make up a token of its own, so nothing could connect. Now the first one writes
/// a new token in its place and the others read it.
fn connects_on_a_broken_token_file(name: &str, broken: &str) {
    let hub = TestHub::new(name);
    let file = hub.home.join("access-token");
    fs::write(&file, broken).unwrap();
    #[cfg(unix)]
    {
        // Readable by others, as a file made by hand may be: the new token must not be.
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let port = hub.add_app("fake");

    // The bridge and the server it starts agree on a token: the session works.
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    assert_eq!(content(&a.tool("echo", json!({ "text": "through" })))["text"], "through");

    // The file holds it, and nothing else.
    let written = fs::read_to_string(&file).unwrap();
    assert!(written.len() == 64 && written.bytes().all(|b| b.is_ascii_hexdigit()), "not a token: {written:?}");
    // Programs started later read the same one: the panel's way in (the harness reads the file),
    // another bridge, a check.
    let status = hub.status(port).expect("the server takes the token in the file");
    assert_eq!(status["sessions"], 1, "{status}");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    let checked = hub.run(&["check", "fake"]);
    assert!(checked.contains("OK"), "{checked}");
    assert_eq!(fs::read_to_string(&file).unwrap(), written, "the token was replaced again");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the token file is readable by others: {mode:o}");
    }
}

/// An AI client starts the bridges of all its apps at once, and each starts its server: with the
/// token file broken, several of them find it so at the same moment. They must still end up with
/// the token the servers take. (A race: each round gives it eight programs at once.)
fn bridges_that_start_together_on_a_broken_token_file_all_connect() {
    for round in 1..=3 {
        let hub = TestHub::new(&format!("bridges_that_start_together_on_a_broken_token_file_all_connect-{round}"));
        fs::write(hub.home.join("access-token"), "").unwrap();
        let apps: Vec<String> = (1..=8).map(|n| format!("app{n}")).collect();
        for app in &apps {
            hub.add_app(app);
        }
        let mut sessions: Vec<Session> = apps.iter().map(|app| hub.connect(app)).collect();
        for (app, session) in apps.iter().zip(&mut sessions) {
            // A bridge whose token the server refuses ends, saying the token differs.
            let init = session.call("initialize", initialize_request(json!(1), app)["params"].clone());
            assert!(init.get("result").is_some(), "round {round}, {app}: {init}");
        }
    }
}

/// The hub's folder can't be written (a full disk, a drive that has gone), and something listens on
/// an app's port: whatever asks it who it is needs the token, and used to wait for it for good.
fn a_token_that_cant_be_kept_is_said_and_nothing_waits_for_it() {
    let hub = TestHub::new("a_token_that_cant_be_kept_is_said_and_nothing_waits_for_it");
    let port = hub.add_app("fake");
    // A folder in its place can be neither read nor replaced.
    let _ = fs::remove_file(hub.home.join("access-token"));
    fs::create_dir(hub.home.join("access-token")).unwrap();
    let _listening = listen_on(port);
    let listed = hub.run(&["list"]);
    assert!(listed.contains("fake"), "{listed}");
    for args in [["connect", "fake"], ["serve", "fake"]] {
        let said = hub.run_failing(&args);
        assert!(said.contains("cannot keep a token in"), "{args:?}: {said}");
    }
}

// ------------------------------------------------------------ cancelled requests

fn cancel(session: &mut Session, id: &Value) {
    session.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id, "reason": "the person pressed Esc" } }));
}

/// The client gave up on a request, then the server restarted: the bridge must not answer the
/// request it was told to forget with "restarted during the request". (A request still under way
/// does get that answer: see the_bridge_reconnects_when_the_server_restarts.)
fn a_request_cancelled_before_a_restart_gets_no_answer() {
    let hub = TestHub::new("a_request_cancelled_before_a_restart_gets_no_answer");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let held = a.request("tools/call", json!({ "name": "rendezvous", "arguments": { "text": "nobody comes" } }));
    hub.wait_for_server(port, "the request to reach the engine", |status| status["pending"] == 1);
    cancel(&mut a, &held);
    // The server has the cancellation, so the bridge, which forgets the request before passing it
    // on, has forgotten it.
    hub.wait_for_server(port, "the cancellation to reach the server", |status| status["pending"] == 0);

    hub.run(&["restart", "fake"]);
    hub.wait_for_server(port, "the bridge to reconnect", |status| status["sessions"] == 1 && server_starts(&hub, "fake") == 2);
    // Which hears first that its documents went with the server.
    echo_once_back(&mut a);
    let again = a.tool("echo", json!({ "text": "again" }));
    assert_eq!(content(&again)["text"], "again");
    // An answer to it would have come before the answer to the call that worked.
    let answered: Vec<Value> = a.unclaimed().into_iter().filter(|message| message.get("id") == Some(&held)).collect();
    assert_eq!(answered, Vec::<Value>::new(), "the cancelled request was answered");
}

/// A request that arrives while the engine starts waits for it. What else its session says is heard
/// meanwhile: a ping is answered, and the request it gives up on is never made.
fn a_request_cancelled_while_it_waits_for_the_engine_never_runs() {
    let hub = TestHub::new("a_request_cancelled_while_it_waits_for_the_engine_never_runs");
    let port = hub.add_app("fake");
    hub.stop_quiet_engines_after(0.05);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    hub.wait_for_server(port, "the engine to stop", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
    // Long enough for what follows to happen meanwhile on a slow computer.
    hub.engines_take_to_start(Duration::from_secs(4));

    // Every session hears an announcement, when it is made.
    let given_up = a.request("tools/call", json!({ "name": "announce", "arguments": { "text": "never said" } }));
    let kept = a.request("tools/call", json!({ "name": "announce", "arguments": { "text": "said" } }));
    assert!(a.call("ping", json!({})).get("result").is_some());
    assert_eq!(a.unclaimed(), Vec::<Value>::new(), "the ping didn't wait for the engine");
    cancel(&mut a, &given_up);
    assert_eq!(content(&a.answer(&kept)["result"])["text"], "said");
    let announced = b.expect("the announcement", |message| message["method"] == "notifications/message");
    assert_eq!(announced["params"]["data"], "said", "{announced}");
    assert!(a.unclaimed().iter().all(|message| message["id"] != given_up), "{:?}", a.unclaimed());
}

/// An AI client that starts while the server is being restarted, its engine still loading, is
/// answered by the next server, not told that this one has failed.
fn a_session_that_starts_as_the_server_restarts_gets_the_next_ones_answer() {
    let hub = TestHub::new("a_session_that_starts_as_the_server_restarts_gets_the_next_ones_answer");
    hub.engines_never_get_ready();
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    let initialize = initialize_request(json!("start"), "client-a");
    a.send(&initialize);
    hub.wait_for_server(port, "the engine to be starting", |status| status["engine"]["state"] == "starting" && status["engine"]["pid"] != 0);
    // Until its `initialize` has surely arrived.
    thread::sleep(Duration::from_millis(500));
    hub.engines_get_ready();
    hub.run(&["restart", "fake"]);
    let answer = a.answer(&json!("start"));
    assert_eq!(answer["result"]["serverInfo"]["name"], "fake-engine", "{answer}");
}

/// An engine that answers a request after it was cancelled (it had finished, or ignores
/// cancellations): the answer goes to nobody, not to the session under the id it gave up on.
fn an_engines_answer_to_a_cancelled_request_reaches_nobody() {
    let hub = TestHub::new("an_engines_answer_to_a_cancelled_request_reaches_nobody");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let given_up = a.request("tools/call", json!({ "name": "rendezvous", "arguments": { "text": "given up" } }));
    hub.wait_for_server(port, "the request to reach the engine", |status| status["pending"] == 1);
    cancel(&mut a, &given_up);
    hub.wait_for_server(port, "the cancellation to reach the server", |status| status["pending"] == 0);

    // The engine still holds it: the second rendezvous answers both, this one first.
    let second = a.tool("rendezvous", json!({ "text": "second" }));
    assert_eq!(content(&second)["text"], "second", "{second}");
    // The engine answers in order, so this answer comes after its answer to the cancelled one.
    a.tool("echo", json!({ "text": "after" }));
    let answered: Vec<Value> = a.unclaimed().into_iter().filter(|message| message.get("id") == Some(&given_up)).collect();
    assert_eq!(answered, Vec::<Value>::new(), "the cancelled request was answered");
    assert_eq!(hub.status(port).expect("the server answers")["pending"], 0);
}

// ------------------------------------------------------------ a server that goes away

/// Turning an app off takes it out of the AI clients, then stops its server. A session still
/// open looks for the server for a while, and would start it again if the app were on (see
/// a_server_that_dies_while_the_app_is_on_is_started_again_by_its_session): it mustn't here.
fn a_session_open_when_the_app_is_turned_off_doesnt_turn_it_on_again() {
    let hub = TestHub::new("a_session_open_when_the_app_is_turned_off_doesnt_turn_it_on_again");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("echo", json!({ "text": "on" }));

    hub.run(&["off", "fake"]);
    assert!(let_go_of(port), "the server still runs");
    assert_eq!(server_starts(&hub, "fake"), 1);
    wait_for("the bridge to see the server go", || log(&hub, "fake-client").contains("reconnecting").then_some(()));
    let gone = Instant::now();
    // The bridge would start a server 2 seconds in; it looks for 40, then gives up. The port stays
    // free all along, and a call meanwhile is answered rather than left waiting.
    let mut asked = false;
    loop {
        let said = log(&hub, "fake-client");
        // Counted in its log, not by its port: once free, the port may be given to another test.
        assert_eq!(server_starts(&hub, "fake"), 1, "a server runs again for an app turned off: {said}");
        if said.contains("The server is gone: closing") {
            break;
        }
        if !asked && gone.elapsed() > Duration::from_secs(3) {
            let answer = a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "still there?" } }));
            assert!(answer.get("error").is_some(), "{answer}");
            asked = true;
        }
        assert!(gone.elapsed() < DEADLINE, "the bridge never gave up: {said}");
        thread::sleep(Duration::from_millis(100));
    }
    assert!(asked, "the bridge gave up within 3 seconds");
    let said = log(&hub, "fake-client");
    assert!(!said.contains("starting it"), "{said}");
    assert_eq!(hub.engine_starts().len(), 1);
}

/// A server that crashes (or is ended from the task manager) while the app is on: the session's
/// bridge starts it again and carries on, without the client having to restart.
fn a_server_that_dies_while_the_app_is_on_is_started_again_by_its_session() {
    let hub = TestHub::new("a_server_that_dies_while_the_app_is_on_is_started_again_by_its_session");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("echo", json!({ "text": "before" }));
    let before = hub.status(port).expect("the server answers");

    kill_hard(before["pid"].as_u64().expect("the server's process id"));
    // The new server and its engine are told by when they started: a process id may be the old
    // one's again, as Windows gives them out quickly.
    let after = hub.wait_for_server(port, "the bridge to start the server again", |status| {
        status["sessions"] == 1 && status["startedAt"].as_u64() > before["startedAt"].as_u64()
    });
    assert_eq!(after["sessionNames"], json!(["client-a 1.0"]), "{after}");
    // Which hears first that its documents went with the server.
    echo_once_back(&mut a);
    let again = a.tool("echo", json!({ "text": "after" }));
    assert_eq!(content(&again)["text"], "after");
    assert!(content(&again)["pid"].as_u64().is_some(), "{again}");
    assert_eq!(hub.engine_starts().len(), 2, "a new engine, with the new server");
    let said = log(&hub, "fake-client");
    assert!(said.contains("The server has not come back, and the app is on: starting it"), "{said}");
}

/// A server that is stopping: for a moment its port is still held, and connections are let go
/// unanswered.
fn a_server_on_its_way_out(port: u16) -> thread::JoinHandle<()> {
    let stopping = Program::on(port, drop);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(1500));
        drop(stopping);
    })
}

/// A session that arrives just as the app's idle server stops finds the port still held, for an
/// instant, by something that no longer answers: it waits for the port and starts a new server.
fn a_session_that_arrives_as_its_server_stops_starts_a_new_one() {
    let hub = TestHub::new("a_session_that_arrives_as_its_server_stops_starts_a_new_one");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    // 1.2 seconds instead of 10 minutes: the server `on` starts has stopped before the session.
    hub.stop_idle_engines_after(0.02);
    hub.run(&["on", "fake"]);
    wait_for("the unused server to stop", || (hub.status(port).is_none() && !port_in_use(port)).then_some(()));
    // The one the session starts waits for it, however long it takes to connect.
    hub.stop_idle_engines_after(10.0);

    let stopping = a_server_on_its_way_out(port);
    let mut a = hub.connect("fake");
    let init = a.initialize("client-a");
    assert_eq!(init["serverInfo"]["name"], "fake-engine", "{init}");
    let _ = stopping.join();
    assert_eq!(content(&a.tool("echo", json!({ "text": "hello" })))["text"], "hello");
    assert_eq!(server_starts(&hub, "fake"), 2, "{}", log(&hub, "fake"));
}

/// So does a check made as the server stops. With no server, there is no library to close.
fn a_check_made_as_the_server_stops_waits_for_the_next_one() {
    let hub = TestHub::new("a_check_made_as_the_server_stops_waits_for_the_next_one");
    let port = hub.add_app("fake");
    let stopping = a_server_on_its_way_out(port);
    let said = hub.run(&["close-library", "fake"]);
    assert!(said.contains("fake: library closed"), "{said}");
    let _ = stopping.join();
    let stopping = a_server_on_its_way_out(port);
    let said = hub.run(&["check", "fake"]);
    assert!(said.contains("fake-engine 1.0"), "{said}");
    let _ = stopping.join();
    assert_eq!(server_starts(&hub, "fake"), 1, "{}", log(&hub, "fake"));
}

/// Another program took the port in the moment between the look at it and the server's start. The
/// server doesn't stay to take the port over whenever that program ends, long after whoever asked
/// for it was told that it couldn't start.
fn a_server_whose_port_is_another_programs_gives_up_on_it() {
    let hub = TestHub::new("a_server_whose_port_is_another_programs_gives_up_on_it");
    let port = hub.add_app("fake");
    // It takes connections and says nothing, so each look at the port takes seconds.
    let _other = Program::on(port, |connection| {
        BufReader::new(connection).lines().count();
    });
    let began = Instant::now();
    hub.run_failing(&["serve", "fake"]);
    assert!(log(&hub, "fake").contains(&format!("Cannot use port {port}")), "{}", log(&hub, "fake"));
    assert!(began.elapsed() < Duration::from_secs(40), "it went on trying for {:?}", began.elapsed());
}

/// On a busy computer the app's own server can take seconds to say that it is there. It is given
/// as long as it has for what it is asked, and never called another program.
fn a_server_slow_to_answer_is_still_the_apps_own() {
    let hub = TestHub::new("a_server_slow_to_answer_is_still_the_apps_own");
    let port = hub.add_app("fake");
    let home = hub.home.clone();
    let _slow = Program::on(port, move |connection| {
        let Some(asked) = let_in(&home, &connection) else { return };
        for line in asked.lines().map_while(Result::ok) {
            let asked: Value = serde_json::from_str(&line).expect("the hub speaks JSON");
            let result = match asked["method"].as_str().unwrap_or_default() {
                "hub/status" => {
                    thread::sleep(Duration::from_millis(4500));
                    json!({ "app": "fake", "engine": { "state": "ready" } })
                }
                "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "slow-engine", "version": "1.0" } }),
                "tools/list" => json!({ "tools": [{ "name": "echo" }] }),
                "hub/closeLibrary" => json!({ "ok": true }),
                _ => continue,
            };
            let _ = writeln!(&connection, "{}", json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }));
        }
    });
    thread::scope(|scope| {
        for (command, done) in [("check", "slow-engine 1.0"), ("close-library", "fake: library closed")] {
            let hub = &hub;
            scope.spawn(move || {
                let said = hub.run(&[command, "fake"]);
                assert!(said.contains(done), "`crafthub {command} fake`: {said}");
            });
        }
    });
}

/// Asking a server's status isn't using it, however long whoever asked stays connected: on a busy
/// computer the server may hear only seconds later that they have left. A session on the same
/// connection is.
fn a_status_question_left_open_does_not_keep_an_unused_server() {
    let hub = TestHub::new("a_status_question_left_open_does_not_keep_an_unused_server");
    let port = hub.add_app("fake");
    // 1.2 seconds instead of 10 minutes.
    hub.stop_idle_engines_after(0.02);
    // This session keeps the server until the two connections are made, however long that takes.
    let mut first = hub.connect("fake");
    first.initialize("client-first");
    let ask = |port: u16| {
        let mut asking = hub.hub_connection(port).expect("the server takes connections");
        asking.send(&json!({ "jsonrpc": "2.0", "id": "status", "method": "hub/status" }));
        assert_eq!(asking.answer(&json!("status")).expect("the server answers")["result"]["app"], "fake");
        asking
    };
    let mut session = ask(port);
    session.send(&initialize_request(json!(1), "client-a"));
    assert!(session.answer(&json!(1)).expect("the server answers").get("result").is_some());
    let _asking = ask(port);
    drop(first);
    hub.wait_for_server(port, "the first session to leave", |status| status["sessionNames"] == json!(["client-a 1.0"]));
    thread::sleep(Duration::from_secs(3));
    assert!(port_in_use(port), "a session is connected: {}", log(&hub, "fake"));

    drop(session);
    wait_for("the unused server to stop", || (!port_in_use(port)).then_some(()));
    assert!(log(&hub, "fake").contains("Nothing has used this server for 1 second: it stops."), "{}", log(&hub, "fake"));
}

/// What the server has answered reaches who asked, even when nothing else keeps it: it doesn't stop
/// with an answer still to be written.
fn an_unused_server_writes_what_it_has_answered_before_it_stops() {
    let hub = TestHub::new("an_unused_server_writes_what_it_has_answered_before_it_stops");
    let port = hub.add_app("fake");
    // 1.2 seconds instead of 10 minutes.
    hub.stop_idle_engines_after(0.02);
    let mut session = hub.connect("fake");
    session.initialize("client-a");
    // Far more than a connection holds by itself, as an answer repeats its request's id: until who
    // asked reads, most of it waits in the server.
    let mut asking = hub.hub_connection(port).expect("the server takes connections");
    let ids: Vec<Value> = (0..24).map(|n| json!(format!("{n} {}", "x".repeat(1 << 20)))).collect();
    for id in &ids {
        asking.send(&json!({ "jsonrpc": "2.0", "id": id, "method": "hub/status" }));
    }
    drop(session);
    thread::sleep(Duration::from_secs(3));
    let answered = ids.iter().take_while(|id| asking.answer(id).is_some_and(|answer| answer["result"]["app"] == "fake")).count();
    assert_eq!(answered, ids.len(), "the server stopped with answers still to write: {}", log(&hub, "fake"));
    wait_for("the unused server to stop", || (!port_in_use(port)).then_some(()));
}

/// What a server had answered when it was told to stop, by a restart or by a click in the panel,
/// still arrives: a client that is reading it isn't cut off in the middle.
fn a_server_told_to_stop_is_heard_out() {
    let hub = TestHub::new("a_server_told_to_stop_is_heard_out");
    let port = hub.add_app("fake");
    let mut other = hub.connect("fake");
    other.initialize("client-b");
    let mut asking = hub.hub_connection(port).expect("the server takes connections");
    asking.send(&initialize_request(json!("start"), "client-a"));
    asking.answer(&json!("start")).expect("the server answers");
    // As above: most of it waits in the server until who asked reads. Not more than a busy computer
    // reads in the 5 seconds the server gives it.
    let ids: Vec<Value> = (0..12).map(|n| json!(format!("{n} {}", "x".repeat(1 << 20)))).collect();
    for id in &ids {
        asking.send(&json!({ "jsonrpc": "2.0", "id": id, "method": "hub/status" }));
    }
    // Every session hears this: by then the server has answered what was asked before it.
    let announce = json!({ "name": "announce", "arguments": { "text": "all answered" } });
    asking.send(&json!({ "jsonrpc": "2.0", "id": "last", "method": "tools/call", "params": announce }));
    other.expect("the announcement", |message| message["method"] == "notifications/message");
    let server = Process::seen(hub.status(port).expect("the server answers")["pid"].as_u64().unwrap());
    let mut stopping = hub.hub_connection(port).expect("the server takes connections");
    stopping.send(&json!({ "jsonrpc": "2.0", "id": "stop", "method": "hub/shutdown" }));
    assert_eq!(stopping.answer(&json!("stop")).expect("the server answers")["result"]["stopping"], true);
    drop(stopping);
    thread::sleep(Duration::from_millis(300));
    let said = asking.rest().unwrap_or_else(|whole| panic!("cut off after {whole} messages: {}", log(&hub, "fake")));
    let answered: Vec<&Value> = said.iter().filter(|message| message["result"]["app"] == "fake").map(|answer| &answer["id"]).collect();
    assert_eq!(answered, ids.iter().collect::<Vec<_>>());
    drop(asking);
    // (Not its port to be free: the other session's bridge starts the next server 2 seconds later.)
    wait_gone("the server", &[server]);
}

// ------------------------------------------------------------ sessions that misbehave

/// A session that goes away (its client closed) while the engine works on its request: the
/// request is dropped, the engine carries on for the others, and its late answer goes nowhere.
fn a_session_that_leaves_mid_request_leaves_nothing_pending() {
    let hub = TestHub::new("a_session_that_leaves_mid_request_leaves_nothing_pending");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    a.request("tools/call", json!({ "name": "rendezvous", "arguments": { "text": "left behind" } }));
    let before = hub.wait_for_server(port, "the request to reach the engine", |status| status["pending"] == 1);

    drop(a);
    let after = hub.wait_for_server(port, "the request of the session that left to be dropped", |status| status["pending"] == 0 && status["sessions"] == 1);
    assert_eq!(after["sessionNames"], json!(["client-b 1.0"]), "{after}");
    // The other session isn't held up, nor told someone is working: the one that worked has left.
    let echoed = b.tool("echo", json!({ "text": "still here" }));
    assert_eq!(echoed["isError"], false, "{echoed}");
    // The engine still holds the request that was left: b's rendezvous answers it too, and that
    // answer, under a number b's requests also use, reaches nobody.
    let second = b.tool("rendezvous", json!({ "text": "from b" }));
    assert_eq!(content(&second)["text"], "from b", "{second}");
    b.tool("echo", json!({ "text": "after" }));
    let stray: Vec<Value> = b.unclaimed().into_iter().filter(|message| message.get("id").is_some()).collect();
    assert_eq!(stray, Vec::<Value>::new(), "answers b didn't ask for");
    // One engine all along.
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["engine"]["pid"], before["engine"]["pid"], "{status}");
    assert_eq!(status["engine"]["restarts"], 0, "{status}");
    assert_eq!(hub.engine_starts().len(), 1);
}

/// A connection that stops reading (a client that hangs) would make the server keep everything
/// sent its way: past a limit it is disconnected instead, and the sessions that read carry on.
fn a_session_that_stops_reading_is_disconnected_and_the_others_carry_on() {
    let hub = TestHub::new("a_session_that_stops_reading_is_disconnected_and_the_others_carry_on");
    let port = hub.add_app("fake");
    let mut b = hub.connect("fake");
    b.initialize("client-b");

    // Initialized, so the engine's notifications are sent its way too, and then never read.
    let mut stalled = Wire::hello(&hub, port);
    stalled.send(&initialize_request(json!(1), "stalled"));
    assert!(stalled.answer(&json!(1)).get("result").is_some());
    stalled.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    hub.wait_for_server(port, "both sessions", |status| status["sessions"] == 2);

    // Another connection has the engine announce to every session, many times, until the server
    // gives up on the one that doesn't read. (It never initializes, so it isn't sent the
    // announcements itself.) b reads along, every one of them. 4096 announcements of 16 KB are
    // well past what the system buffers (a few MB at most) and the server's 1024 lines.
    let mut flooder = Wire::hello(&hub, port);
    let text = "x".repeat(16 * 1024);
    let mut sent = 0u64;
    let given_up = || log(&hub, "fake").contains("stopped reading what it was sent");
    while sent < 4096 && !given_up() {
        let first = sent + 1;
        for _ in 0..64 {
            sent += 1;
            flooder.send(&json!({ "jsonrpc": "2.0", "id": sent, "method": "tools/call", "params": { "name": "announce", "arguments": { "text": text } } }));
        }
        for id in first..=sent {
            assert!(flooder.answer(&json!(id)).get("result").is_some());
        }
        for _ in first..=sent {
            b.expect("the announcement", |message| message["method"] == "notifications/message");
        }
    }

    // (It says so once the session's own thread finds it, up to a second later.)
    wait_for("the server to give up on the session that doesn't read", || given_up().then_some(()));
    // It was the one that doesn't read, and only that one.
    let said = log(&hub, "fake");
    let stalled_id = said
        .lines()
        .find_map(|line| line.split("Session ").nth(1).and_then(|rest| rest.strip_suffix(" connected (stalled 1.0)")).map(str::to_owned))
        .unwrap_or_else(|| panic!("the stalled session's number: {said}"));
    assert!(said.contains(&format!("Session {stalled_id} stopped reading what it was sent: disconnected")), "{said}");
    assert_eq!(said.matches("stopped reading").count(), 1, "{said}");
    // Its connection is closed: what reached it before is all it gets.
    stalled.read_to_end();
    let status = hub.wait_for_server(port, "the session that doesn't read to be gone", |status| status["sessions"] == 1);
    assert_eq!(status["sessionNames"], json!(["client-b 1.0"]), "{status}");

    // b never lost its connection, and works as before, on the same engine.
    assert_eq!(content(&b.tool("echo", json!({ "text": "still here" })))["text"], "still here");
    assert!(!log(&hub, "fake-client").contains("reconnecting"), "b's bridge lost its connection");
    assert_eq!(status["engine"]["restarts"], 0, "{status}");
    assert_eq!(hub.engine_starts().len(), 1);
}

// ------------------------------------------------------------ garbage on the wire

fn ping(id: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "ping" })
}

/// After the token, a line the server can't read is answered with a parse error, and the
/// connection goes on as if it hadn't come.
fn lines_that_are_not_json_get_a_parse_error_and_the_connection_goes_on() {
    let hub = TestHub::new("lines_that_are_not_json_get_a_parse_error_and_the_connection_goes_on");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut wire = Wire::hello(&hub, port);

    wire.line("this is not JSON {");
    let error = wire.read().expect("an answer to the line that isn't JSON");
    assert_eq!((&error["id"], &error["error"]["code"]), (&Value::Null, &json!(-32700)), "{error}");
    // Bytes that aren't text at all.
    wire.write(b"\xff\xfe\x00 not text\n");
    let error = wire.read().expect("an answer to the bytes that aren't text");
    assert_eq!(error["error"]["code"], -32700, "{error}");

    // A batch: each request in it is answered (one by one, or as a batch).
    wire.line(&json!([ping("p1"), ping("p2")]).to_string());
    let mut answered = Vec::new();
    while answered.len() < 2 {
        match wire.read().expect("the batch's answers") {
            Value::Array(answers) => answered.extend(answers),
            answer => answered.push(answer),
        }
    }
    let mut ids: Vec<String> = answered.iter().map(|answer| answer["id"].to_string()).collect();
    ids.sort();
    assert_eq!(ids, ["\"p1\"", "\"p2\""], "{answered:?}");
    assert!(answered.iter().all(|answer| answer["result"] == json!({})), "{answered:?}");

    // An answer to a request nobody made goes nowhere.
    wire.send(&json!({ "jsonrpc": "2.0", "id": 12345, "result": {} }));
    // The connection works for MCP as before.
    wire.send(&initialize_request(json!("init"), "raw"));
    let init = wire.answer(&json!("init"));
    assert_eq!(init["result"]["serverInfo"]["name"], "fake-engine", "{init}");
    wire.send(&json!({ "jsonrpc": "2.0", "id": "tools", "method": "tools/list", "params": {} }));
    assert!(wire.answer(&json!("tools"))["result"]["tools"].as_array().is_some_and(|tools| !tools.is_empty()));
    // And the session too.
    assert_eq!(content(&a.tool("echo", json!({ "text": "unharmed" })))["text"], "unharmed");
}

/// Before the token, the server reads at most a few kilobytes: a first line past that is refused
/// even with the right token in it, and one with no end isn't kept in memory. Neither hurts the
/// server.
fn a_greeting_past_the_limit_is_refused_even_with_the_right_token() {
    let hub = TestHub::new("a_greeting_past_the_limit_is_refused_even_with_the_right_token");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let server = hub.status(port).expect("the server answers")["pid"].clone();
    let token = hub.token().expect("the hub has a token");

    // The right first line, longer than the limit: not read whole, so not taken.
    let padded = |mut line: Value| {
        line["padding"] = json!("x".repeat(5000));
        line
    };
    let greeting = Greeting::to(port).expect("a number for the connection");
    let mut long = Wire::open(port);
    long.send(&padded(greeting.hello()));
    long.send(&ping("after"));
    assert_eq!(long.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(long.read(), None);
    // The right second one.
    let mut long = Wire::open(port);
    long.send(&greeting.hello());
    let challenge = long.read().expect("the server's answer");
    let proof = greeting.answer(&token, &protocol::challenge_of(&challenge).expect("its proof")).expect("the server has the token");
    long.send(&padded(proof));
    long.send(&ping("after"));
    assert_eq!(long.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(long.read(), None);

    // A first line that never ends: the server stops reading and lets go, rather than keep it all.
    let mut endless = Wire::open(port);
    let mut writer = endless.stream.try_clone().unwrap();
    let flood = thread::spawn(move || {
        let chunk = vec![b'x'; 64 * 1024];
        // The server closing the connection ends it with an error.
        for _ in 0..16 {
            if writer.write_all(&chunk).is_err() {
                break;
            }
        }
    });
    // The refusal, unless the reset for what it didn't read arrived first.
    if let Some(said) = endless.read() {
        assert_eq!(said, json!({ "hub": "denied" }));
        assert_eq!(endless.read(), None);
    }
    flood.join().expect("the writer ends");

    // The same server, and the session works.
    assert_eq!(hub.status(port).expect("the server answers")["pid"], server);
    assert_eq!(content(&a.tool("echo", json!({ "text": "unharmed" })))["text"], "unharmed");
}

/// A connection that never presents the token (a program that connects and waits, or that sends a
/// byte now and then) is refused after a few seconds, so it doesn't hold the server's resources for
/// good.
fn a_connection_that_never_shows_the_token_is_let_go() {
    let hub = TestHub::new("a_connection_that_never_shows_the_token_is_let_go");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let server = hub.status(port).expect("the server answers")["pid"].clone();

    let mut silent = Wire::open(port);
    let mut trickling = Wire::open(port);
    let opened = Instant::now();
    let mut writer = trickling.stream.try_clone().unwrap();
    let trickle = thread::spawn(move || {
        while opened.elapsed() < DEADLINE && writer.write_all(b"x").is_ok() {
            thread::sleep(Duration::from_millis(500));
        }
    });
    assert_eq!(silent.read(), Some(json!({ "hub": "denied" })));
    assert_eq!(silent.read(), None);
    // The refusal, unless a reset for the last byte arrived first.
    if let Some(said) = trickling.read() {
        assert_eq!(said, json!({ "hub": "denied" }));
        assert_eq!(trickling.read(), None);
    }
    // 5 seconds, with room for a slow machine.
    assert!(opened.elapsed() < Duration::from_secs(20), "let go after {:?}", opened.elapsed());
    trickle.join().expect("the writer ends");

    assert_eq!(hub.status(port).expect("the server answers")["pid"], server);
    assert_eq!(content(&a.tool("echo", json!({ "text": "unharmed" })))["text"], "unharmed");
}

// ------------------------------------------------------------ the doctor

fn the_doctor_reports_a_stopped_app() {
    let hub = TestHub::new("the_doctor_reports_a_stopped_app");
    let port = hub.add_app("fake");
    let report = hub.run(&["doctor", "fake"]);
    assert!(report.starts_with("DIAGNOSIS "), "{report}");
    assert!(report.contains("[OK]  Program "), "{report}");
    assert!(report.contains(&format!("[--]  Server    nothing is running on port {port}")), "{report}");
    assert!(report.contains("What to do:"), "{report}");
    // Asking doesn't start anything.
    assert!(!hub.server_started_on(port), "the doctor started the server");
}

fn the_doctor_checks_a_running_app_end_to_end() {
    let hub = TestHub::new("the_doctor_checks_a_running_app_end_to_end");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let report = hub.run(&["doctor", "fake"]);
    assert!(report.contains(&format!("[OK]  Server    running on port {port}")), "{report}");
    assert!(report.contains("[OK]  Engine    ready: fake-engine 1.0"), "{report}");
    assert!(report.contains("Sessions  1 connected (client-a 1.0)"), "{report}");
    assert!(report.contains("[OK]  MCP test  11 tools"), "{report}");
    // Its round trip leaves the session as it was.
    assert_eq!(content(&a.tool("echo", json!({ "text": "after the doctor" })))["text"], "after the doctor");
}

/// Another program holds the app's port, takes connections and never answers: the doctor gives it
/// the half a minute its own server may need, then says so, and which port to move the app to.
fn the_doctor_names_another_program_on_the_port_and_a_free_one() {
    let hub = Arc::new(TestHub::new("the_doctor_names_another_program_on_the_port_and_a_free_one"));
    let port = hub.add_app("fake");
    let squatter = listen_on(port);
    // Asked from another thread, so a doctor that hangs fails the test instead of hanging it.
    let (reported, report) = mpsc::channel();
    let asking = {
        let hub = hub.clone();
        thread::spawn(move || {
            let _ = reported.send(hub.run(&["doctor", "fake"]));
        })
    };
    let report = report.recv_timeout(DEADLINE);
    // A doctor stuck on the program is let go when it closes.
    drop(squatter);
    let _ = asking.join();
    let report = match report {
        Ok(report) => report,
        Err(RecvTimeoutError::Timeout) => panic!("`crafthub doctor` was still waiting for the program on port {port} after {DEADLINE:?}"),
        Err(RecvTimeoutError::Disconnected) => panic!("`crafthub doctor` failed"),
    };
    assert!(report.contains(&format!("[XX]  Port {port}  used by a program that does not answer")), "{report}");
    // The command that moves it, with a port that is free.
    let suggested = report
        .split("crafthub port fake ")
        .nth(1)
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|digits| digits.parse::<u16>().ok())
        .unwrap_or_else(|| panic!("no free port suggested: {report}"));
    assert_ne!(suggested, port, "{report}");
    assert!(let_go_of(suggested), "the suggested port {suggested} is taken: {report}");
}
