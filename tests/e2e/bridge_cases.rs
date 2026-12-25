//! The bridge when its server goes away, or can't be there at all: what its client is told, and how
//! its session goes on.

use crate::scenarios::Test;
use crate::support::{
    arg, echo_once_back, greet, kill_hard, let_in, listed, log, server_starts, servers_in, text, use_test_client, wait_for, Program, Session, TestHub,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const ALL: &[Test] = &[
    ("every_request_of_a_batch_is_answered_also_when_the_server_goes", every_request_of_a_batch_is_answered_also_when_the_server_goes),
    ("a_question_left_open_when_the_server_goes_is_withdrawn", a_question_left_open_when_the_server_goes_is_withdrawn),
    ("a_chat_with_an_app_that_was_uninstalled_is_told_so_at_once", a_chat_with_an_app_that_was_uninstalled_is_told_so_at_once),
    ("an_engine_slow_to_start_ends_no_open_session", an_engine_slow_to_start_ends_no_open_session),
    ("a_server_too_busy_to_say_who_it_is_gets_its_sessions_back", a_server_too_busy_to_say_who_it_is_gets_its_sessions_back),
    ("a_session_ends_a_connection_that_its_server_has_ended", a_session_ends_a_connection_that_its_server_has_ended),
    ("a_server_that_dies_is_started_again_for_a_client_set_up_by_hand", a_server_that_dies_is_started_again_for_a_client_set_up_by_hand),
    ("an_app_turned_off_as_a_chat_opens_stays_off", an_app_turned_off_as_a_chat_opens_stays_off),
    ("a_chat_hears_that_its_tools_may_have_changed_with_a_new_server", a_chat_hears_that_its_tools_may_have_changed_with_a_new_server),
    ("a_connection_lost_to_a_server_that_goes_on_costs_a_session_nothing", a_connection_lost_to_a_server_that_goes_on_costs_a_session_nothing),
    ("what_was_open_on_the_shared_engine_is_said_to_be_gone_after_a_restart_too", what_was_open_on_the_shared_engine_is_said_to_be_gone_after_a_restart_too),
    ("a_session_stays_apart_though_its_server_goes_again_as_it_comes_back", a_session_stays_apart_though_its_server_goes_again_as_it_comes_back),
    ("a_chat_goes_on_when_its_server_ends_though_the_app_it_opened_stays", a_chat_goes_on_when_its_server_ends_though_the_app_it_opened_stays),
    ("a_server_slow_to_say_who_it_is_is_used_all_the_same", a_server_slow_to_say_who_it_is_is_used_all_the_same),
    ("a_server_slow_to_say_who_it_is_is_stopped_all_the_same", a_server_slow_to_say_who_it_is_is_stopped_all_the_same),
    ("what_may_be_a_server_that_says_nothing_is_not_said_to_be_stopped", what_may_be_a_server_that_says_nothing_is_not_said_to_be_stopped),
];

fn call(id: &str, tool: &str, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": { "text": text } } })
}

fn error_of(answer: &Value) -> &str {
    answer["error"]["message"].as_str().unwrap_or_default()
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
    // The bridge has no server now: it starts one only after 2 seconds. (If this computer takes
    // longer to send them, there is one to answer them.)
    a.send(&json!([call("early-1", "echo", "x"), call("early-2", "echo", "y")]));
    for id in ["early-1", "early-2"] {
        let answer = a.answer(&json!(id));
        assert!(error_of(&answer).contains("try again") || answer["result"].is_object(), "{answer}");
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
        assert!(began.elapsed() < Duration::from_secs(20), "{id} waited {:?}, as for a server that may still come", began.elapsed());
    }
}

/// `crafthub restart all` after an update, with chats open: an app that takes longer to start than
/// a server lets a request wait used to be lost to all of them, as each bridge gave up.
fn an_engine_slow_to_start_ends_no_open_session() {
    let hub = TestHub::new("an_engine_slow_to_start_ends_no_open_session");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let before = hub.status(port).expect("the server answers");

    hub.engines_take_to_start(Duration::from_secs(28));
    kill_hard(before["pid"].as_u64().unwrap());
    // Another chat starts the server: the first one's bridge finds it there, with its engine starting.
    let _b = hub.connect("fake");
    let began = Instant::now();
    hub.wait_for_server(port, "the new server", |_| server_starts(&hub, "fake") == 2);
    // As long as the test may wait, twice: longer than the engine takes.
    wait_for("the engine to take longer than the bridge used to wait", || (began.elapsed() > Duration::from_secs(24)).then_some(()));
    let after = hub.wait_for_server(port, "the session to be back", |status| status["sessionNames"] == json!(["client-a 1.0"]));
    assert_eq!(after["engine"]["state"], "ready", "{after}");
    echo_once_back(&mut a);
}

/// A server of the test's own in place of the app's. It does `before` each time it is asked who it
/// is, and a call of `crash` ends the connection on its side; then it does `ended`, once the
/// bridge has ended it on its own.
fn server_on(hub: &TestHub, port: u16, before: impl Fn() + Send + Sync + 'static, ended: impl Fn() + Send + Sync + 'static) -> Program {
    let home = hub.home.clone();
    Program::on(port, move |connection| {
        let Some(asked) = let_in(&home, &connection) else { return };
        for line in asked.lines().map_while(Result::ok) {
            let asked: Value = serde_json::from_str(&line).expect("the hub speaks JSON");
            let result = match asked["method"].as_str().unwrap_or_default() {
                "hub/status" => {
                    before();
                    json!({ "app": "fake", "engine": { "state": "ready" } })
                }
                "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "a-server", "version": "1.0" } }),
                "hub/workspace" => json!({ "workspace": "shared" }),
                "tools/call" if asked["params"]["name"] == "crash" => {
                    let _ = connection.shutdown(Shutdown::Write);
                    let _ = std::io::copy(&mut &connection, &mut std::io::sink());
                    return ended();
                }
                "tools/call" => json!({ "content": [] }),
                _ => continue,
            };
            let _ = writeln!(&connection, "{}", json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }));
        }
    })
}

