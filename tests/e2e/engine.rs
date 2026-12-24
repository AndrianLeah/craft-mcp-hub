//! The stand-in engine: what the hub starts in place of an app's command-line tool. It speaks MCP
//! over stdio like the real ones, and writes down each start with its arguments, so the tests can
//! see the library and folder options the hub gave it.
//!
//! Its tools:
//! - `echo` answers with its `text`, after `steps` progress notifications when the caller asked
//!   for progress;
//! - `rendezvous` keeps its answer until a second call arrives, then answers both, the later one
//!   first;
//! - `announce` sends a logging notification with its `text`, then answers;
//! - `crash` ends the engine without answering.
//!
//! Every answer says which id the engine saw, its process id and the library it has open.
//!
//! While a file named like its record with the extension `refuse` exists, it won't start: it says
//! so, after what the file holds, and exits with code 3. With one named `child`, it starts a program
//! of its own that sleeps until it is ended, as an engine may start helpers (this test program
//! again, with `SLEEP_VAR` set; on macOS and Linux `sleep`, another program than the engine), and
//! writes it down as `{"child": pid, "of": its own pid}`. With one named `deaf`, it doesn't exit
//! when its input closes, as an engine that hangs wouldn't. With one named `mute`, it never answers
//! `initialize`, as an engine that hangs at start; with one named `slow`, it answers after the
//! milliseconds in it. With one named `tidy`, it takes half a second once its input has closed, as
//! an engine that saves on its way out, and then writes its process id down in a file with the
//! extension `tidied`. With one named `silent-help`, it doesn't answer `--help` either, as a tool an
//! antivirus holds up right after an update.
//!
//! A library with a file named `in-use` in it is another program's: started on it, the engine says
//! so and exits.
//!
//! Not listed: `ask` puts a request to its client (`method`, with `params`) and
//! answers with the client's answer, as an engine asks for a model's answer (sampling), a question
//! to the person (elicitation) or the folders it may use. `leave`, not listed either, answers, then
//! closes the engine's output at once and exits four seconds later.
//!
//! Started with `mcp --attach PORT`, it is attached to a desktop app instead, as FigCraft's tool
//! is: it ends at once when nothing listens on the port, and when the app goes away later. Started
//! with `--control PORT`, it is that desktop app: it listens on the port until it is ended, and
//! writes its starts down too, marked `app`.
//!
//! With the agent link (a file named like its record with the extension `window`, holding the
//! app's settings folder), started with no argument, it is that desktop app as the Craft apps are now:
//! while a file with the extension `consent` exists (the person lets agents use it), it publishes
//! `agent-connection.json` in the settings folder, with the port it listens on. Started with
//! `mcp --when-closed …`, the engine sends each call to that window: with no window, it fails as
//! the real tools do; started without consent, it works without a window for its whole run, as
//! FigCraft's tool does. Its answers say whether they came from the window, and it lists
//! `agent_folders` too.
//!
//! It is Claude Code's `claude` program too (see `claude.rs`), for a hub that is told so.

use crate::claude;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

/// Set to a file, it makes the test program the engine, which records its starts in that file.
pub const RECORD_VAR: &str = "CRAFTHUB_E2E_ENGINE";

/// The hub works out how to start a tool it has no profile for from its help: here `mcp`, a
/// library chosen with `--library`, and folders it may be given several of.
const HELP: &str = "fake-engine: the stand-in engine of craft-mcp-hub's end-to-end tests

Usage: fake-engine mcp [--library DIR] [--automation-read-root DIR]... [--automation-write-root DIR]...

Repeat either flag to grant access to more folders.
";

/// What a tool with the Craft suite's agent link adds to its help: plain `mcp` works in the app's
/// open window while the person lets agents use the app.
const AGENT_LINK_HELP: &str = "
With the agent link: mcp [--headless] [--when-closed launch|headless|error]
";

