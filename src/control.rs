//! Talking to a hub server from outside: is it up, what is it doing, start it, stop it.

use crate::connection::Connection;
use crate::greeting::Greeting;
use crate::protocol::{self, HubMethod, MCP_VERSION, ONCE};
pub use crate::status::{ChatStatus, EngineState, EngineStatus, LiveStatus, ProgramStatus, Status, WorkspaceStatus};
use crate::{earlier, logger, paths, proc, rpc, token, VERSION};
use serde_json::{json, Map, Value};
use std::fmt;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How long a server has to say who it is, when that is all it is asked: whoever shows it goes on
/// to the next app.
const GLANCE: Duration = Duration::from_secs(3);

/// How long an app's server has to answer one of the hub's own checks. On a busy computer it may
/// take seconds to say even who it is.
const ANSWER: Duration = Duration::from_secs(30);

/// How long a server that is stopping may keep its port, saying nothing to whoever connects: it ends
/// its engines first, and lets its sessions take what they were sent (see the server's `LAST_WORDS`).
pub const STOPS_WITHIN: Duration = Duration::from_secs(10);

/// Who has an app's port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Occupant {
    /// Nobody: the app's server isn't running.
    Free,
    /// The app's own server.
    Ours(Box<Status>),
    /// Something else, as far as it says, so the app's server can't run there.
    Other(Stranger),
}

/// What has a port that isn't its app's server; its text goes in the middle of a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stranger {
    /// The hub server of this other app.
    App(String),
    /// Something that says nothing: another program, or the app's own server, stopping or too
    /// busy to answer.
    Silent,
    /// The system, which lets no program use it.
    System,
    /// A hub server started from another hub folder, which doesn't take this one's token.
    OtherHub,
    /// It answers as the servers up to version 1.3.0 do, and can't be told to be one of this hub's
    /// (see [`earlier`]).
    Earlier,
    /// Something that isn't a hub server.
    Program,
}

impl fmt::Display for Stranger {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Stranger::App(app) => write!(f, "the hub server of {app}"),
            Stranger::Silent => f.write_str("a program that does not answer"),
            Stranger::System => f.write_str("the system, which keeps it for itself"),
            Stranger::OtherHub => f.write_str("a hub server started from another hub folder (its token differs)"),
            Stranger::Earlier => f.write_str("what looks like a hub server from before an update (close it, or restart the computer)"),
            Stranger::Program => f.write_str("another program"),
        }
    }
}

/// Whether the port can't be taken: something has it, or the system keeps it for itself. Asked by
/// trying to take it ourselves, which answers at once: connecting to a closed local port takes
/// Windows about two seconds to give up on. To wait for a program that is about to take the port,
/// see [`listens`].
pub fn port_in_use(port: u16) -> bool {
    take(port).is_err()
}

fn take(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
}

/// Whether a program takes connections on the port. Asked by connecting, which never has the port
/// ourselves in the instant a program that is starting tries to take it.
pub fn listens(port: u16) -> bool {
    // The system itself takes a connection on this computer, however busy the program is.
    TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_millis(300)).is_ok()
}

/// The longest line taken for an answer. A hub server's are far shorter, and what comes from
/// another program on the port must end somewhere.
const LONGEST_ANSWER: usize = 32 << 20;

/// Why a request got no answer.
enum Unanswered {
    /// It didn't come in time.
    Silence,
    /// The connection closed, or there was none.
    Closed,
    /// What came isn't what a hub server says.
    Gibberish,
    /// It hasn't shown that it has this hub's token.
    NotOurs,
    /// Nor that it is a server of this hub's from before an update, which is what it answers as.
    Earlier,
}

pub struct Conn {
    reader: BufReader<Connection>,
    stream: Connection,
}

impl Conn {
    /// Connects to the server on the port, which has `within` to take the connection. `None` when it
    /// doesn't, or when it isn't a server of this hub.
    pub fn open(port: u16, within: Duration) -> Option<Conn> {
        Conn::greeted(port, within, Instant::now() + ANSWER).ok()
    }

    /// As [`Conn::open`], telling why there is none. It has until `deadline` to say who it is.
    fn greeted(port: u16, within: Duration, deadline: Instant) -> Result<Conn, Unanswered> {
        // (Whoever is to say why there is no token has done so.)
        let (Ok(token), Some(greeting)) = (token::load(), Greeting::to(port)) else { return Err(Unanswered::Silence) };
        let mut conn = Conn::to(port, within)?;
        if !conn.send_line(&greeting.hello().to_string()) {
            return Err(Unanswered::Closed);
        }
        let said = conn.read_line_by(deadline)?;
        let said: Value = serde_json::from_str(&said).map_err(|_| Unanswered::Gibberish)?;
        if protocol::is_denied(&said) {
            return Conn::to_earlier(port, within);
        }
        let server = protocol::challenge_of(&said).ok_or(Unanswered::Gibberish)?;
        let answer = greeting.answer(token, &server).ok_or(Unanswered::NotOurs)?;
        let _ = conn.reader.get_ref().set_read_timeout(None);
        conn.send_line(&answer.to_string()).then_some(conn).ok_or(Unanswered::Closed)
    }

