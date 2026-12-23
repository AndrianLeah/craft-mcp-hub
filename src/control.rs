//! Talking to a hub server from outside: is it up, what is it doing, start it, stop it.

use crate::protocol::{self, HubMethod, MCP_VERSION, ONCE};
use crate::rpc::read_line;
use crate::{logger, paths, proc, rpc, token, VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::io::{BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineStatus {
    /// `starting`, `ready`, `idle` (stopped because nobody used it: the next request starts it),
    /// `failed` or `stopped`.
    pub state: String,
    pub pid: u32,
    pub started_at: u64,
    /// Restarts after the engine ended, for a library or for an update; not its starts after an
    /// idle stop.
    pub restarts: u64,
    /// The engine's own name and version.
    pub server: String,
    /// The command line it was started with (without a library).
    pub command: String,
    /// The seconds with no session after which the server stops the engine; 0 never.
    pub idle_stop: u64,
    /// The seconds without a request, with sessions connected, after which it stops it; 0 never.
    pub quiet_stop: u64,
    /// The memory the engine holds, in bytes; 0 while it isn't running.
    pub memory: u64,
    /// The programs the engine started, still running.
    pub programs: Vec<ProgramStatus>,
}

/// A program an engine started, as the status shows it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgramStatus {
    pub pid: u32,
    /// Its file name.
    pub name: String,
    /// The memory it holds, in bytes.
    pub memory: u64,
    /// When it started, in seconds since the epoch; 0 when the system doesn't say.
    pub started_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub app: String,
    pub port: u16,
    pub pid: u32,
    /// The memory the server itself holds, in bytes.
    pub memory: u64,
    pub version: String,
    pub started_at: u64,
    pub engine: EngineStatus,
    pub library: Option<String>,
    pub sessions: usize,
    pub session_names: Vec<String>,
    /// The sessions on the shared engine (on a live server, the app's window).
    pub chats: Vec<ChatStatus>,
    pub requests: u64,
    /// The work asked of the server minute by minute in the last hour, the oldest first.
    pub activity: Vec<u32>,
    pub pending: usize,
    pub last_error: String,
    pub stderr_tail: Vec<String>,
    /// The private workspaces: engines sessions opened to work apart from the others. The shared
    /// engine is `engine` above.
    pub workspaces: Vec<WorkspaceStatus>,
    /// For a live server: the desktop app it drives.
    pub live: Option<LiveStatus>,
}

/// A private workspace, with an engine of its own.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkspaceStatus {
    pub name: String,
    /// As the shared engine's: `starting`, `ready`, `failed` or `stopped`.
    pub state: String,
    pub pid: u32,
    /// When its engine started, in seconds since the epoch.
    pub started_at: u64,
    pub sessions: usize,
    pub library: Option<String>,
    pub chats: Vec<ChatStatus>,
    /// As the shared engine's: what it holds, and the programs it started.
    pub memory: u64,
    pub programs: Vec<ProgramStatus>,
}

/// A session, as the status shows it: its AI client (the name and version it gave), whether it
/// has a request under way, and how long since it last did.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatStatus {
    pub client: String,
    pub working: bool,
    /// Seconds since it last asked the engine to do something; `None` if it never did, or let go
    /// of the app since. A session that only connected never did.
    pub idle_for: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveStatus {
    /// The desktop app's control port.
    pub control: u16,
    /// Whether something listens on it: the app, open.
    pub app_open: bool,
    /// How the server opens the app (empty when it wasn't found).
    pub open: String,
}

pub enum Probe {
    /// Nothing is listening on the port.
    Down,
    /// Something that isn't a hub server we can talk to; the text says what.
    Foreign(String),
    Up(Box<Status>),
}

/// Whether something has the port. Asked by trying to take it ourselves, which answers at once:
/// connecting to a closed local port takes Windows about two seconds to give up on.
pub fn port_in_use(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err()
}

pub struct Conn {
    reader: BufReader<TcpStream>,
    stream: TcpStream,
}

