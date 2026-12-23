//! The shared server (`crafthub serve <app>`): one engine process, shared by every client session.
//!
//! It listens on 127.0.0.1:<port> and speaks newline-delimited JSON-RPC. A connection first presents
//! the hub token, then talks MCP: `initialize` is answered from the engine's own answer, requests are
//! forwarded with their ids rewritten so sessions can't collide, and answers go back to whoever asked.
//! `hub/*` methods are the hub's own (status, shutdown, closeLibrary, and workspace, which puts a
//! session back in its private workspace after a restart).
//!
//! The engine's own requests to its client go the other way: the server answers `ping` and
//! `roots/list` itself, and puts the rest (sampling, elicitation) to the session they are for, as
//! [`route`](crate::route) decides.
//!
//! Engines that work on a photo library choose it at start (`--library DIR`) and can't change it
//! afterwards, so for those the server adds library_list / library_open / library_close and restarts
//! the engine to switch.
//!
//! An engine nobody uses for a while (no session, no request) is stopped to free its memory, while
//! the server keeps its port. The next `initialize` or request starts it again, on the library it
//! had open, and waits for it.
//!
//! A session can also work apart from the others, when the person asks for it: workspace_open
//! moves it onto a private engine of its own (a [`Workspace`] besides the shared one), which other
//! sessions can join by name. Everything the session sends goes to its workspace's engine, and what
//! an engine announces reaches only its workspace's sessions. A private workspace with no session
//! for a while ends, with its engine. A live server drives one window, so it has none.

use crate::control::{self, Probe};
use crate::logger::Logger;
use crate::paths::{inside, same_path, same_place, trim_path};
use crate::route;
use crate::rpc::{self, clip, read_line};
use crate::sync::lock;

mod engine;
mod idle;
use crate::{files, orphans, proc, timefmt, token, VERSION};
use idle::*;
mod tools;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use tools::*;
mod live;
use live::*;
mod library;
mod private;
mod routing;
mod sessions;

pub struct ServerSpec {
    pub app: String,
    pub port: u16,
    /// The engine's command line, without a library.
    pub engine: Vec<String>,
    /// The folders the engine may use, as its command line gives them; empty when it may use any
    /// file. They are its answer to `roots/list`.
    pub roots: Vec<String>,
    pub library_tools: bool,
    /// The app's settings files that list its recent libraries.
    pub recent: Vec<PathBuf>,
    /// Brings the engine's program up to date (`Ok(true)` when it put a new one in place). Asked
    /// now and then; a new program is taken up when no session is connected, so an AI client is
    /// never cut off in the middle of its work.
    pub update: Option<ToolUpdate>,
    pub update_timing: UpdateTiming,
    /// How long the engine may sit with no session and no request before it is stopped; `None`
    /// keeps it running. Also how long the server waits, with nothing connected, before it exits.
    pub idle_stop: Option<Duration>,
    /// How long the engine may go without a request while sessions stay connected (an AI client
    /// keeps them open for as long as it runs) before it is stopped; `None` keeps it running.
    pub quiet_stop: Option<Duration>,
    /// For a live server: the desktop app it drives.
    pub live: Option<LiveSpec>,
    /// Environment variables for the engine, and for the desktop app a live server opens: the
    /// control token of an app that takes it so.
    pub env: Vec<(String, String)>,
    /// More for every session to know, after the engine's own instructions. Asked as each session
    /// connects, so it follows the hub's settings without a restart.
    pub note: Option<Note>,
}

pub type ToolUpdate = Arc<dyn Fn() -> Result<bool, String> + Send + Sync>;