/// `crafthub restart all` starts every engine at once: on a busy computer a server takes seconds to
/// say even who it is, and its sessions must not give up on it as if it were gone.
fn a_server_too_busy_to_say_who_it_is_gets_its_sessions_back() {
    let hub = TestHub::new("a_server_too_busy_to_say_who_it_is_gets_its_sessions_back");
    let busy = Arc::new(AtomicBool::new(false));
    let now = busy.clone();
    let before = move || {
        if now.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(4500));
        }
    };
    let _server = server_on(&hub, hub.add_app("fake"), before, || {});
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    busy.store(true, Ordering::SeqCst);
    let lost = a.call("tools/call", json!({ "name": "crash" }));
    assert!(error_of(&lost).contains("lost during"), "{lost}");
    echo_once_back(&mut a);
}

/// A server that is stopping waits for its sessions to have read all it sent them, which it knows
/// by their ending the connection too. This one says who it is only then.
fn a_session_ends_a_connection_that_its_server_has_ended() {
    let hub = TestHub::new("a_session_ends_a_connection_that_its_server_has_ended");
    let waits = Arc::new(AtomicBool::new(false));
    let (asked, ended) = (waits.clone(), waits.clone());
    let before = move || {
        while asked.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(20));
        }
    };
    let _server = server_on(&hub, hub.add_app("fake"), before, move || ended.store(false, Ordering::SeqCst));
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    waits.store(true, Ordering::SeqCst);
    a.call("tools/call", json!({ "name": "crash" }));
    echo_once_back(&mut a);
}

/// A client the hub can't edit is given the app from `crafthub snippet`: no settings file the hub
/// knows says that the app is on, and that doesn't mean that it was turned off. When it is, that holds
/// for that client's chats too: they used to start its server again two seconds later.
fn a_server_that_dies_is_started_again_for_a_client_set_up_by_hand() {
    let hub = TestHub::new("a_server_that_dies_is_started_again_for_a_client_set_up_by_hand");
    let ports = ["fake", "other"].map(|id| hub.add_app(id));
    let mut chats = ["fake", "other"].map(|id| hub.connect(id));
    let started_again = |port: u16, chat: &mut Session| {
        let before = hub.status(port).expect("the server answers");
        let starts = || server_starts(&hub, before["app"].as_str().unwrap());
        let started = starts();
        kill_hard(before["pid"].as_u64().unwrap());
        hub.wait_for_server(port, "the bridge to start the server again", |status| status["sessions"] == 1 && starts() > started);
        echo_once_back(chat);
    };
    for (port, chat) in ports.into_iter().zip(&mut chats) {
        chat.initialize("client-a");
        started_again(port, chat);
    }
    // Turned off and started again, it is on for a chat of before too.
    hub.run(&["off", "other"]);
    hub.run(&["restart", "other"]);
    echo_once_back(&mut chats[1]);
    started_again(ports[1], &mut chats[1]);
    let starts = hub.engine_starts().len();

    hub.run(&["off", "other"]);
    // One that has been taken out of the hub meanwhile has nothing to be started from.
    hub.run(&["remove", "fake"]);
    for app in ["fake", "other"] {
        wait_for("the bridge to give up", || log(&hub, &format!("{app}-client")).contains("The server is gone: closing").then_some(()));
    }
    assert_eq!((hub.engine_starts().len(), ports.map(|port| hub.status(port))), (starts, [None, None]));
}