    /// Connects to a server of version 1.3.0 or earlier, if it is one that has the port.
    fn to_earlier(port: u16, within: Duration) -> Result<Conn, Unanswered> {
        let mut conn = Conn::to(port, within)?;
        let token = earlier::token().ok_or(Unanswered::NotOurs)?;
        if !earlier::server_has(port) {
            return Err(Unanswered::Earlier);
        }
        conn.send_line(&protocol::earlier_hello(&token).to_string()).then_some(conn).ok_or(Unanswered::Closed)
    }

    fn to(port: u16, within: Duration) -> Result<Conn, Unanswered> {
        let stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), within);
        stream.map(Conn::over).map_err(|_| Unanswered::Closed)
    }

    fn over(stream: TcpStream) -> Conn {
        let _ = stream.set_nodelay(true);
        let stream = Connection::from(stream);
        Conn { reader: BufReader::new(stream.clone()), stream }
    }

    pub fn send_line(&mut self, line: &str) -> bool {
        self.stream.write_all(&rpc::framed(line)).is_ok()
    }

    /// The next line, or `None` when the server closed the connection, be it in the middle of a line.
    pub fn read_line(&mut self) -> Option<String> {
        let mut line = Vec::new();
        self.reader.read_until(b'\n', &mut line).ok()?;
        line.ends_with(b"\n").then(|| rpc::line_text(line))
    }

    /// The connection, for writing while another thread reads.
    pub fn writer(&self) -> Connection {
        self.stream.clone()
    }

    /// Sends a request and returns its answer, skipping anything else that arrives meanwhile.
    /// `None` when no answer comes within `timeout`, which is for the whole of it. A server that
    /// doesn't let it in says [`protocol::DENIED`].
    pub fn call(&mut self, id: &str, method: &str, params: Option<Value>, timeout: Duration) -> Option<Value> {
        self.exchange(id, method, params, timeout).ok()
    }

    /// As [`Conn::call`], telling why there is no answer.
    fn exchange(&mut self, id: &str, method: &str, params: Option<Value>, timeout: Duration) -> Result<Value, Unanswered> {
        let mut request = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        if let Some(params) = params {
            request["params"] = params;
        }
        if !self.send_line(&request.to_string()) {
            return Err(Unanswered::Closed);
        }
        let deadline = Instant::now() + timeout;
        let answer = loop {
            let line = match self.read_line_by(deadline) {
                Ok(line) => line,
                Err(why) => break Err(why),
            };
            let Ok(value) = serde_json::from_str::<Value>(&line) else { break Err(Unanswered::Gibberish) };
            if value.get("id").and_then(Value::as_str) == Some(id) || value.get("hub").is_some() {
                break Ok(value);
            }
        };
        let _ = self.reader.get_ref().set_read_timeout(None);
        answer
    }

    /// The next line, all of it by `deadline`, however little of it comes at a time.
    fn read_line_by(&mut self, deadline: Instant) -> Result<String, Unanswered> {
        let mut line = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            // (None of zero can be set.)
            if left.is_zero() || self.reader.get_ref().set_read_timeout(Some(left)).is_err() {
                return Err(Unanswered::Silence);
            }
            let (used, whole) = match self.reader.fill_buf() {
                Ok([]) => return Err(Unanswered::Closed),
                Ok(come) => {
                    let end = come.iter().position(|byte| *byte == b'\n');
                    let used = end.map_or(come.len(), |at| at + 1);
                    line.extend_from_slice(&come[..used]);
                    (used, end.is_some())
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Err(Unanswered::Silence),
                Err(_) => return Err(Unanswered::Closed),
            };
            self.reader.consume(used);
            if whole {
                return Ok(rpc::line_text(line));
            }
            if line.len() > LONGEST_ANSWER {
                return Err(Unanswered::Gibberish);
            }
        }
    }

    /// As [`Conn::call`], for one of the hub's own checks: the answer's result, or why there is none.
    fn ask(&mut self, id: &str, method: &str, params: Value, timeout: Duration) -> Result<Map<String, Value>, CheckError> {
        let no_answer = || CheckError::NoAnswer { to: method.to_string() };
        let mut answer = self.call(id, method, Some(params), timeout).ok_or_else(no_answer)?;
        if protocol::is_denied(&answer) {
            return Err(CheckError::TokenRefused);
        }
        if let Some(error) = answer.get("error") {
            return Err(CheckError::Failed(error.get("message").and_then(Value::as_str).unwrap_or("error").to_string()));
        }
        match answer.get_mut("result").map(Value::take) {
            Some(Value::Object(result)) => Ok(result),
            _ => Err(no_answer()),
        }
    }

    /// Begins as a client session does: `initialize`, whose result it returns, then the word that
    /// it was heard.
    fn handshake(&mut self) -> Result<Map<String, Value>, CheckError> {
        let params = json!({ "protocolVersion": MCP_VERSION, "capabilities": {}, "clientInfo": { "name": "crafthub-check", "version": VERSION } });
        let init = self.ask("check-1", "initialize", params, ANSWER)?;
        self.send_line(&protocol::initialized().to_string());
        Ok(init)
    }

    /// Asks the server to close the library its engine has open, which starts the engine again.
    fn close_library(&mut self) -> Result<(), CloseError> {
        let answer = self.call("hub-close", HubMethod::CloseLibrary.as_str(), None, Duration::from_secs(100)).ok_or(CloseError::NoAnswer)?;
        let result = answer.get("result").ok_or(CloseError::Refused)?;
        if result.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(())
        } else {
            Err(CloseError::NotClosed(result.get("error").and_then(Value::as_str).map(str::to_string)))
        }
    }
}