impl Conn {
    /// Connects to the server on the port and presents the hub token.
    pub fn open(port: u16, timeout: Duration) -> Option<Conn> {
        let stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout).ok()?;
        let mut conn = Conn::over(stream)?;
        conn.send_line(&protocol::hello(token::get()).to_string()).then_some(conn)
    }

    fn over(stream: TcpStream) -> Option<Conn> {
        let _ = stream.set_nodelay(true);
        Some(Conn { reader: BufReader::new(stream.try_clone().ok()?), stream })
    }

    pub fn send_line(&mut self, line: &str) -> bool {
        let mut data = Vec::with_capacity(line.len() + 1);
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        self.stream.write_all(&data).is_ok()
    }

    /// The next line, or `None` when the server closed the connection.
    pub fn read_line(&mut self) -> Option<String> {
        read_line(&mut self.reader)
    }

    /// A second handle on the connection, for writing while another thread reads.
    pub fn writer(&self) -> Option<TcpStream> {
        self.stream.try_clone().ok()
    }

    /// Sends a request and returns its answer, skipping anything else that arrives meanwhile.
    /// `None` when no answer comes in time. A refused token comes back as [`protocol::DENIED`].
    pub fn call(&mut self, id: &str, method: &str, params: Option<Value>, timeout: Duration) -> Option<Value> {
        let mut request = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        if let Some(params) = params {
            request["params"] = params;
        }
        if !self.send_line(&request.to_string()) {
            return None;
        }
        let deadline = Instant::now() + timeout;
        // On the handle that reads: on Windows a copy of a socket has a wait of its own.
        let _ = self.reader.get_ref().set_read_timeout(Some(timeout));
        let answer = loop {
            let Some(line) = self.read_line() else { break None };
            let Ok(value) = serde_json::from_str::<Value>(&line) else { break None };
            if value.get("id").and_then(Value::as_str) == Some(id) || value.get("hub").is_some() {
                break Some(value);
            }
            if Instant::now() >= deadline {
                break None;
            }
        };
        let _ = self.reader.get_ref().set_read_timeout(None);
        answer
    }

    /// Begins as a client session does: `initialize`, whose result it returns, then the word that
    /// it was heard.
    fn handshake(&mut self) -> Result<Map<String, Value>, String> {
        let params = json!({ "protocolVersion": MCP_VERSION, "capabilities": {}, "clientInfo": { "name": "crafthub-check", "version": VERSION } });
        let answer = self.call("check-1", "initialize", Some(params), Duration::from_secs(30)).ok_or("no answer to initialize")?;
        if protocol::is_denied(&answer) {
            return Err("the server refused the hub token".to_string());
        }
        if let Some(why) = failure(&answer) {
            return Err(why);
        }
        let Some(init) = answer.get("result").and_then(Value::as_object) else { return Err("no answer to initialize".to_string()) };
        self.send_line(&protocol::initialized().to_string());
        Ok(init.clone())
    }
}

/// What is on the port.
pub fn status(port: u16) -> Probe {
    if !port_in_use(port) {
        return Probe::Down;
    }
    // Another status check may have been holding the port for an instant: look twice before
    // deciding that something else owns it.
    let mut conn = Conn::open(port, Duration::from_millis(700));
    if conn.is_none() {
        thread::sleep(Duration::from_millis(150));
        if !port_in_use(port) {
            return Probe::Down;
        }
        conn = Conn::open(port, Duration::from_millis(700));
    }
    let Some(mut conn) = conn else { return Probe::Foreign("a program that does not answer".to_string()) };
    match conn.call("hub-status", HubMethod::Status.as_str(), None, Duration::from_secs(3)) {
        Some(answer) if protocol::is_denied(&answer) => Probe::Foreign("a hub server started from another hub folder (its token differs)".to_string()),
        Some(answer) => match answer.get("result").cloned().and_then(|r| serde_json::from_value::<Status>(r).ok()) {
            Some(status) if !status.app.is_empty() => Probe::Up(Box::new(status)),
            _ => Probe::Foreign("another program".to_string()),
        },
        None => Probe::Foreign("another program".to_string()),
    }
}

/// What is on the port, looking again for a few seconds while it is held by something that does
/// not answer as a hub server: a server that has just stopped keeps its port for an instant after
/// it no longer answers.
fn settled_status(port: u16) -> Probe {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let probe = status(port);
        if !matches!(probe, Probe::Foreign(_)) || Instant::now() >= deadline {
            return probe;
        }
        thread::sleep(Duration::from_millis(150));
    }
}

/// Starts the app's server unless it is already up, and waits until it answers.
pub fn ensure_server(app: &str, port: u16, wait: Duration) -> Result<Status, String> {
    let check = |probe: Probe| match probe {
        Probe::Up(status) if status.app == app => Ok(Some(*status)),
        Probe::Up(status) => Err(format!("port {port} is already used by the hub server of {}", status.app)),
        Probe::Foreign(who) => Err(format!("port {port} is already used by {who}")),
        Probe::Down => Ok(None),
    };
    if let Some(status) = check(settled_status(port))? {
        return Ok(status);
    }
    let exe = paths::hub_exe();
    proc::spawn_detached(&exe, &["serve".to_string(), app.to_string()]).map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(150));
        if let Some(status) = check(status(port))? {
            return Ok(status);
        }
    }
    Err(format!("the server did not start on port {port} within {} s (log: {})", wait.as_secs(), logger::server_log(app).display()))
}