/// After an update and `crafthub restart all`, an open chat went on with the tools of before.
fn a_chat_hears_that_its_tools_may_have_changed_with_a_new_server() {
    let hub = TestHub::new("a_chat_hears_that_its_tools_may_have_changed_with_a_new_server");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    let init = a.initialize("client-a");
    // The stand-in has tools and nothing else that is listed.
    assert_eq!(init["capabilities"]["tools"]["listChanged"], true, "{init}");
    assert!(a.notifications("notifications/tools/list_changed").is_empty());
    hub.run(&["restart", "fake"]);
    a.expect("the word that the tools may have changed", |message| message["method"] == "notifications/tools/list_changed");
    echo_once_back(&mut a);
    let others = a.unclaimed().into_iter().filter(|message| message["method"].as_str().is_some_and(|method| method.ends_with("/list_changed"))).count();
    assert_eq!(others, 0, "it was told once, and of nothing else");
}

/// What stands between an app's bridges and its server, and can cut their connections: they are
/// lost, and the server goes on.
struct Between {
    program: Program,
    ends: Arc<Mutex<Vec<TcpStream>>>,
}

impl Between {
    /// Before the app `fake`, whose server runs on this port: from now on the app's leads to it
    /// through this, and what the server says is held for a `pause`.
    fn before(hub: &TestHub, server: u16, pause: Duration) -> Between {
        let between = Between::to(hub, server, pause);
        let settings = hub.home.join("config.toml");
        let text = fs::read_to_string(&settings).unwrap();
        fs::write(&settings, text.replace(&format!("port = {server}"), &format!("port = {}", between.program.port))).unwrap();
        between
    }

    /// It has the hub's token: it is a server to the bridges, and a bridge to the server.
    fn to(hub: &TestHub, server: u16, pause: Duration) -> Between {
        let home = hub.home.clone();
        let ends = Arc::new(Mutex::new(Vec::new()));
        let kept = ends.clone();
        let program = Program::anywhere(move |bridge| {
            // (None once it has stopped.)
            let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, server)) else { return };
            let copy = |stream: &TcpStream| stream.try_clone().expect("a copy of the connection");
            let Some(mut from_bridge) = let_in(&home, &bridge) else { return };
            let token = fs::read_to_string(home.join("access-token")).expect("the hub has a token");
            if !greet(&token, &mut BufReader::new(&server), &server) {
                return;
            }
            kept.lock().unwrap().extend([copy(&bridge), copy(&server)]);
            let mut to_server = copy(&server);
            let up = thread::spawn(move || {
                let _ = std::io::copy(&mut from_bridge, &mut to_server);
                let _ = to_server.shutdown(Shutdown::Both);
            });
            let mut said = vec![0; 1 << 16];
            while let Some(some) = (&server).read(&mut said).ok().filter(|some| *some > 0) {
                thread::sleep(pause);
                if (&bridge).write_all(&said[..some]).is_err() {
                    break;
                }
            }
            let _ = bridge.shutdown(Shutdown::Both);
            let _ = up.join();
        });
        Between { program, ends }
    }

    fn cut(&self) {
        for end in self.ends.lock().unwrap().drain(..) {
            let _ = end.shutdown(Shutdown::Both);
        }
    }
}