impl Drop for Conn {
    /// Ends the connection itself, also for who has it to write to.
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Who has this app's port.
pub fn occupant(app: &str, port: u16) -> Occupant {
    occupant_within(app, port, GLANCE)
}

/// As [`occupant`], for whoever waits for the app's server anyway: one on a busy computer has the
/// time it may need to say who it is.
pub fn occupant_if_slow(app: &str, port: u16) -> Occupant {
    occupant_within(app, port, ANSWER)
}

fn occupant_within(app: &str, port: u16, wait: Duration) -> Occupant {
    match on_port(port, wait) {
        None => Occupant::Free,
        Some(Ok(status)) if status.app == app => Occupant::Ours(status),
        Some(Ok(status)) => Occupant::Other(Stranger::App(status.app)),
        Some(Err(stranger)) => Occupant::Other(stranger),
    }
}

/// What is on the port, if anything: a hub server's status, or what else it is, as far as it says
/// within `wait`.
fn on_port(port: u16, wait: Duration) -> Option<Result<Box<Status>, Stranger>> {
    // Another status check may have been holding the port for an instant, or a server may just be
    // stopping: look twice before deciding that something else owns it.
    for look in 0..2 {
        if look > 0 {
            thread::sleep(Duration::from_millis(150));
        }
        match take(port) {
            Ok(_) => return None,
            // What Windows says of a port it keeps for itself, and of one a program has asked to be
            // alone on. No program can take connections on the first.
            Err(e) if e.kind() == ErrorKind::PermissionDenied && !listens(port) => return Some(Err(Stranger::System)),
            Err(_) => {}
        }
        let deadline = Instant::now() + wait;
        let asked = Conn::greeted(port, Duration::from_millis(700), deadline)
            .and_then(|mut conn| conn.exchange("hub-status", HubMethod::Status.as_str(), None, deadline.saturating_duration_since(Instant::now())));
        let answer = match asked {
            Ok(answer) if protocol::is_denied(&answer) => return Some(Err(Stranger::OtherHub)),
            Ok(answer) => answer,
            Err(Unanswered::Closed) => continue,
            Err(Unanswered::Silence) => break,
            Err(Unanswered::Gibberish) => return Some(Err(Stranger::Program)),
            Err(Unanswered::NotOurs) => return Some(Err(Stranger::OtherHub)),
            Err(Unanswered::Earlier) => return Some(Err(Stranger::Earlier)),
        };
        return match answer.get("result").cloned().and_then(|result| serde_json::from_value::<Status>(result).ok()) {
            Some(status) if !status.app.is_empty() => Some(Ok(Box::new(status))),
            _ => Some(Err(Stranger::Program)),
        };
    }
    Some(Err(Stranger::Silent))
}

/// Who has this app's port, looking again while it says nothing for as long as a server may take to
/// stop: it keeps its port until then, and no longer answers.
fn settled_occupant(app: &str, port: u16, wait: Duration) -> Occupant {
    let deadline = Instant::now() + STOPS_WITHIN;
    loop {
        let found = occupant_within(app, port, wait);
        if !matches!(found, Occupant::Other(Stranger::Silent)) || Instant::now() >= deadline {
            return found;
        }
        thread::sleep(Duration::from_millis(150));
    }
}

/// Why an app's server isn't there after it was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    /// Something else has its port.
    PortUsed { port: u16, by: Stranger },
    /// The system didn't start the hub's program: why, in its words.
    NotStarted { program: PathBuf, why: String },
    /// It ended at once, for what it wrote last in its log, if anything.
    Ended { why: Option<String>, log: PathBuf },
    /// It runs, and didn't answer in this many seconds.
    TooSlow { port: u16, seconds: u64, log: PathBuf },
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            StartError::PortUsed { port, by } => write!(f, "port {port} is already used by {by}"),
            StartError::NotStarted { program, why } => write!(f, "could not start {}: {why}", program.display()),
            StartError::Ended { why: Some(why), log } => write!(f, "the server ended as it started: {why} (log: {})", log.display()),
            StartError::Ended { why: None, log } => write!(f, "the server ended as it started (log: {})", log.display()),
            StartError::TooSlow { port, seconds, log } => {
                write!(f, "the server did not start on port {port} within {seconds} s (log: {})", log.display())
            }
        }
    }
}