pub type Note = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// A live server drives the desktop app, open on the person's screen, instead of a windowless
/// engine: its engine is the app's command-line tool attached to the app's control port.
///
/// The app is opened by the first work that needs it (a tool call, a read or a prompt: see
/// `is_work`), never by a session connecting nor by anything else a session asks. Until
/// then sessions are told what the engine answered the last time (kept in `cache`), or, the very
/// first time, given `app_open` alone. When the engine comes up with other tools than the ones
/// told, every session hears that the list changed. Closing the app is the person's call: the
/// engine then ends (or, for a tool that outlives its app, as FigCraft's does, is no longer asked
/// for lists), and nothing opens the app again until a request needs it.
pub struct LiveSpec {
    /// The app's id, whose windowless server is the other way to work with it.
    pub base: String,
    /// The app's name, for what sessions and the log are told.
    pub name: String,
    /// The desktop app's control port, where the engine reaches it.
    pub control: u16,
    /// How to open the desktop app with its control server on that port; empty when it wasn't found.
    pub open: Vec<String>,
    /// Where the engine's last answers to `initialize` and the list requests are kept.
    pub cache: PathBuf,
    /// How long the app may take to open its control port.
    pub open_timeout: Duration,
    /// For a tool with the agent link: the folders where the app's window says that it accepts
    /// agents (see [`crate::agent_link`]). The tool finds the window by itself; the server checks
    /// that it will before each call. `None` for a tool that attaches to the control port.
    pub window: Option<Vec<PathBuf>>,
}

impl LiveSpec {
    /// Whether the app is open as its tool needs it: its window accepts agents, or something
    /// listens on its control port.
    pub fn app_open(&self) -> bool {
        match &self.window {
            Some(dirs) => crate::agent_link::window_port(dirs).is_some(),
            None => control::port_in_use(self.control),
        }
    }
}

/// When a server looks for a newer engine program.
#[derive(Clone, Copy)]
pub struct UpdateTiming {
    /// After starting, so a server started for a session first serves it.
    pub grace: Duration,
    /// Between two looks.
    pub every: Duration,
    /// Between two looks for a moment with no session, once a newer program is waiting.
    pub idle_check: Duration,
}

impl Default for UpdateTiming {
    fn default() -> Self {
        UpdateTiming { grace: Duration::from_secs(30), every: Duration::from_secs(10 * 60), idle_check: Duration::from_secs(20) }
    }
}

/// The most a connection may send before it has presented the token.
const HELLO_LIMIT: u64 = 4096;

/// How long a session's `initialize` or request waits for an engine that is starting.
const START_TIMEOUT: Duration = Duration::from_secs(25);

/// How recently another session must have worked in a shared engine for a session starting to
/// use it to be told (see `busy_notice`), and to be shown as working in the panel.
pub const BUSY_WINDOW: Duration = Duration::from_secs(2 * 60);

/// The MCP versions a session may ask for: one older than the engine's gets its own back (they
/// are dates, so they compare as text).
const PROTOCOL_VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];

/// How many lines may wait for a session that doesn't read them before it is disconnected.
const SESSION_QUEUE: usize = 1024;

/// The file that keeps the number of the app's last private workspace, across its servers.
fn workspace_counter(app: &str) -> PathBuf {
    crate::paths::run_dir().join(format!("{app}.workspace"))
}

fn last_workspace(app: &str) -> u64 {
    std::fs::read_to_string(workspace_counter(app)).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

/// How long an engine has to answer the hub's `initialize` before it is ended as a failed start.
const ENGINE_START_DEADLINE: Duration = Duration::from_secs(60);

/// [`ENGINE_START_DEADLINE`], or the milliseconds in `CRAFTHUB_START_DEADLINE_MS` (for the tests).
fn start_deadline() -> Duration {
    std::env::var("CRAFTHUB_START_DEADLINE_MS").ok().and_then(|ms| ms.parse().ok()).map_or(ENGINE_START_DEADLINE, Duration::from_millis)
}

/// How long an engine asked to exit (its input closed) has before it is ended.
const EXIT_GRACE: Duration = Duration::from_secs(5);

/// How long engines asked to exit have when the server itself stops (turned off, restarted, a
/// signal): shorter, as someone is waiting.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// The workspace every session starts in: the engine they all share.
const SHARED: &str = "shared";

/// How long a private workspace may have no session before it ends, when engines are never stopped
/// for being idle.
const PRIVATE_IDLE: Duration = Duration::from_secs(10 * 60);

/// How many ended private workspaces are remembered, to say so when one is asked for.
const ENDED_KEPT: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EngineState {
    Starting,
    Ready,
    /// Stopped because nobody used it: the next request starts it again.
    Idle,
    Failed,
    Stopped,
}

impl EngineState {
    fn as_str(self) -> &'static str {
        match self {
            EngineState::Starting => "starting",
            EngineState::Ready => "ready",
            EngineState::Idle => "idle",
            EngineState::Failed => "failed",
            EngineState::Stopped => "stopped",
        }
    }
}