/// Stops the app's server if it is the one on the port. Returns whether a server was stopped.
pub fn shutdown(port: u16, app: &str) -> bool {
    let Probe::Up(running) = status(port) else { return false };
    if running.app != app {
        return false;
    }
    if let Some(mut conn) = Conn::open(port, Duration::from_millis(700)) {
        conn.call("hub-stop", HubMethod::Shutdown.as_str(), None, Duration::from_secs(3));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while port_in_use(port) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
    }
    if port_in_use(port) {
        proc::kill(running.pid);
    }
    true
}

/// Closes the library the app's engine has open. Fine when no server is running.
pub fn close_library(port: u16) -> Result<(), String> {
    if !port_in_use(port) {
        return Ok(());
    }
    let mut conn = Conn::open(port, Duration::from_secs(1)).ok_or("the server does not answer")?;
    let answer = conn.call("hub-close", HubMethod::CloseLibrary.as_str(), None, Duration::from_secs(100)).ok_or("no answer from the server")?;
    let result = answer.get("result").ok_or("the server refused the request")?;
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(())
    } else {
        Err(result.get("error").and_then(Value::as_str).unwrap_or("the library could not be closed").to_string())
    }
}

pub struct CheckOk {
    pub tools: usize,
    /// The tools' names.
    pub names: Vec<String>,
    pub millis: u128,
    pub server: String,
}

/// A full MCP round trip through the server, as a client session would do: initialize, then list
/// the tools.
pub fn check(port: u16) -> Result<CheckOk, String> {
    let started = Instant::now();
    let (mut conn, init) = checking(port)?;
    let tools = conn.call("check-2", "tools/list", Some(json!({})), Duration::from_secs(30)).ok_or("no answer to tools/list")?;
    if let Some(why) = failure(&tools) {
        return Err(why);
    }
    let listed = tools.get("result").and_then(|r| r.get("tools")).and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(CheckOk {
        tools: listed.len(),
        names: listed.iter().filter_map(|tool| tool.get("name").and_then(Value::as_str).map(String::from)).collect(),
        millis: started.elapsed().as_millis(),
        server: rpc::server_label(&init),
    })
}

/// One call of a tool that takes no arguments through the server, as a session would make it: for
/// a live server, one that reaches the open app. The tool's text, or why it failed.
pub fn call_tool(port: u16, tool: &str) -> Result<String, String> {
    let (mut conn, _) = checking(port)?;
    let mut call = |id: &str| -> Result<String, String> {
        let answer = conn
            .call(id, "tools/call", Some(json!({ "name": tool, "arguments": {} })), Duration::from_secs(60))
            .ok_or_else(|| format!("no answer to {tool}"))?;
        if let Some(why) = failure(&answer) {
            return Err(why);
        }
        let result = answer.get("result").cloned().unwrap_or_default();
        let text: Vec<&str> =
            result.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|part| part.get("text").and_then(Value::as_str)).collect();
        let text = text.join(" ");
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(text);
        }
        Ok(text)
    };
    match call("call-2") {
        // Another session is working: told once, and the check is no work of a person's.
        Err(why) if why.contains(ONCE) => call("call-3"),
        answered => answered,
    }
}

/// A connection for one of the hub's own checks, once the server has answered its `initialize`,
/// with that answer.
fn checking(port: u16) -> Result<(Conn, Map<String, Value>), String> {
    if !port_in_use(port) {
        return Err(format!("no server is running on port {port}"));
    }
    let mut conn = Conn::open(port, Duration::from_secs(1)).ok_or_else(|| format!("the program on port {port} does not answer"))?;
    let init = conn.handshake()?;
    Ok((conn, init))
}

/// What an answer says went wrong, when it is an error.
fn failure(answer: &Value) -> Option<String> {
    answer.get("error").map(|error| error.get("message").and_then(Value::as_str).unwrap_or("error").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        (Conn::over(stream).unwrap(), lines)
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

    /// Whatever the check goes on to ask: calling a tool used to blame the tool.
    #[test]
    fn a_check_says_why_the_server_did_not_let_it_in() {
        let said = |answer: Option<Value>| server(&[answer]).0.handshake().unwrap_err();
        assert_eq!(said(Some(serde_json::from_str(protocol::DENIED).unwrap())), "the server refused the hub token");
        let failed = json!({ "jsonrpc": "2.0", "id": "check-1", "error": { "code": -32000, "message": "The engine exited (code 3)" } });
        assert_eq!(said(Some(failed)), "The engine exited (code 3)");
        assert_eq!(said(None), "no answer to initialize");
    }
}
