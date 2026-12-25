//! Just after an update: the servers and the chats' bridges of a version up to 1.3.0 that still
//! run, which begin a connection in their own way (see the library's `earlier`).

use crate::common::isolate;
use crate::scenarios::Test;
use crate::support::{content, initialize_request, listed, log, place_engine, wait_for, wait_gone, Process, Program, Raw, TestHub};
use crafthub::logger::Logger;
use crafthub::sync::lock;
use crafthub::{paths, protocol, timefmt};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

pub const ALL: &[Test] = &[
    ("a_server_from_before_an_update_works_until_it_is_restarted", a_server_from_before_an_update_works_until_it_is_restarted),
    ("a_server_from_before_an_update_that_left_no_word_is_left_alone", a_server_from_before_an_update_that_left_no_word_is_left_alone),
    ("a_program_on_an_apps_port_is_never_told_the_tokens", a_program_on_an_apps_port_is_never_told_the_tokens),
    ("a_chat_from_before_an_update_is_let_in_for_two_weeks", a_chat_from_before_an_update_is_let_in_for_two_weeks),
];

/// The token the programs of an earlier version made.
const EARLIER: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// The first argument with which this test program is a server of version 1.3.0.
const SERVE: &str = "serve-as-earlier";

/// The port to serve on, when this program was started for that.
pub fn asked_to_serve() -> Option<u16> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [role, port] = args.as_slice() else { return None };
    (role == SERVE).then(|| port.parse().ok())?
}

/// Serves the app `fake` as version 1.3.0 does, as far as these tests ask.
pub fn serve(port: u16) -> ExitCode {
    let token = fs::read_to_string(paths::earlier_token_file()).expect("the token of its version");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).expect("the app's port");
    Logger::new("fake").write(&format!("Server 1.3.0 started on 127.0.0.1:{port} (pid {})", std::process::id()));
    for connection in listener.incoming().flatten() {
        let token = token.clone();
        thread::spawn(move || talk(&connection, port, &token));
    }
    ExitCode::SUCCESS
}

fn talk(connection: &TcpStream, port: u16, token: &str) {
    let say = |mut to: &TcpStream, line: &str| to.write_all(format!("{line}\n").as_bytes());
    let mut lines = BufReader::new(connection).lines().map_while(Result::ok).map(|line| serde_json::from_str::<Value>(&line).unwrap_or_default());
    if lines.next().is_none_or(|hello| hello["hub"] != "hello" || hello["token"] != token) {
        let _ = say(connection, protocol::DENIED);
        let _ = connection.shutdown(Shutdown::Write);
        lines.for_each(drop);
        return;
    }
    for asked in lines {
        let method = asked["method"].as_str().unwrap_or_default();
        let result = match method {
            "hub/status" => json!({ "app": "fake", "port": port, "pid": std::process::id(), "version": "1.3.0", "engine": { "state": "ready" } }),
            "hub/shutdown" => json!({ "ok": true }),
            "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "earlier-engine", "version": "1.0" } }),
            "tools/list" => json!({ "tools": [{ "name": "echo" }] }),
            _ => continue,
        };
        let _ = say(connection, &json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }).to_string());
        if method == "hub/shutdown" {
            std::process::exit(0);
        }
    }
}

/// That server, ended with the test if it still runs.
struct Server(Child);