struct Engine {
    state: EngineState,
    pid: u32,
    started_at: u64,
    /// Counts engine starts, so a restart can tell the new engine from the old one.
    generation: u64,
    /// The starts that woke an engine stopped for being idle: not restarts.
    wakeups: u64,
    /// When a session last said or heard something, or left.
    last_activity: Instant,
    /// The engine's answer to `initialize`, replayed to every session.
    init: Option<Map<String, Value>>,
    last_error: String,
    stderr_tail: VecDeque<String>,
    /// The library the engine has open; `None` is an empty, temporary session.
    library: Option<String>,
}

struct Client {
    id: u64,
    /// Lines for this session, written by its own thread so a slow session can't stall the others.
    out: SyncSender<Vec<u8>>,
    /// Its connection, to end it when it stops reading.
    conn: TcpStream,
    /// It stopped reading, and was disconnected for it.
    overflowed: AtomicBool,
    name: Mutex<String>,
    initialized: AtomicBool,
    /// What the session's AI client said it can do, in its `initialize`.
    capabilities: Mutex<Map<String, Value>>,
    /// Cleared, under the lock of each workspace's `asked`, when the session goes away.
    connected: AtomicBool,
    /// The name of the workspace whose engine the session uses: [`SHARED`] until it opens a
    /// private one. Changed only with `Server::private` held.
    workspace: Mutex<String>,
    /// What the session's next tool call is told instead of being run: after the server
    /// restarted, that its workspace came back empty.
    owed: Mutex<Option<String>>,
    /// When it last asked the engine to do something (a tool call, reading a resource, a
    /// prompt); never yet, or let go with app_release, is `None`. Connecting and listing don't
    /// count: an AI client may connect to every app it knows and never use most of them.
    last_work: Mutex<Option<Instant>>,
    /// It has been told that another session is working in its workspace: only once.
    told_busy: AtomicBool,
}

impl Client {
    /// Whether its AI client can put a question to the person (MCP elicitation).
    fn can_ask_person(&self) -> bool {
        lock(&self.capabilities).contains_key("elicitation")
    }

    fn send(&self, line: &str) {
        let mut data = Vec::with_capacity(line.len() + 1);
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        // A session that has stopped reading would hold everything sent its way in memory: it is
        // disconnected instead (its bridge reconnects if its client is still there).
        if let Err(TrySendError::Full(_)) = self.out.try_send(data) {
            if !self.overflowed.swap(true, Ordering::SeqCst) {
                let _ = self.conn.shutdown(Shutdown::Both);
            }
        }
    }

    fn send_value(&self, value: &Value) {
        self.send(&value.to_string());
    }
}

struct Pending {
    client: Arc<Client>,
    orig_id: Value,
    progress_token: Option<Value>,
    /// A first page of tools, to which the hub's own tools are added.
    add_tools: bool,
}

/// A request of the engine's, put to a session.
struct Asked {
    client: Arc<Client>,
    /// The engine's id for it; the session knows it by the server's.
    engine_id: Value,
}