/// Set, the test program sleeps until it is ended: a program an engine started.
pub const SLEEP_VAR: &str = "CRAFTHUB_E2E_SLEEP";

/// Set, an engine attached to a desktop app keeps running when the app goes away.
pub const OUTLIVES_APP_VAR: &str = "CRAFTHUB_E2E_OUTLIVES_APP";

fn reach_app(port: u16) -> std::io::Result<TcpStream> {
    TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(10))
}

/// The value that follows a flag.
fn value_of<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().position(|arg| arg == flag).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// Asked for its help while there is a `hold` file beside it, this program says so in an `asked`
/// file and answers once the first is gone, as a tool that is slow to start does.
fn hold_help() {
    let Ok(program) = std::env::current_exe() else { return };
    let hold = program.with_extension("hold");
    if hold.exists() {
        let _ = std::fs::write(program.with_extension("asked"), "");
        let deadline = Instant::now() + Duration::from_secs(15);
        while hold.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn run(record: PathBuf) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if claude::is_for_it(&args) {
        return claude::run(&record, &args);
    }
    if args.iter().any(|arg| arg == "--help") {
        hold_help();
        if record.with_extension("silent-help").exists() {
            sleep_forever();
        }
        let link = if record.with_extension("agent-link").exists() { AGENT_LINK_HELP } else { "" };
        print!("{HELP}{link}");
        return ExitCode::SUCCESS;
    }
    if args.first().map(String::as_str) != Some("mcp") {
        if let Some(port) = value_of(&args, "--control").and_then(|port| port.parse().ok()) {
            return desktop_app(record, port, &args);
        }
        // Opened plainly, as the hub opens an app whose window accepts agents.
        if let Some(folder) = window_folder(&record).filter(|_| args.is_empty()) {
            return window_app(record, folder, &args);
        }
    }
    if let Some(port) = value_of(&args, "--attach").and_then(|port| port.parse::<u16>().ok()) {
        match reach_app(port) {
            // Ends with the app, as some tools do. Others (FigCraft's) outlive it and reach it
            // again on each call: so does this one with OUTLIVES_APP_VAR set.
            Ok(mut app) if std::env::var_os(OUTLIVES_APP_VAR).is_none() => drop(thread::spawn(move || {
                let mut buffer = [0u8; 64];
                while matches!(app.read(&mut buffer), Ok(n) if n > 0) {}
                eprintln!("fake-engine: the app has gone");
                std::process::exit(4);
            })),
            Ok(_) => {}
            Err(e) => {
                eprintln!("fake-engine: can't reach the app at 127.0.0.1:{port}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Ok(first) = fs::read_to_string(record.with_extension("refuse")) {
        eprintln!("{first}fake-engine: told not to start");
        return ExitCode::from(3);
    }
    let library = value_of(&args, "--library").map(str::to_string);
    if library.as_ref().is_some_and(|library| PathBuf::from(library).join("in-use").exists()) {
        eprintln!("fake-engine: the library is already open in another program");
        return ExitCode::from(5);
    }
    let start = json!({ "pid": std::process::id(), "args": args });
    let written = OpenOptions::new().create(true).append(true).open(&record).and_then(|mut file| file.write_all(format!("{start}\n").as_bytes()));
    if let Err(e) = written {
        eprintln!("fake-engine: cannot write to {}: {e}", record.display());
        return ExitCode::FAILURE;
    }
    eprintln!("fake-engine: started with {}", args.join(" "));
    if record.with_extension("child").exists() {
        start_child(&record);
    }

    let attached = value_of(&args, "--attach").and_then(|port| port.parse::<u16>().ok());
    let mute = record.with_extension("mute").exists();
    if let Some(ms) = std::fs::read_to_string(record.with_extension("slow")).ok().and_then(|ms| ms.parse().ok()) {
        thread::sleep(Duration::from_millis(ms));
    }
    let window = args.iter().any(|arg| arg == "--when-closed").then(|| window_folder(&record)).flatten();
    let window = window.map(|folder| Window { folder, consent_at_start: record.with_extension("consent").exists() });
    let mut engine = Engine { library, held: None, attached, mute, asking: None, asked: 0, window, in_window: None };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if let Ok(message) = serde_json::from_str::<Value>(&line) {
            engine.handle(&message);
        }
    }
    if record.with_extension("tidy").exists() {
        thread::sleep(Duration::from_millis(500));
        let tidied = OpenOptions::new().create(true).append(true).open(record.with_extension("tidied"));
        let _ = tidied.and_then(|mut file| writeln!(file, "{}", std::process::id()));
    }
    if record.with_extension("deaf").exists() {
        eprintln!("fake-engine: input closed, staying anyway");
        sleep_forever();
    }
    ExitCode::SUCCESS
}

/// Starts a program that sleeps until it is ended, and writes it down.
fn start_child(record: &std::path::Path) {
    let Ok(program) = std::env::current_exe() else { return };
    let mut command = std::process::Command::new(if cfg!(unix) { "sleep".into() } else { program });
    if cfg!(unix) {
        command.arg("3600");
    }
    let started = command
        .env_remove(RECORD_VAR)
        .env(SLEEP_VAR, "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(child) = started {
        let line = json!({ "child": child.id(), "of": std::process::id() });
        let _ = OpenOptions::new().append(true).open(record).and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()));
    }
}

/// Closes this program's output for good, as it is once a program has ended.
fn close_output() {
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        // SAFETY: nothing writes to it from here on: the engine only waits to exit.
        drop(unsafe { OwnedHandle::from_raw_handle(std::io::stdout().as_raw_handle()) });
    }
    #[cfg(unix)]
    {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        // SAFETY: as above.
        drop(unsafe { OwnedFd::from_raw_fd(std::io::stdout().as_raw_fd()) });
    }
}