impl Server {
    /// For the app `fake` of this hub, which has this port.
    fn start(hub: &TestHub, port: u16) -> Server {
        // Named as the hub's program is, or as an update leaves it there while it runs.
        let program = hub.user.join(if cfg!(windows) { "crafthub.exe.old" } else { "crafthub" });
        place_engine(hub, &program);
        let mut command = Command::new(&program);
        isolate(&mut command, &hub.home, &hub.user).args([SERVE, &port.to_string()]);
        let server = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("the server starts");
        let server = Server(server);
        wait_for("the server", || log(hub, "fake").contains("Server 1.3.0 started").then_some(()));
        server
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The hub is of a version up to 1.3.0, as far as its token goes.
fn updated_from_earlier(hub: &TestHub) {
    fs::write(hub.home.join("token"), EARLIER).unwrap();
}

/// It goes on serving its chats and new ones, shows up as running, and ends when it is asked to.
fn a_server_from_before_an_update_works_until_it_is_restarted() {
    let hub = TestHub::new("a_server_from_before_an_update_works_until_it_is_restarted");
    let port = hub.add_app("fake");
    updated_from_earlier(&hub);
    let server = Server::start(&hub, port);
    let running = Process::seen(server.0.id().into());

    let said = hub.run(&["check", "fake"]);
    assert!(said.contains("earlier-engine 1.0"), "{said}");
    let shown = listed(&hub, "fake");
    assert_eq!(shown["detail"], "server still running", "the app isn't on, and its server is there: {shown}");
    let mut a = hub.connect("fake");
    assert_eq!(a.initialize("client-a")["serverInfo"]["name"], "earlier-engine");
    assert!(running.runs());

    hub.run(&["restart", "fake"]);
    wait_gone("the server from before the update", &[running]);
    // The new one takes the new greeting, which this is, and the chat goes on there.
    let status = hub.wait_for_server(port, "the new server", |status| status["sessions"] == 1);
    assert_eq!(status["version"], crafthub::VERSION, "{status}");
    assert_eq!(content(&a.tool("echo", json!({ "text": "still here" })))["text"], "still here");
}

/// What the hub says of what answers as those servers do, and isn't known for one of its own.
const UNKNOWN: &str = "what looks like a hub server from before an update (close it, or restart the computer)";

/// Its log was deleted, say, so nothing tells that it is the hub's: the person is told what to do.
fn a_server_from_before_an_update_that_left_no_word_is_left_alone() {
    let hub = TestHub::new("a_server_from_before_an_update_that_left_no_word_is_left_alone");
    let port = hub.add_app("fake");
    updated_from_earlier(&hub);
    let server = Server::start(&hub, port);
    let running = Process::seen(server.0.id().into());
    fs::remove_file(hub.home.join("logs").join("fake.log")).unwrap();
    for command in ["restart", "off"] {
        let said = hub.run_failing(&[command, "fake"]);
        assert!(said.contains(&format!("The fake server may still run as it was: port {port} is used by {UNKNOWN}.")), "`crafthub {command} fake`: {said}");
    }
    assert!(running.runs());
}

/// Whatever it says, also what a server of an earlier version would, and though the log names a
/// server that had this port.
fn a_program_on_an_apps_port_is_never_told_the_tokens() {
    let hub = TestHub::new("a_program_on_an_apps_port_is_never_told_the_tokens");
    let port = hub.add_app("fake");
    updated_from_earlier(&hub);
    // One that has ended, and one whose process id is another program's now: this one's. The first
    // began a minute ago: Windows may give its id to another of the hub's programs at any moment, and
    // one that began since is told from it by the time.
    let ended = {
        let mut ended = Command::new(hub.program()).arg("--version").stdout(Stdio::null()).spawn().expect("crafthub runs");
        let _ = ended.wait();
        ended.id()
    };
    let started = |at: &str, pid: u32| format!("{at}  Server 1.3.0 started on 127.0.0.1:{port} (pid {pid})\n");
    let before = format!("{}.000Z", timefmt::utc(timefmt::now_secs() - 60));
    fs::create_dir_all(hub.home.join("logs")).unwrap();
    fs::write(hub.home.join("logs").join("fake.log"), started(&before, ended) + &started(&timefmt::stamp(), std::process::id())).unwrap();

    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = heard.clone();
    let _program = Program::on(port, move |connection| {
        for line in BufReader::new(&connection).lines().map_while(Result::ok) {
            lock(&hears).push(line);
            let _ = writeln!(&connection, "{}", protocol::DENIED);
        }
    });
    let shown = listed(&hub, "fake");
    assert_eq!(shown["detail"], "", "no server of its own is there: {shown}");
    for command in ["check", "close-library", "connect", "restart"] {
        let said = hub.run_failing(&[command, "fake"]);
        assert!(said.contains(UNKNOWN), "`crafthub {command} fake`: {said}");
    }
    let heard = lock(&heard);
    let token = hub.token().expect("the hub has a token");
    assert!(heard.len() >= 5, "it was asked each time who it is: {heard:?}");
    assert!(!heard.iter().any(|line| line.contains(&token) || line.contains(EARLIER)), "{heard:?}");
}

/// A bridge that began before the update presents the token it knows.
fn a_chat_from_before_an_update_is_let_in_for_two_weeks() {
    let hub = TestHub::new("a_chat_from_before_an_update_is_let_in_for_two_weeks");
    let port = hub.add_app("fake");
    updated_from_earlier(&hub);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let begins = |token: &str| {
        let mut raw = Raw::open(port).expect("the server takes connections");
        raw.send(&protocol::earlier_hello(token));
        raw.send(&initialize_request(json!(1), "client-b"));
        raw.answer(&json!(1)).expect("an answer")
    };
    let denied = json!({ "hub": "denied" });
    assert_eq!(begins(EARLIER)["result"]["serverInfo"]["name"], "fake-engine");
    assert_eq!(begins(&"0".repeat(64)), denied);
    assert_eq!(begins(&hub.token().expect("the hub has a token")), denied, "the hub's token is never sent, so never taken");

    let made = |days: u32| {
        let at = SystemTime::now() - days * Duration::from_secs(24 * 60 * 60);
        File::options().write(true).open(hub.home.join("access-token")).and_then(|file| file.set_modified(at)).expect("the token's time can be set");
    };
    made(13);
    assert_eq!(begins(EARLIER)["result"]["serverInfo"]["name"], "fake-engine");
    made(15);
    assert_eq!(begins(EARLIER), denied);
    // The others go on.
    assert_eq!(content(&a.tool("echo", json!({ "text": "still here" })))["text"], "still here");
}