/// What the server and its workspaces all use.
struct Common {
    spec: ServerSpec,
    log: Logger,
    clients: Mutex<Vec<Arc<Client>>>,
    /// The ids the sessions are asked the engines' requests under, never the same in two
    /// workspaces, so a session's answer finds the one that asked.
    next_asked: AtomicU64,
    stopping: AtomicBool,
    /// A live server's: what its engine answered last time.
    cache: Mutex<Cache>,
}

/// How the notice that another session is working ends: it comes once per session, and a check of
/// the hub's own sends its call again after it.
pub const ONCE: &str = "this notice comes only once";

/// An engine, and what is under way with it: the requests sent to it and those it put to sessions.
/// The server's own is [`SHARED`]; a session can open a private one, which ends some time after
/// its last session left.
struct Workspace {
    common: Arc<Common>,
    name: String,
    /// A private workspace that has ended: its engine loop stops.
    retired: AtomicBool,
    engine: Mutex<Engine>,
    engine_changed: Condvar,
    /// The running engine, with every program it started.
    child: Mutex<Option<proc::Owned>>,
    /// Lines for the engine, written by one thread so nobody else ever blocks on its pipe.
    engine_in: Mutex<Option<Sender<Vec<u8>>>>,
    /// Why the engine was ended on purpose, to report instead of its exit code.
    exit_note: Mutex<Option<String>>,
    pending: Mutex<HashMap<u64, Pending>>,
    next_id: AtomicU64,
    /// The engine's requests waiting on a session's answer, by the id the session was given.
    asked: Mutex<HashMap<u64, Asked>>,
    switching: AtomicBool,
    /// The engine is being stopped for being idle, so its exit is not a failure.
    idling: AtomicBool,
    /// A live server's engine with the agent link was started while no window accepted agents:
    /// some tools then work without a window for their whole run, so it is started again once one
    /// does.
    without_window: AtomicBool,
    switch_gate: Mutex<()>,
    wake: Mutex<bool>,
    wake_changed: Condvar,
}

/// The sessions' side: their connections, the hub's own methods and a live server's desktop app.
struct Server {
    common: Arc<Common>,
    /// The engine every session uses unless it opened a private one.
    shared: Arc<Workspace>,
    /// The private workspaces, by name. Held while a session moves, and while one is ended.
    private: Mutex<BTreeMap<String, Arc<Workspace>>>,
    /// Private workspaces that ended, with when (seconds since the epoch), the latest last.
    ended: Mutex<VecDeque<(String, u64)>>,
    next_workspace: AtomicU64,
    /// Held while a library is opened, so two workspaces can't open the same one at once.
    library_gate: Mutex<()>,
    requests: AtomicU64,
    /// The work asked of it, minute by minute.
    activity: Mutex<Activity>,
    next_client: AtomicU64,
    /// The connections open now: sessions, and the panel or a command asking the status.
    connections: AtomicUsize,
    started_at: u64,
    /// Held while a live server opens the desktop app, so that it is opened once.
    app_gate: Mutex<()>,
    /// The server's own questions to sessions waiting on their answer, by the id they were sent under.
    own_asks: Mutex<HashMap<String, mpsc::Sender<Map<String, Value>>>>,
    next_ask: AtomicU64,
}

/// Blocks the signals that ask a server to stop, in this thread and every thread it starts after,
/// so that one thread waits for them (`Server::stop_on_signals`). Programs it starts begin with no
/// signal blocked.
#[cfg(unix)]
fn block_stop_signals() -> libc::sigset_t {
    // SAFETY: plain calls on a set of our own.
    unsafe {
        let mut signals: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut signals, signal);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &signals, std::ptr::null_mut());
        signals
    }
}