/// Turned off while the chat was finding its server, the app was off for that chat from the start: it
/// took the server's end for a crash, and started it again.
fn an_app_turned_off_as_a_chat_opens_stays_off() {
    let hub = TestHub::new("an_app_turned_off_as_a_chat_opens_stays_off");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    // The chat hears who is on the port only once the app is out of the client, the server ends later still.
    let between = Between::before(&hub, port, Duration::from_millis(4500));
    let _chat = hub.connect("fake");
    wait_for("the chat to look for its server", || (!between.ends.lock().unwrap().is_empty()).then_some(()));
    hub.run(&["off", "fake"]);
    drop(between);
    let said = || Some(log(&hub, "fake-client")).filter(|said| said.contains("starting it") || said.contains("The server is gone: closing"));
    let said = wait_for("the bridge to give up", said);
    // One that was started all the same doesn't stay behind.
    hub.run(&["off", "fake"]);
    assert!(!said.contains("starting it"), "{said}");
}

/// A server that disconnects a session which has stopped reading, say: its documents are all there.
fn a_connection_lost_to_a_server_that_goes_on_costs_a_session_nothing() {
    let hub = TestHub::new("a_connection_lost_to_a_server_that_goes_on_costs_a_session_nothing");
    let port = hub.add_app("fake");
    let mut other = hub.connect("fake");
    other.initialize("client-b");
    let between = Between::before(&hub, port, Duration::ZERO);

    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let pid = |result: &Value| result["structuredContent"]["pid"].clone();
    let shared = pid(&a.tool("echo", json!({ "text": "shared" })));
    between.cut();
    // It still counts as using the engine, though it asks nothing: another can't have that stopped.
    wait_for("the bridge to be back", || log(&hub, "fake-client").contains("Reconnected to the server").then_some(()));
    let released = other.tool("app_release", json!({}));
    assert!(text(&released).contains("client-a also used fake recently"), "{released}");
    let back = echo_once_back(&mut a);
    assert_eq!((back["isError"] == true, pid(&back)), (false, shared.clone()), "{back}");

    a.tool("workspace_open", json!({}));
    let apart = pid(&a.tool("echo", json!({ "text": "apart" })));
    assert_ne!(apart, shared);
    between.cut();
    let back = echo_once_back(&mut a);
    assert_eq!((back["isError"] == true, pid(&back)), (false, apart), "{back}");
    a.tool("workspace_leave", json!({}));
    let back = a.tool("echo", json!({ "text": "shared" }));
    assert_eq!((back["isError"] == true, pid(&back)), (false, shared), "{back}");
    assert_eq!(a.notifications("notifications/tools/list_changed"), Vec::<Value>::new());
}

/// As it is of a private workspace: the documents were in the engine that went with the server.
fn what_was_open_on_the_shared_engine_is_said_to_be_gone_after_a_restart_too() {
    let hub = TestHub::new("what_was_open_on_the_shared_engine_is_said_to_be_gone_after_a_restart_too");
    hub.add_app("fake");
    let (mut a, mut b) = (hub.connect("fake"), hub.connect("fake"));
    a.initialize("client-a");
    b.initialize("client-b");
    a.tool("echo", json!({ "text": "work" }));
    hub.run(&["restart", "fake"]);
    let told = echo_once_back(&mut a);
    assert_eq!(told["isError"], true, "{told}");
    assert!(told["content"][0]["text"].as_str().is_some_and(|text| text.contains("Send the call again")), "{told}");
    let again = a.tool("echo", json!({ "text": "again" }));
    assert_eq!(again["structuredContent"]["text"], "again", "it is told once");
    // The other one had only connected: it hears of the one at work, and of nothing lost.
    let other = echo_once_back(&mut b);
    assert!(other["content"][0]["text"].as_str().is_some_and(|text| text.starts_with("Another AI session (client-a) is working")), "{other}");
}

/// Restarted twice, or gone while it puts the session back in its workspace, which takes as long as an
/// engine takes to start: the session went on in the engine the others share, and nobody was told.
fn a_session_stays_apart_though_its_server_goes_again_as_it_comes_back() {
    let hub = TestHub::new("a_session_stays_apart_though_its_server_goes_again_as_it_comes_back");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("workspace_open", json!({}));
    a.tool("echo", json!({ "text": "apart" }));
    // Long enough to be seen at it on a busy computer.
    hub.engines_take_to_start(Duration::from_secs(8));
    let its_engine_starts = |status: &Value| status["workspaces"][0]["state"] == "starting" && status["workspaces"][0]["pid"] != 0;

    let restart: &dyn Fn(&Value) = &|_| drop(hub.run(&["restart", "fake"]));
    let crash: &dyn Fn(&Value) = &|status| kill_hard(status["pid"].as_u64().unwrap());
    for goes_again in [restart, crash] {
        hub.run(&["restart", "fake"]);
        goes_again(&hub.wait_for_server(port, "the private engine to be starting", its_engine_starts));
        let told = echo_once_back(&mut a);
        assert!(told["content"][0]["text"].as_str().is_some_and(|text| text.contains("workspace `w1` came back empty")), "{told}");
        let back = a.tool("echo", json!({ "text": "again" }));
        let status = hub.status(port).expect("the server answers");
        assert_eq!((&back["structuredContent"]["pid"], &status["workspaces"][0]["name"]), (&status["workspaces"][0]["pid"], &json!("w1")), "{status}");
    }
}