/// Starts the app's server unless it is already up, and waits until it answers.
pub fn ensure_server(app: &str, port: u16, wait: Duration) -> Result<Status, StartError> {
    match settled_occupant(app, port, ANSWER) {
        Occupant::Ours(status) => return Ok(*status),
        Occupant::Other(by) => return Err(StartError::PortUsed { port, by }),
        Occupant::Free => {}
    }
    let log = logger::server_log(app);
    let before = logger::length(&log);
    let exe = paths::hub_exe();
    let started =
        proc::spawn_detached(&exe, &["serve".to_string(), app.to_string()]).map_err(|e| StartError::NotStarted { program: exe.clone(), why: e.to_string() })?;
    wait_for_server(app, port, started, wait, &log, before)
}

/// Waits until the server that was `started` answers, or another of the app that was quicker to
/// take the port. When it has ended, what it has written in its log, which was `before` long, says why.
fn wait_for_server(app: &str, port: u16, mut started: proc::Detached, wait: Duration, log: &Path, before: u64) -> Result<Status, StartError> {
    let deadline = Instant::now() + wait;
    let mut taken = false;
    loop {
        thread::sleep(Duration::from_millis(150));
        // Asked before the port: one that ended as another has the port leaves that one there.
        let ended = started.ended();
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match occupant_within(app, port, left) {
            Occupant::Ours(status) => return Ok(*status),
            Occupant::Free if ended => {
                return Err(StartError::Ended { why: logger::last_line(log, before), log: log.to_path_buf() });
            }
            // A server that still can't answer, this one or the other: unless none ever does, and
            // it was another program that took the port.
            Occupant::Free => taken = false,
            // (Asked again: it had all this time to end in.)
            Occupant::Other(Stranger::Silent) => taken = started.ended(),
            Occupant::Other(by) => return Err(StartError::PortUsed { port, by }),
        }
    }
    if taken {
        return Err(StartError::PortUsed { port, by: Stranger::Silent });
    }
    Err(StartError::TooSlow { port, seconds: wait.as_secs(), log: log.to_path_buf() })
}

/// What has an app's port may be the app's server, or another program: it says nothing for as long
/// as the server may need to say who it is ([`Stranger::Silent`]), or can't be told ([`Stranger::Earlier`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoWord(pub Stranger);

/// Whether the app's server runs.
pub fn runs(app: &str, port: u16) -> Result<bool, NoWord> {
    match settled_occupant(app, port, ANSWER) {
        Occupant::Ours(_) => Ok(true),
        Occupant::Other(by @ (Stranger::Silent | Stranger::Earlier)) => Err(NoWord(by)),
        Occupant::Free | Occupant::Other(_) => Ok(false),
    }
}

/// Stops the app's server, if it is on the port.
pub fn shutdown(app: &str, port: u16) -> Result<(), NoWord> {
    let running = match settled_occupant(app, port, ANSWER) {
        Occupant::Ours(running) => running,
        Occupant::Other(by @ (Stranger::Silent | Stranger::Earlier)) => return Err(NoWord(by)),
        Occupant::Free | Occupant::Other(_) => return Ok(()),
    };
    // While it is there: its number may be another program's once it has ended.
    let server = proc::Seen::now(running.pid);
    if let Ok(mut conn) = Conn::greeted(port, Duration::from_millis(700), Instant::now() + Duration::from_secs(3)) {
        conn.call("hub-stop", HubMethod::Shutdown.as_str(), None, Duration::from_secs(3));
    }
    if freed(port, STOPS_WITHIN) {
        return Ok(());
    }
    if let Some(server) = server {
        server.end();
        // It may have its port for another moment.
        freed(port, Duration::from_secs(5));
    }
    Ok(())
}