/// Runs the server until it is told to shut down. Returns the process exit code.
pub fn run(spec: ServerSpec) -> i32 {
    let log = Logger::new(&spec.app);
    // A status check elsewhere may hold the port for an instant, so a busy port gets a few tries.
    let mut listener = None;
    let mut last_error = String::new();
    for _ in 0..20 {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, spec.port)) {
            Ok(bound) => {
                listener = Some(bound);
                break;
            }
            Err(e) => {
                // Another server of this app has the port: two sessions that started together
                // started one each. That one serves them both. Waiting on for the port would take
                // it over as soon as that server stops, even when the app was turned off.
                if let Probe::Up(running) = control::status(spec.port) {
                    if running.app == spec.app {
                        log.write(&format!("Not started: the server on port {} (pid {}) already serves {}", spec.port, running.pid, spec.app));
                        return 0;
                    }
                }
                last_error = e.to_string();
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let Some(listener) = listener else {
        log.write(&format!("Cannot use port {}: {last_error}", spec.port));
        return 2;
    };
    log.write(&format!("Server {VERSION} started on 127.0.0.1:{} (pid {})", spec.port, std::process::id()));
    // Held for the thread that waits for them, before any other thread starts: they all inherit it.
    #[cfg(unix)]
    let signals = block_stop_signals();
    // What a server before this one left running, if it ended without stopping its engines.
    let left = orphans::end_left(&spec.app);
    if !left.is_empty() {
        log.write(&format!("Ended what a previous server left running: the engine process groups {left:?}"));
    }

    let cache = spec.live.as_ref().map(|live| Cache::load(&live.cache)).unwrap_or_default();
    // A live server's engine waits for a request that needs it (see `engine_loop`).
    let first_state = if spec.live.is_some() { EngineState::Idle } else { EngineState::Starting };
    let common = Arc::new(Common {
        spec,
        log,
        clients: Mutex::new(Vec::new()),
        next_asked: AtomicU64::new(first_asked_id()),
        stopping: AtomicBool::new(false),
        cache: Mutex::new(cache),
    });
    let server = Arc::new(Server {
        common: common.clone(),
        shared: Arc::new(Workspace::new(common.clone(), SHARED, first_state)),
        private: Mutex::new(BTreeMap::new()),
        ended: Mutex::new(VecDeque::new()),
        next_workspace: AtomicU64::new(last_workspace(&common.spec.app)),
        library_gate: Mutex::new(()),
        requests: AtomicU64::new(0),
        activity: Mutex::new(Activity::new()),
        next_client: AtomicU64::new(0),
        connections: AtomicUsize::new(0),
        started_at: timefmt::now_secs(),
        app_gate: Mutex::new(()),
        own_asks: Mutex::new(HashMap::new()),
        next_ask: AtomicU64::new(0),
    });

    #[cfg(unix)]
    {
        let stopper = server.clone();
        thread::spawn(move || stopper.stop_on_signals(signals));
    }
    let engine = server.shared.clone();
    thread::spawn(move || engine.engine_loop());
    if common.spec.update.is_some() {
        let updater = server.clone();
        thread::spawn(move || updater.update_loop());
    }
    let limits = IdleLimits { alone: common.spec.idle_stop, quiet: common.spec.quiet_stop };
    if limits.any() {
        let watcher = server.shared.clone();
        thread::spawn(move || watcher.idle_loop(limits));
    }
    // A server nothing uses goes, so nothing of the hub stays in the background; the next session
    // starts it again.
    if let Some(limit) = common.spec.idle_stop {
        let ender = server.clone();
        thread::spawn(move || ender.exit_loop(limit));
    }
    // A live server drives one window: it has no private workspaces to end.
    if common.spec.live.is_none() {
        let ender = server.clone();
        thread::spawn(move || ender.retire_loop());
    }
    for stream in listener.incoming() {
        // Stopping: a connection now is turned away (the bridge starts a new server), and the
        // process ends once its engines are stopped, by whoever is stopping it.
        if common.stopping.load(Ordering::Relaxed) {
            drop(stream);
            continue;
        }
        if let Ok(stream) = stream {
            let server = server.clone();
            server.connections.fetch_add(1, Ordering::SeqCst);
            thread::spawn(move || server.serve_client(stream));
        }
    }
    0
}

impl Workspace {
    // ------------------------------------------------------------ engine

    fn new(common: Arc<Common>, name: &str, first_state: EngineState) -> Workspace {
        Workspace {
            common,
            name: name.to_string(),
            retired: AtomicBool::new(false),
            engine: Mutex::new(Engine {
                state: first_state,
                pid: 0,
                started_at: 0,
                generation: 0,
                wakeups: 0,
                last_activity: Instant::now(),
                init: None,
                last_error: String::new(),
                stderr_tail: VecDeque::new(),
                library: None,
            }),
            engine_changed: Condvar::new(),
            child: Mutex::new(None),
            engine_in: Mutex::new(None),
            exit_note: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(0),
            asked: Mutex::new(HashMap::new()),
            switching: AtomicBool::new(false),
            idling: AtomicBool::new(false),
            without_window: AtomicBool::new(false),
            switch_gate: Mutex::new(()),
            wake: Mutex::new(false),
            wake_changed: Condvar::new(),
        }
    }

    fn is_private(&self) -> bool {
        self.name != SHARED
    }

    /// Writes to the server's log; a private workspace's lines start with its name.
    fn log(&self, line: &str) {
        if self.is_private() {
            self.common.log.write(&format!("[{}] {line}", self.name));
        } else {
            self.common.log.write(line);
        }
    }

    /// Whether the session uses this workspace's engine.
    fn serves(&self, client: &Client) -> bool {
        *lock(&client.workspace) == self.name
    }

    /// The initialized sessions that use this workspace's engine.
    fn members(&self) -> Vec<Arc<Client>> {
        lock(&self.common.clients).iter().filter(|c| c.initialized.load(Ordering::Relaxed) && self.serves(c)).cloned().collect()
    }

    // ------------------------------------------------------------ idle engines

    /// The server is stopping, or this private workspace has ended.
    fn ended(&self) -> bool {
        self.common.stopping.load(Ordering::Relaxed) || self.retired.load(Ordering::SeqCst)
    }

    /// The sessions that use this engine and have been initialized: connections that only ask the
    /// hub's own status (the panel, `crafthub list`) are not sessions.
    fn sessions(&self) -> usize {
        self.members().len()
    }

    /// The requests under way: the sessions' to the engine, and the engine's waiting on a
    /// session's answer (a sampling or an elicitation request can take as long as the person does).
    fn in_flight(&self) -> usize {
        let pending = lock(&self.pending).len();
        pending + lock(&self.asked).len()
    }

    /// Notes that a session said or heard something, or left: the quiet time starts again.
    fn touch(&self) {
        lock(&self.engine).last_activity = Instant::now();
    }

    /// Its engine as a running program, for the status: the memory it holds, and the programs it
    /// started (the console host Windows gives a program is no program of its).
    fn processes(&self) -> (u64, Value) {
        // The ids under the lock, what they are after it: asking the system takes a moment.
        let Some((pid, started)) = lock(&self.child).as_ref().map(|engine| (engine.id(), engine.started())) else {
            return (0, json!([]));
        };
        let memory = proc::running(pid).map_or(0, |engine| engine.memory);
        let programs: Vec<Value> = started
            .into_iter()
            .filter_map(proc::running)
            .filter(|program| !program.name.eq_ignore_ascii_case("conhost.exe"))
            .map(|program| json!({ "pid": program.pid, "name": program.name, "memory": program.memory, "startedAt": program.started_at }))
            .collect();
        (memory, Value::Array(programs))
    }

    /// The sessions using its engine, for the status: each one's client, whether it has a request
    /// under way in it, and how long since it last asked for work.
    fn chats(&self) -> Value {
        let busy: std::collections::HashSet<u64> = lock(&self.pending).values().map(|pending| pending.client.id).collect();
        let chats: Vec<Value> = self
            .members()
            .iter()
            .map(|c| {
                // How long since it last asked the engine for something: none, never (or it let go).
                let idle_for = lock(&c.last_work).map(|at| at.elapsed().as_secs());
                json!({ "client": lock(&c.name).clone(), "working": busy.contains(&c.id), "idleFor": idle_for })
            })
            .collect();
        Value::Array(chats)
    }

    /// What the status and workspace_list say about it.
    fn summary(&self) -> Value {
        let sessions = self.sessions();
        let engine = lock(&self.engine);
        json!({ "name": self.name, "state": engine.state.as_str(), "pid": engine.pid, "startedAt": engine.started_at, "sessions": sessions, "library": engine.library })
    }

    /// The other sessions using this engine that are working in it: with a request under way, or
    /// one sent within `within` (`None`: any time since they connected). Their client names.
    fn others_working(&self, client: &Client, within: Option<Duration>) -> Vec<String> {
        let busy: std::collections::HashSet<u64> = lock(&self.pending).values().map(|pending| pending.client.id).collect();
        self.members()
            .into_iter()
            .filter(|other| other.id != client.id)
            .filter(|other| busy.contains(&other.id) || lock(&other.last_work).is_some_and(|at| within.is_none_or(|within| at.elapsed() < within)))
            .map(|other| lock(&other.name).split_whitespace().next().unwrap_or("another client").to_string())
            .collect()
    }

    // ------------------------------------------------------------ live servers

    // ------------------------------------------------------------ libraries
}

impl Common {
    /// How long a private workspace may have no session before it ends: as long as an engine may
    /// sit idle, or [`PRIVATE_IDLE`] when engines are never stopped.
    fn private_idle(&self) -> Duration {
        self.spec.idle_stop.unwrap_or(PRIVATE_IDLE)
    }
}

impl Server {
    // ------------------------------------------------------------ sessions

    /// Stops every engine for good, with everything each started: asked to exit (their input
    /// closed), then ended after `grace`. The server is stopping.
    fn stop_engines(&self, grace: Duration) {
        self.common.stopping.store(true, Ordering::Relaxed);
        let workspaces = self.workspaces();
        for workspace in &workspaces {
            lock(&workspace.engine).state = EngineState::Stopped;
            *lock(&workspace.engine_in) = None;
            workspace.engine_changed.notify_all();
        }
        let deadline = Instant::now() + grace;
        while workspaces.iter().any(|workspace| lock(&workspace.child).is_some()) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        for workspace in &workspaces {
            workspace.kill_engine();
        }
        // Until each tree has ended: an engine loop may be ending one right now.
        let deadline = Instant::now() + Duration::from_secs(2);
        while workspaces.iter().any(|workspace| lock(&workspace.child).is_some()) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits for SIGTERM, SIGINT or SIGHUP (the system logging out, `kill`, a terminal closing),
    /// then stops the engines and ends the server, so none of them is left running.
    #[cfg(unix)]
    fn stop_on_signals(self: Arc<Self>, signals: libc::sigset_t) {
        let mut signal = 0;
        // SAFETY: waits on a set blocked in every thread of the server.
        unsafe {
            libc::sigwait(&signals, &mut signal);
        }
        self.common.log.write(&format!("Signal {signal}: stopping the engines, then the server"));
        self.stop_engines(SHUTDOWN_GRACE);
        std::process::exit(0);
    }

    /// The shared workspace, then the private ones.
    fn workspaces(&self) -> Vec<Arc<Workspace>> {
        let mut all = vec![self.shared.clone()];
        all.extend(lock(&self.private).values().cloned());
        all
    }

    /// The workspace whose engine the session uses.
    fn workspace_of(&self, client: &Client) -> Arc<Workspace> {
        let private = lock(&self.private);
        let name = lock(&client.workspace);
        if *name == SHARED {
            return self.shared.clone();
        }
        // A private workspace ends only once no session uses it, so the session's is there; if it
        // ever isn't, the shared engine is better than none, and the log says so.
        private.get(name.as_str()).cloned().unwrap_or_else(|| {
            self.common.log.write(&format!("Session {}'s workspace {name} is gone: its requests go to the shared engine", client.id));
            self.shared.clone()
        })
    }

    /// Ends the server once nothing has used it for `limit`: no connection at all, no private
    /// workspace, nothing in flight, and the engine untouched for that long. Its engine is stopped
    /// first, with what it started.
    fn exit_loop(self: Arc<Self>, limit: Duration) {
        let tick = idle_tick(limit);
        while !self.common.stopping.load(Ordering::Relaxed) {
            thread::sleep(tick);
            if self.unused_for(limit) {
                self.common.log.write(&format!("Nothing has used this server for {}: it stops. The next AI session starts it again.", timefmt::span(limit)));
                self.stop_engines(SHUTDOWN_GRACE);
                std::process::exit(0);
            }
        }
    }

    fn unused_for(&self, limit: Duration) -> bool {
        if self.connections.load(Ordering::SeqCst) > 0 || !lock(&self.private).is_empty() {
            return false;
        }
        let shared = &self.shared;
        if shared.in_flight() > 0 || shared.switching.load(Ordering::Relaxed) {
            return false;
        }
        let engine = lock(&shared.engine);
        engine.state != EngineState::Starting && engine.last_activity.elapsed() >= limit
    }

    // ------------------------------------------------------------ live servers

    // ------------------------------------------------------------ updates

    /// Keeps the engine's program up to date: fetches a newer one in the background while the engine
    /// keeps running, then restarts the engine on it once no session is connected. The engine keeps
    /// the library it had open.
    fn update_loop(self: Arc<Self>) {
        let Some(update) = self.common.spec.update.clone() else { return };
        let timing = self.common.spec.update_timing;
        thread::sleep(timing.grace);
        let mut waiting = false;
        while !self.common.stopping.load(Ordering::Relaxed) {
            if !waiting {
                match update() {
                    Ok(true) => {
                        self.common.log.write("A newer version of the engine's program was installed; the engine restarts on it once no session is connected");
                        waiting = true;
                    }
                    Ok(false) => {}
                    Err(why) => self.common.log.write(&format!("Could not update the engine's program (the current one keeps working): {why}")),
                }
            }
            if waiting {
                let busy = self.shared.in_flight() > 0 || self.shared.switching.load(Ordering::Relaxed);
                if self.shared.sessions() == 0 && !busy {
                    let _one_at_a_time = lock(&self.shared.switch_gate);
                    if lock(&self.shared.engine).state == EngineState::Idle {
                        // Nothing to restart: whatever starts it next starts the updated program.
                        self.common.log.write("The engine is stopped while idle: the next request starts it on the updated program");
                    } else {
                        self.common.log.write("Restarting the engine on the updated program");
                        match self.shared.restart_engine() {
                            Ok(()) => self.common.log.write("The engine runs the updated program"),
                            Err(why) => self.common.log.write(&format!("The engine did not restart on the updated program: {why}")),
                        }
                    }
                    waiting = false;
                }
            }
            thread::sleep(if waiting { timing.idle_check } else { timing.every });
        }
    }
}

/// Where the ids the sessions are asked under start: somewhere new each time the server starts, so
/// an answer a session gives to a request of the server before (its bridge reconnects to the new
/// one by itself) can't pass for the answer to another request. Below 2^53, so a JavaScript client
/// reads every id exactly.
fn first_asked_id() -> u64 {
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_err() {
        bytes = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos().to_le_bytes();
    }
    u64::from(u32::from_le_bytes(bytes)) << 20
}

/// Takes one off a count when it goes.
struct Counted<'a>(&'a AtomicUsize);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