/// A new chat went without the app when its server, there already, was slow to say so.
fn a_server_slow_to_say_who_it_is_is_used_all_the_same() {
    let hub = TestHub::new("a_server_slow_to_say_who_it_is_is_used_all_the_same");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let pid = |hub: &TestHub| hub.status(port).expect("the server answers")["pid"].clone();
    let before = pid(&hub);
    let _between = Between::before(&hub, port, Duration::from_millis(4500));
    hub.run(&["on", "fake"]);
    hub.connect("fake").initialize("client-a");
    assert_eq!(pid(&hub), before);
}

/// On a busy computer a server may take seconds to say even who it is. It was taken for another
/// program then, and went on with the app said to be off.
fn a_server_slow_to_say_who_it_is_is_stopped_all_the_same() {
    let hub = TestHub::new("a_server_slow_to_say_who_it_is_is_stopped_all_the_same");
    use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let _between = Between::before(&hub, port, Duration::from_millis(4500));
    hub.run(&["off", "fake"]);
    assert_eq!(hub.status(port), None, "it has stopped");
}

/// What has the app's port may be its server, too busy to say so, or another program: the hub can't
/// tell, and says that. The app can be taken out all the same, and moved away from there.
fn what_may_be_a_server_that_says_nothing_is_not_said_to_be_stopped() {
    let hub = TestHub::new("what_may_be_a_server_that_says_nothing_is_not_said_to_be_stopped");
    let client = use_test_client(&hub);
    let port = hub.add_app("fake");
    fs::write(&client, hub.run(&["snippet", "fake"])).unwrap();
    let docs = hub.user.join("Docs");
    fs::create_dir(&docs).unwrap();
    // It lets go of each connection at once: one that keeps it is waited for half a minute.
    let _silent = Program::on(port, drop);
    let may_run = format!("The fake server may still run as it was: the program on port {port} does not answer.");

    let said = hub.run_failing(&["root", "fake", arg(&docs)]);
    assert!(said.contains(&may_run), "it may go on with the folders of before: {said}");
    assert_eq!(hub.run(&["root", "fake"]).trim(), format!("fake: only {}.", docs.display()));
    let said = hub.run_failing(&["restart", "all"]);
    assert!(said.contains(&may_run), "after an update it may still be the previous version: {said}");
    let said = hub.run_failing(&["off", "fake"]);
    assert!(said.contains(&may_run), "{said}");
    assert_eq!(servers_in(&client), json!({}));
    let moved = hub.move_app("fake");
    assert_eq!(listed(&hub, "fake")["port"], moved);

    let _silent = Program::on(moved, drop);
    let said = hub.run_failing(&["remove", "fake"]);
    assert!(said.contains("fake is removed from the hub, but") && said.contains("may still run as it was"), "{said}");
    assert!(hub.run_failing(&["port", "fake", "7900"]).contains("`fake` is not"), "it is out of the hub");
}

/// On Windows the app a live server opens could be given the server's connections, which then went on
/// for as long as its window was open: each open chat waited for a server that was no more.
fn a_chat_goes_on_when_its_server_ends_though_the_app_it_opened_stays() {
    let hub = TestHub::new("a_chat_goes_on_when_its_server_ends_though_the_app_it_opened_stays");
    let (_, live_port, control) = hub.add_live_app("fake");
    let mut a = hub.connect("fake-live");
    a.initialize("client-a");
    a.tool("app_open", json!({}));
    let status = hub.wait_for_server(live_port, "the engine", |status| status["engine"]["state"] == "ready");
    kill_hard(status["pid"].as_u64().unwrap());
    let back = echo_once_back(&mut a);
    assert_eq!(back["isError"], false, "{back}");
    assert_eq!(hub.app_starts().len(), 1, "in the window that was open");
    hub.close_app(control);
}