/// Waits until nothing has the port, for as long as `wait`. Returns whether it is free.
fn freed(port: u16, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    while port_in_use(port) {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Makes sure that the app's own server is the one on its port, before it is asked for something.
/// What says nothing may be that server: it isn't called another program.
fn own_server(app: &str, port: u16) -> Result<(), CheckError> {
    match settled_occupant(app, port, ANSWER) {
        Occupant::Ours(_) => Ok(()),
        Occupant::Free => Err(CheckError::NotRunning { port }),
        Occupant::Other(Stranger::Silent) => Err(CheckError::Unreachable { port }),
        Occupant::Other(by) => Err(CheckError::PortUsed { port, by }),
    }
}

/// Why the library an app's engine has open wasn't closed. As text it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseError {
    /// It isn't the app's own server that is to be asked.
    Server(CheckError),
    /// The server takes no more connections.
    NoConnection,
    /// It was asked, and hasn't answered in the time it had.
    NoAnswer,
    /// It doesn't do this: it is of another version of the hub, or doesn't take its token.
    Refused,
    /// The engine didn't start again without the library: why, in the server's words, if it said so.
    NotClosed(Option<String>),
}

impl fmt::Display for CloseError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            CloseError::Server(why) => why.fmt(f),
            CloseError::NoConnection => f.write_str("the server does not answer"),
            CloseError::NoAnswer => f.write_str("no answer from the server"),
            CloseError::Refused => f.write_str("the server refused the request"),
            CloseError::NotClosed(why) => f.write_str(why.as_deref().unwrap_or("the library could not be closed")),
        }
    }
}

/// Closes the library the app's engine has open. Fine when no server is running.
pub fn close_library(app: &str, port: u16) -> Result<(), CloseError> {
    match own_server(app, port) {
        Ok(()) => {}
        Err(CheckError::NotRunning { .. }) => return Ok(()),
        Err(why) => return Err(CloseError::Server(why)),
    }
    Conn::open(port, Duration::from_secs(1)).ok_or(CloseError::NoConnection)?.close_library()
}

pub struct CheckOk {
    pub tools: usize,
    /// The tools' names.
    pub names: Vec<String>,
    pub millis: u128,
    pub server: String,
}

/// Why an app's server didn't pass a check of the hub's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    /// The app's server isn't running.
    NotRunning { port: u16 },
    /// Something else has the app's port.
    PortUsed { port: u16, by: Stranger },
    /// What has the port takes no connection, or says nothing on it.
    Unreachable { port: u16 },
    /// It hasn't answered this, in the time it had.
    NoAnswer { to: String },
    /// It doesn't take the hub's token.
    TokenRefused,
    /// What the server says went wrong, or the engine through it, in its own words.
    Failed(String),
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            CheckError::NotRunning { port } => write!(f, "no server is running on port {port}"),
            CheckError::PortUsed { port, by } => write!(f, "port {port} is used by {by}"),
            CheckError::Unreachable { port } => write!(f, "the program on port {port} does not answer"),
            CheckError::NoAnswer { to } => write!(f, "no answer to {to}"),
            CheckError::TokenRefused => f.write_str("the server refused the hub token"),
            CheckError::Failed(why) => f.write_str(why),
        }
    }
}

/// A full MCP round trip through the app's server, as a client session would do: initialize, then
/// list the tools.
pub fn check(app: &str, port: u16) -> Result<CheckOk, CheckError> {
    let started = Instant::now();
    let (mut conn, init) = checking(app, port)?;
    let tools = conn.ask("check-2", "tools/list", json!({}), ANSWER)?;
    let listed = tools.get("tools").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(CheckOk {
        tools: listed.len(),
        names: listed.iter().filter_map(|tool| tool.get("name").and_then(Value::as_str).map(String::from)).collect(),
        millis: started.elapsed().as_millis(),
        server: rpc::server_label(&init),
    })
}

/// One call of a tool that takes no arguments through the app's server, as a session would make
/// it: for a live server, one that reaches the open app. The tool's text, or why it failed.
pub fn call_tool(app: &str, port: u16, tool: &str) -> Result<String, CheckError> {
    let (mut conn, _) = checking(app, port)?;
    let mut call = |id: &str| -> Result<String, CheckError> {
        let asked = conn.ask(id, "tools/call", json!({ "name": tool, "arguments": {} }), Duration::from_secs(60));
        let result = asked.map_err(|why| match why {
            CheckError::NoAnswer { .. } => CheckError::NoAnswer { to: tool.to_string() },
            why => why,
        })?;
        let text: Vec<&str> =
            result.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|part| part.get("text").and_then(Value::as_str)).collect();
        let text = text.join(" ");
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(CheckError::Failed(text));
        }
        Ok(text)
    };
    match call("call-2") {
        // Another session is working: told once, and the check is no work of a person's.
        Err(CheckError::Failed(why)) if why.contains(ONCE) => call("call-3"),
        answered => answered,
    }
}