pub fn sleep_forever() -> ! {
    loop {
        thread::sleep(Duration::from_secs(3600));
    }
}

/// The stand-in desktop app: its control server on the port, holding every connection open until
/// the app is ended.
fn desktop_app(record: PathBuf, port: u16, args: &[String]) -> ExitCode {
    // Its start is recorded before it listens: the hub takes the app for open once it listens,
    // and a test may look for the record from then on.
    // When it started too: process ids are given again, quickly on Windows, and a test ends only
    // the process it started.
    let started_at = crafthub::proc::running(std::process::id()).map_or(0, |me| me.started_at);
    let start = json!({ "app": true, "pid": std::process::id(), "startedAt": started_at, "args": args });
    let written = OpenOptions::new().create(true).append(true).open(&record).and_then(|mut file| file.write_all(format!("{start}\n").as_bytes()));
    if written.is_err() {
        return ExitCode::FAILURE;
    }
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("fake app: can't listen on port {port}: {e}");
            return ExitCode::FAILURE;
        }
    };
    for mut connection in listener.incoming().flatten() {
        thread::spawn(move || {
            let mut buffer = [0u8; 64];
            while matches!(connection.read(&mut buffer), Ok(n) if n > 0) {}
        });
    }
    ExitCode::SUCCESS
}

/// The settings folder of the stand-in desktop app with the agent link, when it has it.
fn window_folder(record: &std::path::Path) -> Option<PathBuf> {
    let folder = std::fs::read_to_string(record.with_extension("window")).ok()?;
    Some(PathBuf::from(folder.trim()))
}

/// The port of the stand-in desktop app's window that accepts agents, if one does.
fn window_port(folder: &std::path::Path) -> Option<u16> {
    let text = std::fs::read_to_string(folder.join("agent-connection.json")).ok()?;
    let port = serde_json::from_str::<Value>(&text).ok()?.get("port")?.as_u64()?;
    let port = u16::try_from(port).ok()?;
    reach_app(port).is_ok().then_some(port)
}

/// The stand-in desktop app with the agent link: it listens on a port of its own, and publishes it
/// in its settings folder while the person lets agents use it.
fn window_app(record: PathBuf, folder: PathBuf, args: &[String]) -> ExitCode {
    let started_at = crafthub::proc::running(std::process::id()).map_or(0, |me| me.started_at);
    let start = json!({ "app": true, "pid": std::process::id(), "startedAt": started_at, "args": args });
    let written = OpenOptions::new().create(true).append(true).open(&record).and_then(|mut file| file.write_all(format!("{start}\n").as_bytes()));
    let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else { return ExitCode::FAILURE };
    let (Ok(()), Ok(address)) = (written, listener.local_addr()) else { return ExitCode::FAILURE };
    thread::spawn(move || {
        for mut connection in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut buffer = [0u8; 64];
                while matches!(connection.read(&mut buffer), Ok(n) if n > 0) {}
            });
        }
    });
    let file = folder.join("agent-connection.json");
    let connection = json!({ "version": 1, "pid": std::process::id(), "port": address.port(), "tokenFile": folder.join("agent-control.token"), "app": "1.0" });
    loop {
        let consent = record.with_extension("consent").exists();
        if consent && !file.exists() {
            let _ = std::fs::create_dir_all(&folder);
            let _ = std::fs::write(&file, connection.to_string());
        } else if !consent && file.exists() {
            let _ = std::fs::remove_file(&file);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// An engine with the agent link: where its calls go.
struct Window {
    /// The desktop app's settings folder.
    folder: PathBuf,
    /// The person let agents use the app when the engine started: without it, it works without a
    /// window for its whole run.
    consent_at_start: bool,
}

struct Engine {
    library: Option<String>,
    /// The `rendezvous` call waiting for a second one: its id and text.
    held: Option<(Value, String)>,
    /// The control port of the desktop app it is attached to.
    attached: Option<u16>,
    /// It never answers `initialize`.
    mute: bool,
    /// The `ask` call waiting for its client's answer: the id the engine asked under, and the call's.
    asking: Option<(String, Value)>,
    asked: u64,
    /// With the agent link: the app's window, where its calls go.
    window: Option<Window>,
    /// Whether the call being answered went to the window.
    in_window: Option<bool>,
}

fn send(message: &Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{message}").and_then(|_| out.flush()).is_err() {
        // The hub has gone.
        std::process::exit(0);
    }
}

fn answer(id: &Value, result: Value) {
    send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

fn tools() -> Value {
    let text = |description: &str| json!({ "type": "object", "properties": { "text": { "type": "string", "description": description } } });
    json!([
        { "name": "echo", "description": "Answers with the text, reporting progress first when asked to.", "inputSchema": {
            "type": "object",
            "properties": { "text": { "type": "string" }, "steps": { "type": "integer", "description": "How many progress notifications to send" } }
        } },
        { "name": "rendezvous", "description": "Answers once a second call arrives, both at once.", "inputSchema": text("Returned in the answer") },
        { "name": "announce", "description": "Sends the text to every session as a logging notification.", "inputSchema": text("What to announce") },
        { "name": "crash", "description": "Ends the engine without answering.", "inputSchema": { "type": "object", "properties": {} } },
    ])
}

impl Engine {
    fn handle(&mut self, message: &Value) {
        // An answer from its client, to an `ask`.
        if message.get("method").is_none() {
            let answered = message.get("id").and_then(Value::as_str);
            if let Some((_, call)) = self.asking.take_if(|(asked, _)| Some(asked.as_str()) == answered) {
                answer(&call, json!({ "content": [{ "type": "text", "text": message.to_string() }], "structuredContent": message }));
            }
            return;
        }
        // Notifications (no id) need nothing.
        let (Some(method), Some(id)) = (message.get("method").and_then(Value::as_str), message.get("id")) else { return };
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        match method {
            "initialize" if self.mute => eprintln!("fake-engine: not answering initialize"),
            "initialize" => answer(
                id,
                json!({
                    "protocolVersion": params.get("protocolVersion").cloned().unwrap_or_else(|| json!("2025-06-18")),
                    "capabilities": { "tools": {}, "logging": {} },
                    "serverInfo": { "name": "fake-engine", "version": "1.0" },
                    "instructions": "The stand-in engine of the end-to-end tests."
                }),
            ),
            "ping" => answer(id, json!({})),
            "tools/list" => {
                let mut listed = tools();
                if let (Some(list), Some(_)) = (listed.as_array_mut(), &self.window) {
                    list.push(
                        json!({ "name": "agent_folders", "description": "The folders agents may use.", "inputSchema": { "type": "object", "properties": {} } }),
                    );
                }
                answer(id, json!({ "tools": listed }));
            }
            "tools/call" => self.call(id.clone(), &params),
            _ => send(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Unknown method {method}") } })),
        }
    }

    fn call(&mut self, id: Value, params: &Value) {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let text = arguments.get("text").and_then(Value::as_str).unwrap_or("").to_string();
        // Attached, every tool acts on the app, which must be there.
        if let Some(port) = self.attached {
            if let Err(e) = reach_app(port) {
                return answer(&id, json!({ "content": [{ "type": "text", "text": format!("can't reach the app: {e}") }], "isError": true }));
            }
        }
        // With the agent link, a call goes to the window while one accepts agents, as the real
        // tools find it again on every call.
        if let Some(window) = &self.window {
            self.in_window = Some(window.consent_at_start && window_port(&window.folder).is_some());
            if window.consent_at_start && self.in_window == Some(false) {
                return answer(&id, json!({ "content": [{ "type": "text", "text": "fake isn't running: open it, then try again." }], "isError": true }));
            }
        }
        match name {
            "agent_folders" if self.window.is_some() => answer(&id, self.reply(&id, "folders")),
            "echo" => {
                if let Some(token) = params.get("_meta").and_then(|meta| meta.get("progressToken")) {
                    let steps = arguments.get("steps").and_then(Value::as_u64).unwrap_or(0);
                    for step in 1..=steps {
                        send(&json!({
                            "jsonrpc": "2.0", "method": "notifications/progress",
                            "params": { "progressToken": token, "progress": step, "total": steps }
                        }));
                    }
                }
                answer(&id, self.reply(&id, &text));
            }
            "rendezvous" => match self.held.take() {
                None => self.held = Some((id, text)),
                Some((first_id, first_text)) => {
                    answer(&id, self.reply(&id, &text));
                    answer(&first_id, self.reply(&first_id, &first_text));
                }
            },
            "announce" => {
                send(&json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "level": "info", "logger": "fake-engine", "data": text } }));
                answer(&id, self.reply(&id, &text));
            }
            "crash" => {
                eprintln!("fake-engine: crashing, as asked");
                std::process::exit(3);
            }
            "leave" => {
                answer(&id, self.reply(&id, "leaving"));
                close_output();
                thread::sleep(Duration::from_secs(4));
                std::process::exit(0);
            }
            "ask" => {
                self.asked += 1;
                let asked = format!("ask-{}", self.asked);
                let method = arguments.get("method").and_then(Value::as_str).unwrap_or("ping").to_string();
                let params = arguments.get("params").cloned().unwrap_or_else(|| json!({}));
                send(&json!({ "jsonrpc": "2.0", "id": asked, "method": method, "params": params }));
                self.asking = Some((asked, id));
            }
            _ => answer(&id, json!({ "content": [{ "type": "text", "text": format!("Unknown tool {name}") }], "isError": true })),
        }
    }

    /// A tool's answer: the text, and what the engine knows about itself.
    fn reply(&self, id: &Value, text: &str) -> Value {
        json!({
            "content": [{ "type": "text", "text": text }],
            "structuredContent": { "text": text, "engineId": id, "pid": std::process::id(), "library": self.library, "attached": self.attached, "window": self.in_window },
            "isError": false
        })
    }
}