/// A connection to the app's server for one of the hub's own checks, once the server has answered
/// its `initialize`, with that answer.
fn checking(app: &str, port: u16) -> Result<(Conn, Map<String, Value>), CheckError> {
    own_server(app, port)?;
    let mut conn = Conn::open(port, Duration::from_secs(1)).ok_or(CheckError::Unreachable { port })?;
    let init = conn.handshake()?;
    Ok((conn, init))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::greeting;
    use crate::rpc::read_line;
    use crate::testing::{once_let_go_of, Folder};
    use std::sync::mpsc;

    /// A connection to a server that takes one line at a time and answers each with the next of
    /// `answers` (none: it says nothing), then closes. The lines it was sent come back.
    fn server(answers: &[Option<Value>]) -> (Conn, mpsc::Receiver<Value>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (sent, lines) = mpsc::channel();
        let answers = answers.to_vec();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            for answer in answers {
                let Some(line) = read_line(&mut reader) else { return };
                let _ = sent.send(serde_json::from_str(&line).unwrap());
                if let Some(answer) = answer {
                    (&stream).write_all(format!("{answer}\n").as_bytes()).unwrap();
                }
            }
        });
        (Conn::over(stream), lines)
    }

    #[test]
    fn a_check_of_the_hubs_own_begins_as_a_session_does() {
        let init = json!({ "protocolVersion": "2025-06-18", "serverInfo": { "name": "wordcraft", "version": "1.2" } });
        let (mut conn, lines) = server(&[Some(json!({ "jsonrpc": "2.0", "id": "check-1", "result": init })), None]);
        assert_eq!(conn.handshake().map(|init| rpc::server_label(&init)), Ok("wordcraft 1.2".to_string()));
        let asked = lines.recv().unwrap();
        assert_eq!((&asked["method"], &asked["params"]["protocolVersion"]), (&json!("initialize"), &json!("2025-06-18")));
        assert_eq!(asked["params"]["clientInfo"]["name"], "crafthub-check");
        assert_eq!(lines.recv().unwrap(), json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    }

    /// A server that is ended in the middle of a line: half a message is none.
    #[test]
    fn a_line_the_server_did_not_finish_is_not_read() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut conn = Conn::over(TcpStream::connect(listener.local_addr().unwrap()).unwrap());
        listener.accept().unwrap().0.write_all(b"{\"id\":1}\n{\"id\":2,\"resu").unwrap();
        assert_eq!((conn.read_line().as_deref(), conn.read_line()), (Some("{\"id\":1}"), None));
    }

    /// Whatever the check goes on to ask: calling a tool used to blame the tool.
    #[test]
    fn a_check_says_why_the_server_did_not_let_it_in() {
        let said = |answer: Option<Value>| server(&[answer]).0.handshake().unwrap_err().to_string();
        assert_eq!(said(Some(serde_json::from_str(protocol::DENIED).unwrap())), "the server refused the hub token");
        let failed = json!({ "jsonrpc": "2.0", "id": "check-1", "error": { "code": -32000, "message": "The engine exited (code 3)" } });
        assert_eq!(said(Some(failed)), "The engine exited (code 3)");
        assert_eq!(said(None), "no answer to initialize");
    }

    /// What the texts say is no business of who reads the error: an engine's own words are kept,
    /// whatever is in them.
    #[test]
    fn a_failed_check_says_what_happened() {
        let used = |by: Stranger| CheckError::PortUsed { port: 7802, by }.to_string();
        assert_eq!(CheckError::NotRunning { port: 7801 }.to_string(), "no server is running on port 7801");
        assert_eq!(used(Stranger::App("wordcraft".into())), "port 7802 is used by the hub server of wordcraft");
        assert_eq!(used(Stranger::Program), "port 7802 is used by another program");
        assert_eq!(Stranger::Silent.to_string(), "a program that does not answer");
        assert_eq!(CheckError::Unreachable { port: 7802 }.to_string(), "the program on port 7802 does not answer");
        assert_eq!(CheckError::NoAnswer { to: "tools/list".into() }.to_string(), "no answer to tools/list");
        let refused = "The engine refused to initialize: no answer";
        assert_eq!(CheckError::Failed(refused.to_string()).to_string(), refused);
    }

    #[test]
    fn a_library_that_stays_open_says_why() {
        let close = |answer: Option<Value>| server(&[answer]).0.close_library();
        let answered = |result: Value| close(Some(json!({ "jsonrpc": "2.0", "id": "hub-close", "result": result })));
        assert_eq!(answered(json!({ "ok": true })), Ok(()));
        let cases = [
            (answered(json!({ "ok": false, "error": "The engine exited (code 3)" })), "The engine exited (code 3)"),
            (answered(json!({ "ok": false })), "the library could not be closed"),
            (close(Some(json!({ "jsonrpc": "2.0", "id": "hub-close", "error": { "code": -32601, "message": "unknown" } }))), "the server refused the request"),
            (close(None), "no answer from the server"),
            (Err(CloseError::NoConnection), "the server does not answer"),
            (Err(CloseError::Server(CheckError::Unreachable { port: 7801 })), "the program on port 7801 does not answer"),
        ];
        for (closed, text) in cases {
            assert_eq!(closed.unwrap_err().to_string(), text);
        }
    }

    #[test]
    fn a_connection_let_go_of_ends_though_another_program_has_a_copy_of_it() {
        let (conn, lines) = server(&[None]);
        let copy = conn.writer();
        drop(conn);
        assert_eq!(lines.recv_timeout(Duration::from_secs(10)), Err(mpsc::RecvTimeoutError::Disconnected));
        drop(copy);
    }

    /// A connection to a server that sends `data` over and over, with `pause`
    /// between, for as long as it is heard.
    fn server_that_never_ends(data: Vec<u8>, pause: Duration) -> Conn {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            while stream.write_all(&data).is_ok() {
                thread::sleep(pause);
            }
        });
        Conn::over(stream)
    }

    /// The time given used to start again at each byte.
    #[test]
    fn an_answer_that_never_ends_is_waited_for_only_as_long_as_it_was_given() {
        let started = Instant::now();
        let mut conn = server_that_never_ends(b"x".to_vec(), Duration::from_millis(50));
        assert_eq!(conn.call("1", "hub/status", None, Duration::from_millis(400)), None);
        // Whole lines that aren't the answer.
        let mut conn = server_that_never_ends(b"{}\n".to_vec(), Duration::from_millis(50));
        assert_eq!(conn.call("1", "hub/status", None, Duration::from_millis(400)), None);
        assert!(started.elapsed() < Duration::from_secs(5), "took {:?}", started.elapsed());
    }

    #[test]
    fn a_line_no_server_would_send_is_not_kept_in_memory() {
        let mut conn = server_that_never_ends(vec![b'x'; 1 << 20], Duration::ZERO);
        assert!(matches!(conn.exchange("1", "hub/status", None, Duration::from_secs(60)), Err(Unanswered::Gibberish)));
    }

    /// What takes each connection on a port of its own and closes it, a number of times, then goes.
    fn closing(times: usize) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            (1..times).for_each(|_| drop(listener.accept()));
            // Whoever finds the last connection closed finds the port free.
            let last = (times > 0).then(|| listener.accept());
            drop(listener);
            drop(last);
        });
        port
    }

    /// A program on a port of its own that does `with` each connection what it likes.
    fn program(with: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let with = std::sync::Arc::new(with);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let with = with.clone();
                thread::spawn(move || with(stream));
            }
        });
        port
    }

    /// Whatever it answers, all it ever hears is the number made up for the connection.
    #[test]
    fn a_program_that_isnt_a_hub_server_hears_nothing_of_the_token() {
        let made_up = protocol::challenge(&"a".repeat(64), &"b".repeat(64)).to_string();
        let answers: [(&str, Stranger); 5] = [
            (protocol::DENIED, Stranger::OtherHub),
            (&made_up, Stranger::OtherHub),
            (r#"{"jsonrpc":"2.0","id":"hub-status","result":{"app":"fake"}}"#, Stranger::Program),
            ("HTTP/1.1 400 Bad Request", Stranger::Program),
            ("", Stranger::Silent),
        ];
        for (answer, stranger) in answers {
            let (heard, all) = mpsc::channel();
            let says = answer.to_string();
            let port = program(move |stream| {
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                while let Some(line) = read_line(&mut lines) {
                    let _ = heard.send(line);
                    if !says.is_empty() {
                        let _ = (&stream).write_all(&rpc::framed(&says));
                    }
                }
            });
            // Long enough for a busy computer, when an answer is to come.
            let within = Duration::from_secs(if answer.is_empty() { 2 } else { 60 });
            assert_eq!(occupant_within("fake", port, within), Occupant::Other(stranger), "{answer}");
            let heard: Vec<String> = all.try_iter().collect();
            assert!(!heard.is_empty(), "{answer}");
            for line in heard {
                let said: Value = serde_json::from_str(&line).unwrap();
                assert!(matches!(protocol::hello_of(&said), Some(protocol::Hello::Number(_))), "{answer}: it heard {line}");
                assert!(!line.contains(token::load().unwrap()), "{answer}: it heard {line}");
            }
        }
    }

    /// The server's answer is the right one, for its own port: nobody gets in through the other.
    #[test]
    fn a_program_that_passes_everything_on_to_a_server_on_another_port_is_no_way_in() {
        let (let_in, entered) = mpsc::channel();
        let server = |port: u16, let_in: mpsc::Sender<bool>| {
            move |stream: TcpStream| {
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                let _ = let_in.send(greeting::let_in(&mut lines, &mut &stream, port, token::load().unwrap(), |_| false));
            }
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let theirs = listener.local_addr().unwrap().port();
        let serve = server(theirs, let_in);
        thread::spawn(move || listener.incoming().flatten().for_each(serve));
        let between = program(move |client| {
            let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, theirs)) else { return };
            let (mut from_client, mut to_server) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            thread::spawn(move || {
                let _ = std::io::copy(&mut from_client, &mut to_server);
                let _ = to_server.shutdown(Shutdown::Both);
            });
            let _ = std::io::copy(&mut &server, &mut &client);
            let _ = client.shutdown(Shutdown::Both);
        });
        assert!(Conn::open(between, Duration::from_secs(60)).is_none());
        assert!(!entered.recv_timeout(Duration::from_secs(60)).unwrap(), "the server let it in");
        // Straight to it, the way is open.
        assert!(Conn::open(theirs, Duration::from_secs(60)).is_some());
        assert!(entered.recv_timeout(Duration::from_secs(60)).unwrap());
    }

    /// The look another part of the hub took at the port, or a server that was just stopping.
    #[test]
    fn what_lets_go_of_the_port_without_a_word_does_not_have_it() {
        assert!(once_let_go_of(|| occupant("fake", closing(1)) == Occupant::Free));
        assert_eq!(occupant("fake", closing(100)), Occupant::Other(Stranger::Silent));
    }

    /// Two chats that begin together start a server each, and one of them finds the port taken and
    /// ends. On a busy computer the other may take seconds to say that it is there.
    #[test]
    fn the_server_another_was_quicker_to_start_is_waited_for_however_busy() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut asked = BufReader::new(stream.try_clone().unwrap());
                    if greeting::let_in(&mut asked, &mut &stream, port, token::load().unwrap(), |_| false) && read_line(&mut asked).is_some() {
                        thread::sleep(GLANCE + Duration::from_millis(1500));
                        let _ = (&stream).write_all(&rpc::framed(&json!({ "id": "hub-status", "result": { "app": "fake" } }).to_string()));
                    }
                });
            }
        });
        let log = Folder::new("server-quicker").join("fake.log");
        let found = wait_for_server("fake", port, ending(), Duration::from_secs(60), &log, 0);
        assert_eq!(found.map(|status| status.app), Ok("fake".to_string()));
    }

    /// Another program took the port as the server was starting: that is said, not that the server,
    /// which has ended, was slow. It may end while the port is being looked at, which takes all the
    /// time that is left when what has it says nothing.
    #[test]
    fn a_port_taken_as_the_server_starts_is_said_to_be() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (program, args) = if cfg!(windows) { ("ping", vec!["-n", "120", "127.0.0.1"]) } else { ("sleep", vec!["120"]) };
        let args: Vec<String> = args.into_iter().map(String::from).collect();
        let server = proc::spawn_detached(Path::new(program), &args).unwrap();
        let running = proc::Seen::now(server.id()).expect("it runs");
        thread::spawn(move || {
            let looking = listener.accept();
            running.end();
            thread::sleep(Duration::from_secs(60));
            drop(looking);
        });
        let log = Folder::new("server-port-taken").join("fake.log");
        let found = wait_for_server("fake", port, server, Duration::from_secs(4), &log, 0);
        assert_eq!(found.unwrap_err(), StartError::PortUsed { port, by: Stranger::Silent });
    }

    /// A program that ends as it starts.
    fn ending() -> proc::Detached {
        let (program, args) = if cfg!(windows) { ("cmd", ["/C", "exit 2"]) } else { ("sh", ["-c", "exit 2"]) };
        proc::spawn_detached(Path::new(program), &args.map(String::from)).unwrap()
    }

    #[test]
    fn a_server_that_ends_as_it_starts_is_not_waited_for_and_says_why() {
        let dir = Folder::new("server-ends");
        let log = dir.join("fake.log");
        std::fs::write(&log, "2026-12-23 10:00:00  Server 1.0 started\n").unwrap();
        let before = logger::length(&log);
        let port = closing(0);
        let began = Instant::now();
        let wait = || wait_for_server("fake", port, ending(), Duration::from_secs(60), &log, before).unwrap_err().to_string();
        assert_eq!(wait(), format!("the server ended as it started (log: {})", log.display()), "what the log said before is of another one");

        let mut text = std::fs::read_to_string(&log).unwrap();
        text.push_str("2026-12-23 10:00:01  Something\n2026-12-23 10:00:01  fake is not installed: its tool was not found\n");
        std::fs::write(&log, text).unwrap();
        assert_eq!(wait(), format!("the server ended as it started: fake is not installed: its tool was not found (log: {})", log.display()));
        assert!(began.elapsed() < Duration::from_secs(20), "it waited {:?}", began.elapsed());
    }

    /// Below 1024 a port is the system's, on Linux: for all but root, and not in every container.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_port_the_system_keeps_is_said_to_be_that() {
        if take(1).is_err_and(|why| why.kind() == ErrorKind::PermissionDenied) {
            assert_eq!(occupant("fake", 1), Occupant::Other(Stranger::System));
        }
        assert_eq!(Stranger::System.to_string(), "the system, which keeps it for itself");
    }
}
