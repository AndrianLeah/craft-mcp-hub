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
use crate::route;
use crate::rpc::{self, clip, read_line};
use crate::{files, orphans, proc, timefmt, token, VERSION};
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
/// The app is opened by the first request that needs it, never by a session connecting. Until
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
}

/// The requests a live server answers from what the engine said last time while the app is closed,
/// with what to answer when it never said anything: the client capability that announces their
/// changes, and the empty list.
const LISTS: [(&str, &str, &str); 4] = [
    ("tools/list", "tools", "tools"),
    ("prompts/list", "prompts", "prompts"),
    ("resources/list", "resources", "resources"),
    ("resources/templates/list", "resources", "resourceTemplates"),
];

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
/// use it to be told (see `busy_notice`).
const BUSY_WINDOW: Duration = Duration::from_secs(2 * 60);

/// The MCP versions a session may ask for: one older than the engine's gets its own back (they
/// are dates, so they compare as text).
const PROTOCOL_VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];

/// How many lines may wait for a session that doesn't read them before it is disconnected.
const SESSION_QUEUE: usize = 1024;

/// The file that keeps the number of the app's last private workspace, across its servers.
fn workspace_counter(app: &str) -> PathBuf {
    crate::paths::hub_home().join("run").join(format!("{app}.workspace"))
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

/// What every session of a windowless server is told, after the engine's own instructions.
const SHARED_INSTRUCTIONS: &str = "Shared hub server: this app's engine is shared by every AI session on this computer, with its open documents, \
selection and undo history. If a call answers that another session is working in the app, ask the user whether to wait until it has finished \
or to work apart on a private engine of your own (workspace_open), as they prefer. When you have finished working with the app in this chat, \
save what you made, then call app_release: unless another session has used it recently, the engine stops at once, freeing its memory and \
letting the app be updated, instead of after the idle wait.";

const LIBRARY_INSTRUCTIONS: &str =
    "This engine starts with no library open (an empty, temporary session) so the desktop app stays free to open its libraries. \
To work on the user's photos call library_list to see their libraries, then library_open with the one they mean; \
library_close releases it. Opening another library restarts the engine for every session that uses it.";

/// The requests a live server never opens the desktop app for: they only ask what there is.
fn lists_only(method: &str) -> bool {
    LISTS.iter().any(|(list, _, _)| *list == method) || matches!(method, "logging/setLevel" | "completion/complete")
}

/// Whether a desktop app is closed, asked as its tool has just ended: an app that is closing may
/// let its tool go a moment before its control port.
fn app_closed(control: u16) -> bool {
    for _ in 0..4 {
        if !control::port_in_use(control) {
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

/// What every session of a live server is told, after the engine's own instructions.
fn live_instructions(live: &LiveSpec) -> String {
    format!(
        "Live hub server: these tools drive {name} open on the user's screen, so the user watches each change and can correct it by hand. \
         The first tool call that needs the app opens it (app_open opens it at once); it stays open, and closing it is the user's call. \
         Documents made through the windowless `{base}` server are not in this app: to bring one here, save it to a file there, then \
         open that file with this server's tools. Use this server when the user wants to see or check the work in the app. \
         If a call answers that another session is working in the app, ask the user whether to wait until it has finished. When you \
         have finished working in the app, call app_release: this server lets go of it, and the app stays open with its documents.",
        name = live.name,
        base = live.base
    )
}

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

/// What a live server's engine answered last time, kept on disk.
#[derive(Default)]
struct Cache {
    init: Option<Map<String, Value>>,
    /// The answers to the requests in [`LISTS`], by method.
    lists: Map<String, Value>,
}

impl Cache {
    fn load(file: &Path) -> Cache {
        let saved = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or_default();
        Cache {
            init: saved.get("initialize").and_then(Value::as_object).cloned(),
            lists: saved.get("lists").and_then(Value::as_object).cloned().unwrap_or_default(),
        }
    }

    fn save(&self, file: &Path) -> std::io::Result<()> {
        let saved = json!({ "initialize": self.init, "lists": self.lists });
        crate::files::write_atomic(file, serde_json::to_string_pretty(&saved).unwrap_or_default().as_bytes())
    }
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
}

/// The work asked of a server minute by minute, for the last hour: what the panel's graphs show.
struct Activity {
    since: Instant,
    /// The minute (counted from `since`) the last count went into.
    minute: u64,
    counts: [u32; ACTIVITY_MINUTES],
}

const ACTIVITY_MINUTES: usize = 60;

impl Activity {
    fn new() -> Activity {
        Activity { since: Instant::now(), minute: 0, counts: [0; ACTIVITY_MINUTES] }
    }

    /// Moves on to the minute it is now, emptying the minutes that went by without work.
    fn catch_up(&mut self, now: Instant) {
        let minute = now.saturating_duration_since(self.since).as_secs() / 60;
        let passed = minute.saturating_sub(self.minute).min(ACTIVITY_MINUTES as u64);
        for step in 1..=passed {
            self.counts[((self.minute + step) % ACTIVITY_MINUTES as u64) as usize] = 0;
        }
        self.minute = self.minute.max(minute);
    }

    fn record(&mut self, now: Instant) {
        self.catch_up(now);
        let slot = (self.minute % ACTIVITY_MINUTES as u64) as usize;
        self.counts[slot] = self.counts[slot].saturating_add(1);
    }

    /// The counts of the last hour, the oldest first and this minute last.
    fn last_hour(&mut self, now: Instant) -> Vec<u32> {
        self.catch_up(now);
        (1..=ACTIVITY_MINUTES as u64).map(|back| self.counts[((self.minute + back) % ACTIVITY_MINUTES as u64) as usize]).collect()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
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

    fn engine_command(&self) -> Vec<String> {
        let mut command = self.common.spec.engine.clone();
        if let Some(library) = &lock(&self.engine).library {
            command.push("--library".to_string());
            command.push(library.clone());
        }
        command
    }

    /// Keeps an engine running: restarts it when it exits, backing off while it keeps failing. One
    /// stopped for being idle waits, without counting as a failure, until something wakes it.
    fn engine_loop(self: Arc<Self>) {
        let mut failures: u32 = 0;
        // A live server's engine needs the desktop app, which may well be closed: it waits for a
        // request instead of starting with the server.
        if let Some(live) = &self.common.spec.live {
            self.rest_until_woken("", &format!("The engine starts when a request needs it, opening {} if it isn't open.", live.name));
        }
        while !self.ended() {
            // Any start satisfies a library change asked for before it.
            self.switching.store(false, Ordering::SeqCst);
            let began = Instant::now();
            let ended = self.run_engine();
            if self.ended() {
                break;
            }
            if self.switching.load(Ordering::Relaxed) {
                self.fail("Library change: restarting the engine", EngineState::Starting);
                failures = 0;
                continue;
            }
            if self.idling.swap(false, Ordering::SeqCst) {
                failures = 0;
                self.rest_until_woken(
                    "The engine was stopped for being idle as this request reached it: send it again",
                    "Engine stopped. It starts again on the next request.",
                );
                continue;
            }
            // A live server's engine ends when the desktop app is closed. That is the person's
            // call, not a failure: the app isn't opened again until a request needs it.
            if let Some(live) = self.common.spec.live.as_ref().filter(|live| app_closed(live.control)) {
                failures = 0;
                lock(&self.engine).last_error = ended.clone();
                self.log(&ended);
                self.rest_until_woken(
                    &format!("{} was closed as this request reached it: send it again to open it", live.name),
                    &format!("{} is not open: the engine waits for a request that needs it.", live.name),
                );
                continue;
            }
            self.fail(&ended, EngineState::Failed);
            failures = if began.elapsed() > Duration::from_secs(60) { 0 } else { failures + 1 };
            // A library change cuts the wait short.
            let pause = Duration::from_secs((1u64 << failures.min(5)).min(30));
            let woken = lock(&self.wake);
            let (mut woken, _) = self.wake_changed.wait_timeout_while(woken, pause, |woken| !*woken).unwrap_or_else(|p| p.into_inner());
            *woken = false;
        }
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

    /// Stops the engine once nobody has used it for long enough (see [`IdleLimits`]).
    fn idle_loop(self: Arc<Self>, limits: IdleLimits) {
        let tick = idle_tick(limits.shortest());
        while !self.ended() {
            let pause = match self.idle_now(limits).0 {
                Idle::InUse => tick,
                Idle::NotYet(left) => left.min(tick),
                Idle::Stop => {
                    self.stop_idle_engine(limits);
                    tick
                }
            };
            thread::sleep(pause.max(Duration::from_millis(10)));
        }
    }

    /// Whether to stop the engine now, with the limit that applies and the sessions connected.
    fn idle_now(&self, limits: IdleLimits) -> (Idle, Option<Duration>, Vec<Arc<Client>>) {
        let members = self.members();
        let in_flight = self.in_flight();
        // A private workspace nobody is in ends instead (`Server::retire_loop`).
        if self.is_private() && members.is_empty() {
            return (Idle::InUse, None, members);
        }
        let limit = if members.is_empty() { limits.alone } else { limits.quiet };
        let switching = self.switching.load(Ordering::Relaxed);
        let engine = lock(&self.engine);
        (idle_decision(limit, engine.state, in_flight, switching, engine.last_activity.elapsed()), limit, members)
    }

    /// Asks the engine to exit, the way an MCP client does (by closing its input), and ends it if
    /// it doesn't, with what it started. The engine loop then waits for a request to start it
    /// again. Sessions still connected are told on their next tool call.
    fn stop_idle_engine(&self, limits: IdleLimits) {
        // Not while a library change or an update restarts it.
        let _one_at_a_time = lock(&self.switch_gate);
        // Decided again: a session may have arrived meanwhile.
        let (decision, limit, members) = self.idle_now(limits);
        let (Idle::Stop, Some(limit)) = (decision, limit) else { return };
        let Some(generation) = self.begin_stop() else { return };
        let span = timefmt::span(limit);
        if members.is_empty() {
            self.log(&format!("No session for {span}: stopping the engine to free its memory. The next request starts it again."));
        } else if let Some(live) = &self.common.spec.live {
            // Its documents are in the open app, which stays: the sessions have nothing to be told.
            self.log(&format!(
                "No request for {span} from the {} session(s) connected: detaching from {}, which stays open. The next request attaches again.",
                members.len(),
                live.name
            ));
        } else {
            self.log(&format!(
                "No request for {span} from the {} session(s) connected: stopping the engine to free its memory and let the app be updated. The next request starts it again.",
                members.len()
            ));
            let app = &self.common.spec.app;
            for member in members {
                *lock(&member.owed) = Some(format!(
                    "The {app} engine was stopped after {span} with no request, to free its memory and let the app be updated: documents that were open in it are gone. Send the call again to start a new one."
                ));
            }
        }
        self.finish_stop(generation);
    }

    /// After the engine was stopped for being idle (or, for a live server, ended with the desktop
    /// app): waits until a request (or a library change) wakes it. `dropped` is what requests that
    /// reached it as it ended are told, `note` what the log says.
    fn rest_until_woken(&self, dropped: &str, note: &str) {
        {
            let mut engine = lock(&self.engine);
            engine.state = EngineState::Idle;
            engine.pid = 0;
            engine.init = None;
        }
        *lock(&self.engine_in) = None;
        self.engine_changed.notify_all();
        // Requests that reached it while it was exiting; there should be none.
        self.drop_pending(dropped);
        self.log(note);

        let woken = lock(&self.wake);
        let mut woken =
            self.wake_changed.wait_while(woken, |woken| !*woken && !self.common.stopping.load(Ordering::Relaxed)).unwrap_or_else(|p| p.into_inner());
        *woken = false;
        drop(woken);
        let first = {
            let mut engine = lock(&self.engine);
            engine.wakeups += 1;
            engine.generation == 0
        };
        self.log(if first { "Starting the engine" } else { "Starting the engine again" });
    }

    /// Waits until the engine is ready, waking it when it was stopped for being idle. Gives up after
    /// `timeout`, and at once when the engine has failed. Returns it held, ready.
    fn wait_ready(&self, timeout: Duration) -> Result<MutexGuard<'_, Engine>, String> {
        let deadline = Instant::now() + timeout;
        let mut engine = lock(&self.engine);
        // The start this wait asked for, by the engine's count of starts when it asked.
        let mut woken_at: Option<u64> = None;
        loop {
            match engine.state {
                EngineState::Ready => {
                    // Counted from now, not from before a cold start: the caller is about to use it.
                    engine.last_activity = Instant::now();
                    return Ok(engine);
                }
                EngineState::Failed | EngineState::Stopped => return Err(self.not_ready(&engine.last_error)),
                // A live server's engine that came back to rest has ended with the desktop app:
                // starting it again would only end it again.
                EngineState::Idle if self.common.spec.live.is_some() && woken_at.is_some_and(|asked| engine.generation > asked) => {
                    return Err(self.not_ready(&engine.last_error));
                }
                EngineState::Idle if self.common.spec.live.is_some() && woken_at.is_some() => {}
                EngineState::Idle => {
                    *lock(&self.wake) = true;
                    self.wake_changed.notify_all();
                    woken_at = Some(engine.generation);
                }
                EngineState::Starting => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(self.not_ready(&engine.last_error));
            }
            let wait = (deadline - now).min(Duration::from_millis(200));
            engine = self.engine_changed.wait_timeout(engine, wait).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    /// Starts the engine and relays what it says until it exits. Returns why it ended.
    fn run_engine(self: &Arc<Self>) -> String {
        let command_line = self.engine_command();
        {
            let mut engine = lock(&self.engine);
            engine.state = EngineState::Starting;
            engine.started_at = timefmt::now_secs();
            engine.generation += 1;
            engine.init = None;
            engine.stderr_tail.clear();
            // This start answers every wake asked for before it.
            *lock(&self.wake) = false;
            self.idling.store(false, Ordering::SeqCst);
        }
        *lock(&self.exit_note) = None;
        self.engine_changed.notify_all();

        let Some((program, args)) = command_line.split_first() else { return "No engine command".to_string() };
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command.envs(self.common.spec.env.iter().map(|(name, value)| (name, value)));
        if let Some(dir) = Path::new(program).parent().filter(|d| d.is_dir()) {
            command.current_dir(dir);
        }
        let mut child = match proc::Owned::spawn(proc::quiet(&mut command)) {
            Ok(child) => child,
            Err(e) => return format!("Could not start the engine {program}: {e}"),
        };
        let pid = child.id();
        if !child.contained() {
            self.log("The engine could not be put in a job of its own: programs it starts may outlive it");
        }
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.child.stdin.take(), child.child.stdout.take(), child.child.stderr.take()) else {
            child.finish(Duration::ZERO);
            return "Could not open the engine's pipes".to_string();
        };
        // So that the next server ends it if this one dies without doing so (Unix).
        orphans::note(&self.common.spec.app, pid, program);
        lock(&self.engine).pid = pid;
        self.log(&format!("Engine started (pid {pid}): {}", proc::display_command(&command_line)));
        *lock(&self.child) = Some(child);
        // A library change, or the end of a private workspace, that came while this engine was
        // being started found nothing to end: the engine was started for an older state of things,
        // so it goes at once and the engine loop starts the right one (or stops).
        if self.switching.load(Ordering::SeqCst) || self.ended() {
            self.kill_engine();
        }
        let watched = self.clone();
        thread::spawn(move || watched.watch_exit(pid));
        let generation = lock(&self.engine).generation;
        let watched = self.clone();
        thread::spawn(move || watched.watch_start(generation, start_deadline()));

        let (to_engine, lines) = mpsc::channel::<Vec<u8>>();
        *lock(&self.engine_in) = Some(to_engine);
        thread::spawn(move || {
            for line in lines {
                if stdin.write_all(&line).is_err() {
                    break;
                }
            }
        });

        let shared = self.clone();
        thread::spawn(move || {
            let mut stderr = BufReader::new(stderr);
            while let Some(line) = read_line(&mut stderr) {
                if line.trim().is_empty() {
                    continue;
                }
                shared.log(&format!("[engine] {}", clip(&line, 2000)));
                let mut engine = lock(&shared.engine);
                engine.stderr_tail.push_back(clip(&line, 500));
                while engine.stderr_tail.len() > 20 {
                    engine.stderr_tail.pop_front();
                }
            }
        });

        self.send_to_engine(
            &json!({
                "jsonrpc": "2.0", "id": "hub-init", "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": route::hub_capabilities(),
                    "clientInfo": { "name": "craft-mcp-hub", "version": VERSION }
                }
            })
            .to_string(),
        );

        let mut stdout = BufReader::new(stdout);
        while let Some(line) = read_line(&mut stdout) {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&line) {
                Ok(Value::Object(message)) => self.handle_engine_message(message, &line),
                _ => self.log(&format!("Not JSON from the engine: {}", clip(&line, 300))),
            }
        }

        // The engine closed its output: it has exited, or is about to.
        *lock(&self.engine_in) = None;
        let code = self.finish_engine(EXIT_GRACE);
        orphans::forget(&self.common.spec.app, pid);
        if let Some(note) = lock(&self.exit_note).take() {
            return note;
        }
        let tail: Vec<String> = lock(&self.engine).stderr_tail.iter().rev().take(2).rev().cloned().collect();
        let code = code.map_or("unknown".to_string(), |c| c.to_string());
        if tail.is_empty() {
            format!("The engine exited (code {code})")
        } else {
            format!("The engine exited (code {code}): {}", tail.join(" "))
        }
    }

    fn send_to_engine(&self, line: &str) -> bool {
        let mut data = Vec::with_capacity(line.len() + 1);
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        lock(&self.engine_in).as_ref().is_some_and(|to_engine| to_engine.send(data).is_ok())
    }

    /// Gives the engine `grace` to exit, then ends it if it hasn't, and in every case what it
    /// started. It stays in `child` until all of that is done, so whoever ends it meanwhile (an idle
    /// stop, a shutdown) reaches it, and `child` empty means its whole tree has ended. Returns its
    /// exit code.
    fn finish_engine(&self, grace: Duration) -> Option<i32> {
        let deadline = Instant::now() + grace;
        let code = loop {
            let exited = lock(&self.child).as_mut().map(|child| child.exited());
            match exited {
                Some(Some(code)) => break code,
                Some(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => break None,
            }
        };
        let mut guard = lock(&self.child);
        let Some(mut child) = guard.take() else { return code };
        child.end_tree();
        drop(guard);
        code.or_else(|| child.finish(Duration::ZERO))
    }

    /// Ends an engine that hasn't answered the hub's `initialize` within `deadline` (it hangs, or
    /// waits for a desktop app that doesn't answer): it is a failed start, so the usual pause and
    /// retry apply, and the idle stop and the server's exit aren't kept waiting by a start that
    /// never ends.
    fn watch_start(&self, generation: u64, deadline: Duration) {
        let until = Instant::now() + deadline;
        loop {
            {
                let engine = lock(&self.engine);
                if engine.generation != generation || engine.state != EngineState::Starting || self.ended() {
                    return;
                }
            }
            if Instant::now() >= until {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let why = format!("The engine did not get ready within {}: it was ended", timefmt::span(deadline));
        let engine = lock(&self.engine);
        if engine.generation == generation && engine.state == EngineState::Starting {
            *lock(&self.exit_note) = Some(why);
            self.kill_engine();
        }
    }

    /// Notices the engine ending even while a program it started holds its output open (on
    /// Windows a program inherits the handles of the one that started it), so that a crash isn't
    /// taken for silence: what it left running is ended, which closes its output.
    fn watch_exit(&self, pid: u32) {
        loop {
            thread::sleep(Duration::from_millis(100));
            let mut child = lock(&self.child);
            match child.as_mut() {
                Some(child) if child.id() == pid => {
                    if child.exited().is_some() {
                        child.end_tree();
                        return;
                    }
                }
                // Finished with already, or another engine by now.
                _ => return,
            }
        }
    }

    /// Ends the engine at once, with every program it started.
    fn kill_engine(&self) {
        if let Some(child) = lock(&self.child).as_mut() {
            child.end_tree();
        }
    }

    /// Records that the engine is gone and answers everyone who was waiting on it.
    fn fail(&self, why: &str, next: EngineState) {
        {
            let mut engine = lock(&self.engine);
            engine.state = next;
            engine.last_error = why.to_string();
            engine.init = None;
        }
        *lock(&self.engine_in) = None;
        self.engine_changed.notify_all();
        self.log(why);
        self.drop_pending(why);
    }

    /// Answers every request still waiting on the engine with an error, and withdraws what the
    /// engine asked the sessions.
    fn drop_pending(&self, why: &str) {
        let dropped: Vec<Pending> = lock(&self.pending).drain().map(|(_, pending)| pending).collect();
        for pending in dropped {
            pending.client.send_value(&rpc::error(&pending.orig_id, -32000, why));
        }
        // What the engine had asked the sessions is moot: nobody is left to take the answer.
        let moot: Vec<(u64, Asked)> = lock(&self.asked).drain().collect();
        for (n, asked) in moot {
            asked.client.send_value(&json!({
                "jsonrpc": "2.0", "method": "notifications/cancelled",
                "params": { "requestId": n, "reason": format!("The engine that asked stopped: {why}") }
            }));
        }
    }

    fn handle_engine_message(&self, mut message: Map<String, Value>, raw: &str) {
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        let method = message.get("method").and_then(Value::as_str).map(str::to_owned);
        match (id, method) {
            // An answer: to our own initialize, or to a session's request.
            (Some(id), None) => {
                if id == "hub-init" {
                    if let Some(error) = message.get("error") {
                        *lock(&self.exit_note) = Some(format!("The engine refused to initialize: {error}"));
                        self.kill_engine();
                        return;
                    }
                    let init = message.get("result").and_then(Value::as_object).cloned().unwrap_or_default();
                    let label = rpc::server_label(&init);
                    self.send_to_engine(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string());
                    if self.common.spec.live.is_some() {
                        self.remember_engine(&init);
                    }
                    {
                        let mut engine = lock(&self.engine);
                        engine.init = Some(init);
                        engine.state = EngineState::Ready;
                        engine.last_error.clear();
                    }
                    self.engine_changed.notify_all();
                    self.log(&format!("Engine ready: {label}"));
                    return;
                }
                if let Some(method) = id.as_str().and_then(|id| id.strip_prefix("hub-list:")) {
                    if let Some(result) = message.get("result") {
                        self.remember_list(method, result.clone());
                    }
                    return;
                }
                let Some(pending) = id.as_u64().and_then(|n| lock(&self.pending).remove(&n)) else { return };
                self.touch();
                message.insert("id".to_string(), pending.orig_id.clone());
                if pending.add_tools {
                    if let Some(tools) = message.get_mut("result").and_then(|r| r.get_mut("tools")).and_then(Value::as_array_mut) {
                        tools.extend(self.common.own_tools());
                    }
                }
                pending.client.send_value(&Value::Object(message));
            }
            // A request from the engine to its client: the server answers what it can itself, and
            // puts the rest to the session it is for.
            (Some(id), Some(method)) => match method.as_str() {
                "ping" => {
                    self.send_to_engine(&rpc::result(&id, json!({})).to_string());
                }
                "roots/list" => {
                    self.send_to_engine(&rpc::result(&id, route::roots_list(&self.common.spec.roots)).to_string());
                }
                _ => self.ask_session(id, &method, message),
            },
            (None, Some(method)) => match method.as_str() {
                "notifications/progress" => {
                    let token = message.get("params").and_then(|p| p.get("progressToken"));
                    let Some(n) = token.and_then(route::request_of_token) else { return };
                    let target = lock(&self.pending).get(&n).map(|p| (p.client.clone(), p.progress_token.clone()));
                    let Some((client, Some(original))) = target else { return };
                    if let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) {
                        params.insert("progressToken".to_string(), original);
                    }
                    client.send_value(&Value::Object(message));
                }
                // The engine gives up on a request it put to a session: that session hears of it,
                // under the id it knows the request by.
                "notifications/cancelled" => {
                    let wanted = message.get("params").and_then(|p| p.get("requestId")).cloned();
                    let found = {
                        let mut asked = lock(&self.asked);
                        let n = asked.iter().find(|(_, a)| Some(&a.engine_id) == wanted.as_ref()).map(|(n, _)| *n);
                        n.and_then(|n| asked.remove(&n).map(|a| (n, a.client)))
                    };
                    let Some((n, client)) = found else { return };
                    if let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) {
                        params.insert("requestId".to_string(), json!(n));
                    }
                    client.send_value(&Value::Object(message));
                }
                _ => {
                    for session in self.members() {
                        session.send(raw);
                    }
                }
            },
            (None, None) => {}
        }
    }

    /// Puts a request of the engine's to the session it is for, under an id of the server's, or
    /// tells the engine why it can't.
    fn ask_session(&self, engine_id: Value, method: &str, mut message: Map<String, Value>) {
        let refuse = |code: i64, why: &str| {
            self.log(&format!("{method} from the engine refused: {why}"));
            self.send_to_engine(&rpc::error(&engine_id, code, why).to_string());
        };
        let named = route::named_request(message.get("params"));
        let (client, related) = {
            let pending = lock(&self.pending);
            let in_flight: Vec<(u64, u64)> = pending.iter().map(|(n, p)| (*n, p.client.id)).collect();
            let client = route::pick_session(named, &in_flight).map(|session| pending.values().find(|p| p.client.id == session).map(|p| p.client.clone()));
            (client, named.and_then(|n| pending.get(&n)).map(|p| p.orig_id.clone()))
        };
        let client = match client {
            Ok(Some(client)) => client,
            Ok(None) => return refuse(-32000, &route::Unrouted::Finished.message()),
            Err(why) => return refuse(-32000, &why.message()),
        };
        let session = format!("session {} ({})", client.id, lock(&client.name));
        if let Some(capability) = route::needed_capability(method) {
            if !route::declares(&lock(&client.capabilities), capability) {
                return refuse(-32601, &format!("The AI client {session} this request is for did not declare {capability} when it connected"));
            }
        }
        let n = self.common.next_asked.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut asked = lock(&self.asked);
            if !client.connected.load(Ordering::Relaxed) {
                drop(asked);
                return refuse(-32000, &format!("The AI client {session} this request is for has disconnected"));
            }
            asked.insert(n, Asked { client: client.clone(), engine_id });
        }
        self.log(&format!("{method} from the engine put to {session}"));
        // The session knows the request this belongs to by its own id, not the server's.
        let meta = message.get_mut("params").and_then(|p| p.get_mut("_meta")).and_then(Value::as_object_mut);
        if let (Some(meta), Some(related)) = (meta, related) {
            if meta.contains_key("relatedRequestId") {
                meta.insert("relatedRequestId".to_string(), related);
            }
        }
        message.insert("id".to_string(), json!(n));
        client.send_value(&Value::Object(message));
    }

    /// A session's answer to a request of the engine's: back to the engine, under the engine's id.
    /// Only the session the request was put to can answer it.
    /// Returns whether the request was this engine's.
    fn answer_engine(&self, client: &Client, message: &Map<String, Value>) -> bool {
        let Some(n) = message.get("id").and_then(Value::as_u64) else { return false };
        let asked = {
            let mut asked = lock(&self.asked);
            if asked.get(&n).is_none_or(|a| a.client.id != client.id) {
                return false;
            }
            asked.remove(&n)
        };
        let Some(asked) = asked else { return false };
        let mut message = message.clone();
        message.insert("id".to_string(), asked.engine_id);
        self.send_to_engine(&Value::Object(message).to_string());
        true
    }

    /// A session gives up on a request of its own: the engine hears so, under its id for it.
    /// Returns whether the request was this engine's.
    fn cancel(&self, client: &Client, message: &Map<String, Value>) -> bool {
        let wanted = message.get("params").and_then(|p| p.get("requestId"));
        // No longer under way: an engine doesn't answer a cancelled request (and one that still
        // does is answered to nobody), so it mustn't keep the engine from its idle stop or count
        // when the engine's own requests are routed.
        let ours = {
            let mut pending = lock(&self.pending);
            let found = pending.iter().find(|(_, p)| p.client.id == client.id && Some(&p.orig_id) == wanted).map(|(n, _)| *n);
            found.filter(|n| pending.remove(n).is_some())
        };
        let Some(n) = ours else { return false };
        let mut message = message.clone();
        if let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) {
            params.insert("requestId".to_string(), json!(n));
            self.send_to_engine(&Value::Object(message).to_string());
        }
        true
    }

    /// Sends a session's request to the engine, under an id of the server's, once the engine is
    /// ready. `add_tools`: a first page of tools, to which the hub's own are added. Returns whether
    /// the engine was ready for it.
    fn forward(&self, client: &Arc<Client>, id: Value, mut message: Map<String, Value>, add_tools: bool) -> bool {
        // A request that arrives while the engine starts (or is woken from idle) waits for it.
        if let Err(why) = self.wait_ready(START_TIMEOUT) {
            client.send_value(&rpc::error(&id, -32000, &why));
            return false;
        }
        let n = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let mut pending = Pending { client: client.clone(), orig_id: id.clone(), progress_token: None, add_tools };
        if let Some(meta) = message.get_mut("params").and_then(|p| p.get_mut("_meta")).and_then(Value::as_object_mut) {
            if let Some(token) = meta.get("progressToken").cloned() {
                pending.progress_token = Some(token);
                meta.insert("progressToken".to_string(), route::progress_token(n));
            }
        }
        lock(&self.pending).insert(n, pending);
        message.insert("id".to_string(), json!(n));
        if !self.send_to_engine(&Value::Object(message).to_string()) {
            lock(&self.pending).remove(&n);
            client.send_value(&rpc::error(&id, -32000, &format!("The {} engine is not answering", self.common.spec.app)));
        }
        true
    }

    /// A session has gone: its requests are dropped, and the engine hears that the ones it put to
    /// it won't be answered.
    fn forget_session(&self, client: &Client) {
        lock(&self.pending).retain(|_, pending| pending.client.id != client.id);
        let mut unanswered = Vec::new();
        {
            let mut asked = lock(&self.asked);
            client.connected.store(false, Ordering::Relaxed);
            asked.retain(|_, a| {
                let mine = a.client.id == client.id;
                if mine {
                    unanswered.push(a.engine_id.clone());
                }
                !mine
            });
        }
        for engine_id in unanswered {
            self.send_to_engine(&rpc::error(&engine_id, -32000, "The AI client session this request was put to has disconnected").to_string());
        }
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

    /// Stops the engine now, if it is running, as an idle stop does: the next request starts it
    /// again. Returns whether it was running.
    fn stop_now(&self, why: &str) -> bool {
        let _one_at_a_time = lock(&self.switch_gate);
        let Some(generation) = self.begin_stop() else { return false };
        self.log(why);
        self.finish_stop(generation);
        true
    }

    /// Marks a ready engine as stopped: from here on a request finds it idle and wakes it, so
    /// nothing is sent to the engine that is exiting. Its generation, or `None` if it isn't ready.
    fn begin_stop(&self) -> Option<u64> {
        let generation = {
            let mut engine = lock(&self.engine);
            if engine.state != EngineState::Ready {
                return None;
            }
            engine.state = EngineState::Idle;
            engine.init = None;
            // A wake left over from earlier must not start it again.
            *lock(&self.wake) = false;
            self.idling.store(true, Ordering::SeqCst);
            engine.generation
        };
        self.engine_changed.notify_all();
        Some(generation)
    }

    /// Asks the engine to exit, the way an MCP client does (by closing its input), and ends it,
    /// with what it started, if it doesn't.
    fn finish_stop(&self, generation: u64) {
        *lock(&self.engine_in) = None;
        let deadline = Instant::now() + EXIT_GRACE;
        loop {
            // The engine loop takes the child once it has exited, and a request may already have
            // started the next engine.
            let taken = lock(&self.child).is_none();
            if taken || lock(&self.engine).generation != generation {
                return;
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // Held while ending it, so no newer engine can start in between and be ended instead.
        let engine = lock(&self.engine);
        if engine.generation == generation {
            self.log(&format!("The engine did not exit within {}: ending it", timefmt::span(EXIT_GRACE)));
            self.kill_engine();
        }
    }

    /// Whether to end this private workspace now (see [`retire_decision`]).
    fn retire_now(&self, limit: Duration) -> Idle {
        let (sessions, in_flight) = (self.sessions(), self.in_flight());
        let engine = lock(&self.engine);
        retire_decision(limit, engine.state == EngineState::Starting, sessions, in_flight, engine.last_activity.elapsed())
    }

    /// Ends a private workspace's engine for good: asks it to exit, the way an MCP client does (by
    /// closing its input), and ends it if it doesn't. The engine loop then stops.
    fn retire(&self, why: &str) {
        self.retired.store(true, Ordering::SeqCst);
        {
            let mut engine = lock(&self.engine);
            engine.state = EngineState::Stopped;
            engine.last_error = why.to_string();
            engine.init = None;
        }
        self.engine_changed.notify_all();
        // Cuts short a pause after a failed start.
        *lock(&self.wake) = true;
        self.wake_changed.notify_all();
        self.log(why);
        *lock(&self.engine_in) = None;
        let deadline = Instant::now() + EXIT_GRACE;
        while lock(&self.child).is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        if lock(&self.child).is_some() {
            self.log(&format!("The engine did not exit within {}: ending it", timefmt::span(EXIT_GRACE)));
            self.kill_engine();
        }
        self.drop_pending(why);
    }

    fn not_ready(&self, last_error: &str) -> String {
        let why = if last_error.is_empty() { "it is still starting" } else { last_error };
        format!("The {} engine is not ready: {why}", self.common.spec.app)
    }

    // ------------------------------------------------------------ live servers

    /// Starts the engine without the desktop app and waits until it is ready, or has ended for want
    /// of the app. Returns its answer to `initialize` when it got ready.
    fn start_without_app(&self) -> Option<Map<String, Value>> {
        let deadline = Instant::now() + START_TIMEOUT;
        let mut engine = lock(&self.engine);
        let mut woken_at = None;
        loop {
            match engine.state {
                EngineState::Ready => return engine.init.clone(),
                EngineState::Failed | EngineState::Stopped => return None,
                EngineState::Idle => match woken_at {
                    None => {
                        *lock(&self.wake) = true;
                        self.wake_changed.notify_all();
                        woken_at = Some(engine.generation);
                    }
                    Some(asked) if engine.generation > asked => return None,
                    Some(_) => {}
                },
                EngineState::Starting => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            engine = self.engine_changed.wait_timeout(engine, (deadline - now).min(Duration::from_millis(200))).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    /// Keeps the engine's answer to `initialize`, and asks it for its lists, to answer from while
    /// the app is closed.
    fn remember_engine(&self, init: &Map<String, Value>) {
        let declared = init.get("capabilities").and_then(Value::as_object).cloned().unwrap_or_default();
        {
            let mut cache = lock(&self.common.cache);
            cache.init = Some(init.clone());
            // A list the engine no longer has is no longer told.
            cache.lists.retain(|method, _| LISTS.iter().any(|(list, capability, _)| list == method && declared.contains_key(*capability)));
        }
        self.save_cache();
        for (method, capability, _) in LISTS {
            if declared.contains_key(capability) {
                self.send_to_engine(&json!({ "jsonrpc": "2.0", "id": format!("hub-list:{method}"), "method": method, "params": {} }).to_string());
            }
        }
    }

    /// Keeps the engine's answer to a list request. When it differs from what sessions were told,
    /// they hear that the list changed.
    fn remember_list(&self, method: &str, answer: Value) {
        let changed = {
            let mut cache = lock(&self.common.cache);
            let changed = cache.lists.get(method) != Some(&answer);
            cache.lists.insert(method.to_string(), answer);
            changed
        };
        if !changed {
            return;
        }
        self.save_cache();
        let Some((_, capability, _)) = LISTS.iter().find(|(list, _, _)| *list == method) else { return };
        // resources/list and resources/templates/list are both announced as the resources changing.
        let notification = json!({ "jsonrpc": "2.0", "method": format!("notifications/{capability}/list_changed") }).to_string();
        for session in self.members() {
            session.send(&notification);
        }
    }

    fn save_cache(&self) {
        let Some(live) = &self.common.spec.live else { return };
        if let Err(e) = lock(&self.common.cache).save(&live.cache) {
            self.log(&format!("Could not keep the engine's tools in {}: {e}", live.cache.display()));
        }
    }

    // ------------------------------------------------------------ libraries

    /// Restarts the engine on another library (`None`: no library). On failure the previous one is
    /// reopened and the reason returned.
    fn switch_library(&self, library: Option<String>) -> Result<(), String> {
        let _one_at_a_time = lock(&self.switch_gate);
        {
            // An engine stopped for being idle has nothing open: closing its library needs no start,
            // it just starts with none next time.
            let mut engine = lock(&self.engine);
            if library.is_none() && engine.state == EngineState::Idle {
                engine.library = None;
                drop(engine);
                self.log("Library closed: the engine, stopped while idle, starts with none next time");
                return Ok(());
            }
        }
        let previous = std::mem::replace(&mut lock(&self.engine).library, library.clone());
        // (`restart_engine` sets `switching` before it ends the engine; an engine started meanwhile
        // sees it and goes, see `run_engine`.)
        self.log(&format!("Opening library: {}", library.as_deref().unwrap_or("(none, temporary session)")));
        match self.restart_engine() {
            Ok(()) => Ok(()),
            Err(why) => {
                self.log(&format!("Library not opened: {why}"));
                lock(&self.engine).library = previous;
                let _ = self.restart_engine();
                Err(why)
            }
        }
    }

    fn restart_engine(&self) -> Result<(), String> {
        let before = lock(&self.engine).generation;
        self.switching.store(true, Ordering::SeqCst);
        self.kill_engine();
        *lock(&self.wake) = true;
        self.wake_changed.notify_all();

        let deadline = Instant::now() + Duration::from_secs(90);
        let mut engine = lock(&self.engine);
        loop {
            if engine.generation > before {
                match engine.state {
                    EngineState::Ready => return Ok(()),
                    EngineState::Failed => return Err(engine.last_error.clone()),
                    // A live server's engine, at rest because the desktop app is closed: the next
                    // start is the new one.
                    EngineState::Idle if self.common.spec.live.is_some() => return Ok(()),
                    _ => {}
                }
            }
            if Instant::now() >= deadline {
                return Err("the engine did not restart within 90 seconds".to_string());
            }
            engine = self.engine_changed.wait_timeout(engine, Duration::from_millis(100)).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    /// The libraries the app's settings list as recent, the open one first.
    fn known_libraries(&self) -> Vec<String> {
        let mut libraries: Vec<String> = Vec::new();
        let mut add = |path: &str| {
            let path = if path.to_ascii_lowercase().ends_with(".lccat") || path.ends_with("catalog.snap") {
                Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
            } else {
                path.to_string()
            };
            let path = trim_path(&path).to_string();
            if !path.is_empty() && !libraries.iter().any(|known| same_path(known, &path)) {
                libraries.push(path);
            }
        };
        if let Some(open) = &lock(&self.engine).library {
            add(open);
        }
        for file in &self.common.spec.recent {
            let settings = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
            let mut paths = Vec::new();
            if let Some(settings) = settings {
                collect_library_paths(&settings, &mut paths);
            }
            for path in paths {
                add(&path);
            }
        }
        libraries
    }

    /// `held_elsewhere`: the workspace that has a library open, when it is another one.
    fn call_library_tool(&self, tool: &str, arguments: &Value, held_elsewhere: &dyn Fn(&str) -> Option<String>) -> Value {
        let open = lock(&self.engine).library.clone();
        match tool {
            "library_list" => {
                let libraries: Vec<Value> = self
                    .known_libraries()
                    .iter()
                    .map(|path| {
                        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        json!({ "name": name, "path": path, "available": Path::new(path).is_dir() })
                    })
                    .collect();
                tool_result(false, &json!({ "open": open, "libraries": libraries }).to_string())
            }
            "library_close" => {
                if open.is_none() {
                    return tool_result(false, "No library was open: the engine is on an empty, temporary session.");
                }
                match self.switch_library(None) {
                    Ok(()) => tool_result(false, "Library closed: the engine is on an empty, temporary session."),
                    Err(why) => tool_result(true, &why),
                }
            }
            _ => {
                let Some(path) = arguments.get("path").and_then(Value::as_str).filter(|p| !p.is_empty()) else {
                    return tool_result(true, "path is required");
                };
                let create = arguments.get("create").and_then(Value::as_bool).unwrap_or(false);
                let mut path = PathBuf::from(path);
                if path.is_file() {
                    path.pop();
                }
                let path = trim_path(&path.to_string_lossy()).to_string();
                // An engine kept to some folders keeps its libraries there too.
                let roots = &self.common.spec.roots;
                if !roots.is_empty() && !roots.iter().any(|root| inside(&path, root)) {
                    return tool_result(
                        true,
                        &format!(
                            "{path} is outside the folders this app may use ({}). Choose a library in one of them, or let the app use that folder in the hub's panel (Change… next to its folders).",
                            roots.join(", ")
                        ),
                    );
                }
                if !create && !Path::new(&path).is_dir() {
                    return tool_result(true, &format!("This folder does not exist: {path}"));
                }
                if !create && !is_library(Path::new(&path)) {
                    return tool_result(
                        true,
                        &format!("This folder is not a library (no catalog.snap or .lccat): {path}. Pass create: true to make a new library there."),
                    );
                }
                let ready = lock(&self.engine).state == EngineState::Ready;
                if ready && open.as_deref().is_some_and(|open| same_path(open, &path)) {
                    return tool_result(false, &format!("Already open: {path}"));
                }
                // Two engines writing one catalog would spoil it.
                if let Some(holder) = held_elsewhere(&path) {
                    return tool_result(true, &library_held(&path, &holder));
                }
                match self.switch_library(Some(path.clone())) {
                    Ok(()) => tool_result(false, &format!("Library open: {path}")),
                    Err(why) => tool_result(true, &format!("Could not open {path}: {why}")),
                }
            }
        }
    }
}

impl Common {
    /// How long a private workspace may have no session before it ends: as long as an engine may
    /// sit idle, or [`PRIVATE_IDLE`] when engines are never stopped.
    fn private_idle(&self) -> Duration {
        self.spec.idle_stop.unwrap_or(PRIVATE_IDLE)
    }

    /// The tools the hub adds to the engine's: the library tools and the workspace tools, or a
    /// live server's `app_open`.
    fn own_tools(&self) -> Vec<Value> {
        let mut tools = Vec::new();
        if self.spec.library_tools {
            tools.extend(library_tool_defs());
        }
        if self.spec.live.is_none() {
            tools.extend(workspace_tool_defs(self.private_idle()));
        }
        if let Some(live) = &self.spec.live {
            tools.push(json!({
                "name": "app_open",
                "description": format!(
                    "Opens {} on the user's screen, if it isn't open, and attaches this server to it. Any other tool opens it as well; \
                     call this one to show the app before working, or when its tools aren't listed yet.",
                    live.name
                ),
                "inputSchema": { "type": "object", "properties": {} },
                "annotations": { "title": format!("Open {}", live.name), "readOnlyHint": true, "openWorldHint": false },
            }));
        }
        tools.push(release_tool_def(self.spec.live.as_ref().map(|live| live.name.as_str())));
        tools
    }
}

impl Server {
    // ------------------------------------------------------------ sessions

    fn serve_client(self: Arc<Self>, stream: TcpStream) {
        // Counted from its acceptance (in `run`) until it closes, whatever way this returns.
        let _counted = Counted(&self.connections);
        let _ = stream.set_nodelay(true);
        let Ok(read_half) = stream.try_clone() else { return };
        let mut reader = BufReader::new(read_half);

        // The first line must be the hub token: it keeps other programs (and web pages) out. The
        // wait is set on the handle that reads: on Windows a copy of a socket has a wait of its own.
        let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(5)));
        // Read with a size limit: whoever hasn't shown the token yet can't make us buffer more than this.
        let hello = read_line(&mut (&mut reader).take(HELLO_LIMIT)).and_then(|line| serde_json::from_str::<Value>(&line).ok());
        let allowed = hello.is_some_and(|h| h.get("hub") == Some(&json!("hello")) && h.get("token").and_then(Value::as_str).is_some_and(token::matches));
        if !allowed {
            let _ = (&stream).write_all(b"{\"hub\":\"denied\"}\n");
            // A client may send its next line before it reads the refusal. Arriving after the
            // connection is closed, that line is answered with a reset, and Windows then drops the
            // refusal the client hadn't read yet: the client would blame "another program". So the
            // refusal goes with the end of the stream, and what the client still sends is read and
            // dropped until it closes its side.
            let _ = stream.shutdown(Shutdown::Write);
            let _ = std::io::copy(&mut (&mut reader).take(HELLO_LIMIT), &mut std::io::sink());
            return;
        }
        // From now on the read wakes every second, to see whether the session was let go for not
        // reading: on Windows, ending the connection through another handle doesn't wake it.
        let _ = reader.get_ref().set_read_timeout(Some(SESSION_WAKE));

        let (out, lines) = mpsc::sync_channel::<Vec<u8>>(SESSION_QUEUE);
        let Ok(mut write_half) = stream.try_clone() else { return };
        // A write nobody takes ends the writer, rather than holding its thread for good.
        let _ = write_half.set_write_timeout(Some(SESSION_WRITE_LIMIT));
        let Ok(conn) = stream.try_clone() else { return };
        thread::spawn(move || {
            for line in lines {
                if write_half.write_all(&line).is_err() {
                    break;
                }
            }
        });
        let client = Arc::new(Client {
            id: self.next_client.fetch_add(1, Ordering::Relaxed) + 1,
            out,
            conn,
            overflowed: AtomicBool::new(false),
            name: Mutex::new(String::new()),
            initialized: AtomicBool::new(false),
            capabilities: Mutex::new(Map::new()),
            connected: AtomicBool::new(true),
            workspace: Mutex::new(SHARED.to_string()),
            owed: Mutex::new(None),
            last_work: Mutex::new(None),
            told_busy: AtomicBool::new(false),
        });
        lock(&self.common.clients).push(client.clone());

        while let Some(line) = session_line(&mut reader, &client) {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&line) {
                Ok(Value::Object(message)) => self.handle_client_message(&client, message),
                Ok(Value::Array(batch)) => {
                    for item in batch {
                        if let Value::Object(message) = item {
                            self.handle_client_message(&client, message);
                        }
                    }
                }
                _ => client.send_value(&rpc::error(&Value::Null, -32700, "Invalid JSON")),
            }
        }

        lock(&self.common.clients).retain(|c| c.id != client.id);
        if client.overflowed.load(Ordering::SeqCst) {
            self.common.log.write(&format!("Session {} stopped reading what it was sent: disconnected", client.id));
        }
        // Its requests may be with any engine: it may have moved while they were under way.
        for workspace in self.workspaces() {
            workspace.forget_session(&client);
        }
        let _ = stream.shutdown(Shutdown::Both);
        if client.initialized.load(Ordering::Relaxed) {
            // The quiet time of an engine left with no session starts now. (Not for a connection
            // that only asked the hub's status, as the panel does every few seconds.)
            self.workspace_of(&client).touch();
            self.common.log.write(&format!("Session {} disconnected ({})", client.id, lock(&client.name)));
        }
    }

    fn handle_client_message(self: &Arc<Self>, client: &Arc<Client>, message: Map<String, Value>) {
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        // No method: an answer to a request the engine put to this session.
        let workspace = self.workspace_of(client);
        let Some(method) = message.get("method").and_then(Value::as_str).map(str::to_owned) else {
            workspace.touch();
            // The request may be from an engine the session has since left.
            let _ = self.workspaces().iter().any(|workspace| workspace.answer_engine(client, &message));
            return;
        };
        if let Some(own) = method.strip_prefix("hub/") {
            self.handle_own(client, id, own, message.get("params"));
            return;
        }
        // Only work counts as use, for the engine's idle stop: a session connecting, its requests,
        // its answers and its cancellations; not its pings nor its other notifications, which an AI
        // client may send for as long as it runs.
        match method.as_str() {
            "initialize" => {
                workspace.touch();
                return self.initialize_client(client, id, &message);
            }
            // The engine's roots are the hub's, not any one session's.
            "notifications/initialized" | "notifications/roots/list_changed" => return,
            "notifications/cancelled" => {
                workspace.touch();
                let _ = self.workspaces().iter().any(|workspace| workspace.cancel(client, &message));
                return;
            }
            _ => {}
        }
        let Some(id) = id else {
            workspace.send_to_engine(&Value::Object(message).to_string());
            return;
        };
        if method == "ping" {
            client.send_value(&rpc::result(&id, json!({})));
            return;
        }
        workspace.touch();
        if method == "tools/call" {
            let params = message.get("params");
            let tool = params.and_then(|p| p.get("name")).and_then(Value::as_str).unwrap_or("");
            let arguments = params.and_then(|p| p.get("arguments")).cloned().unwrap_or_else(|| json!({}));
            if tool == "app_release" {
                client.send_value(&rpc::result(&id, self.call_app_release(client)));
                return;
            }
            if matches!(tool, "workspace_list" | "workspace_open" | "workspace_leave") {
                client.send_value(&rpc::result(&id, self.call_workspace_tool(client, tool, &arguments)));
                return;
            }
            if self.common.spec.library_tools && matches!(tool, "library_list" | "library_open" | "library_close") {
                client.send_value(&rpc::result(&id, self.call_library_tool(&workspace, tool, &arguments)));
                return;
            }
        }
        // The one-time notice (the engine was stopped, or came back empty after a restart) is for
        // the first call that reaches the engine; the hub's own tools don't depend on it.
        if method == "tools/call" {
            if let Some(owed) = lock(&client.owed).take() {
                client.send_value(&rpc::result(&id, tool_result(true, &owed)));
                return;
            }
            // Another session working on the same shared engine (or in the same window): this one
            // is told once, so it can ask the user whether to wait or to work apart, rather than
            // get in the other's way unknowingly. Sessions that joined a private workspace share
            // it on purpose.
            if !workspace.is_private() && !client.told_busy.load(Ordering::SeqCst) {
                let others = workspace.others_working(client, Some(BUSY_WINDOW));
                if !others.is_empty() {
                    client.told_busy.store(true, Ordering::SeqCst);
                    client.send_value(&rpc::result(&id, tool_result(true, &self.busy_notice(&others))));
                    return;
                }
            }
        }
        let first_page = message.get("params").and_then(|p| p.get("cursor")).is_none_or(Value::is_null);
        if self.common.spec.live.is_some() {
            let tool = message.get("params").and_then(|p| p.get("name")).and_then(Value::as_str);
            if method == "tools/call" && tool == Some("app_open") {
                client.send_value(&rpc::result(&id, self.call_app_open()));
                return;
            }
            // Lists never open the app: while it is closed, or the engine isn't running, they are
            // answered with what the engine said last time.
            if let Some(answer) = self.answer_without_app(&method, first_page) {
                client.send_value(&rpc::result(&id, answer));
                return;
            }
            // Anything else acts on the app: it is opened first if it isn't open.
            if !lists_only(&method) {
                if let Err(why) = self.ensure_app() {
                    client.send_value(&rpc::error(&id, -32000, &why));
                    return;
                }
            }
        }

        if matches!(method.as_str(), "tools/call" | "resources/read" | "prompts/get") {
            *lock(&client.last_work) = Some(Instant::now());
            lock(&self.activity).record(Instant::now());
        }
        // Every server adds tools of its own: the workspace or library tools, or a live server's
        // app_open.
        let add_tools = method == "tools/list" && first_page;
        if workspace.forward(client, id, message, add_tools) {
            self.requests.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn initialize_client(&self, client: &Arc<Client>, id: Option<Value>, message: &Map<String, Value>) {
        let Some(id) = id else { return };
        let params = message.get("params");
        if let Some(info) = params.and_then(|p| p.get("clientInfo")) {
            let field = |key: &str| info.get(key).and_then(Value::as_str).unwrap_or("");
            *lock(&client.name) = format!("{} {}", field("name"), field("version")).trim().to_string();
        }
        // Kept to know which of the engine's requests the session can be asked.
        *lock(&client.capabilities) = params.and_then(|p| p.get("capabilities")).and_then(Value::as_object).cloned().unwrap_or_default();
        // Wait for the engine only while it is starting (or woken from idle): when it has failed the
        // session hears at once. A live server doesn't open the desktop app for a session that
        // connects: it answers as its engine did.
        let mut reply = if self.common.spec.live.is_some() {
            self.live_init()
        } else {
            match self.shared.wait_ready(START_TIMEOUT) {
                Ok(engine) => engine.init.clone().unwrap_or_default(),
                Err(why) => {
                    self.common.log.write(&format!("Session {} refused. {why}", client.id));
                    client.send_value(&rpc::error(&id, -32000, &why));
                    return;
                }
            }
        };
        let asked = params.and_then(|p| p.get("protocolVersion")).and_then(Value::as_str);
        let offered = reply.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
        if let Some(asked) = asked.filter(|asked| PROTOCOL_VERSIONS.contains(asked) && *asked < offered) {
            reply.insert("protocolVersion".to_string(), json!(asked));
        }
        if let Some(capabilities) = reply.get_mut("capabilities").and_then(Value::as_object_mut) {
            route::keep_routable(capabilities);
            // The lists a live server answers from the last time may change once the app is open:
            // the server says so, and the session must listen.
            if self.common.spec.live.is_some() {
                for (_, capability, _) in LISTS {
                    if let Some(declared) = capabilities.get_mut(capability) {
                        if !declared.is_object() {
                            *declared = json!({});
                        }
                        declared["listChanged"] = json!(true);
                    }
                }
            }
        }
        let mut notes: Vec<String> = Vec::new();
        if self.common.spec.live.is_none() {
            notes.push(SHARED_INSTRUCTIONS.to_string());
        }
        if self.common.spec.library_tools {
            notes.push(LIBRARY_INSTRUCTIONS.to_string());
        }
        if let Some(live) = &self.common.spec.live {
            notes.push(live_instructions(live));
        }
        notes.extend(self.common.spec.note.as_ref().and_then(|note| note()));
        if !notes.is_empty() {
            let own = reply.get("instructions").and_then(Value::as_str).unwrap_or("");
            let instructions = format!("{own}\n\n{}", notes.join("\n\n")).trim().to_string();
            reply.insert("instructions".to_string(), json!(instructions));
        }
        client.send_value(&rpc::result(&id, Value::Object(reply)));
        client.initialized.store(true, Ordering::Relaxed);
        self.common.log.write(&format!("Session {} connected ({})", client.id, lock(&client.name)));
    }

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

    fn call_library_tool(&self, workspace: &Arc<Workspace>, tool: &str, arguments: &Value) -> Value {
        // One opening at a time, so two workspaces can't both find a library free and open it.
        let _one_at_a_time = (tool == "library_open").then(|| lock(&self.library_gate));
        let held_elsewhere = |path: &str| {
            self.workspaces()
                .into_iter()
                .filter(|other| other.name != workspace.name)
                .find(|other| lock(&other.engine).library.as_deref().is_some_and(|open| same_place(open, path)))
                .map(|other| other.name.clone())
        };
        workspace.call_library_tool(tool, arguments, &held_elsewhere)
    }

    fn call_workspace_tool(&self, client: &Arc<Client>, tool: &str, arguments: &Value) -> Value {
        if let Some(live) = &self.common.spec.live {
            return tool_result(
                true,
                &format!(
                    "{} (live) drives the one window on screen, so it has no private engines: use the windowless `{}` server for separate work.",
                    live.name, live.base
                ),
            );
        }
        match tool {
            "workspace_list" => {
                let current = lock(&client.workspace).clone();
                let workspaces: Vec<Value> = self.workspaces().iter().map(|workspace| workspace.summary()).collect();
                tool_result(false, &json!({ "current": current, "workspaces": workspaces }).to_string())
            }
            "workspace_leave" => self.move_to(client, &self.shared.clone()),
            _ => match arguments.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()) {
                Some(SHARED) => self.move_to(client, &self.shared.clone()),
                Some(name) => self.join_workspace(client, name),
                None => self.open_workspace(client),
            },
        }
    }

    /// Starts a private workspace and moves the session to it once its engine is ready.
    fn open_workspace(&self, client: &Arc<Client>) -> Value {
        match self.start_workspace(None, client) {
            Ok(workspace) => self.move_to(client, &workspace),
            Err(why) => {
                let current = lock(&client.workspace).clone();
                tool_result(true, &format!("The private engine did not start: {why}. This session is still on `{current}`."))
            }
        }
    }

    /// The private workspace `name`, started if it isn't open (with a new name when `None`), once
    /// its engine is ready. On failure, why its engine did not start; a workspace started for it
    /// is gone then.
    fn start_workspace(&self, name: Option<&str>, by: &Client) -> Result<Arc<Workspace>, String> {
        let (workspace, started) = {
            // Looked for and added under one lock: two sessions rejoining the same workspace after
            // a restart start it once.
            let mut private = lock(&self.private);
            match name.and_then(|name| private.get(name).cloned()) {
                Some(open) => (open, false),
                None => {
                    let name = name.map_or_else(|| self.fresh_name(&private), str::to_string);
                    let workspace = Arc::new(Workspace::new(self.common.clone(), &name, EngineState::Starting));
                    private.insert(name, workspace.clone());
                    (workspace, true)
                }
            }
        };
        if started {
            workspace.log(&format!("Private workspace opened for session {} ({})", by.id, lock(&by.name)));
            let engine = workspace.clone();
            thread::spawn(move || engine.engine_loop());
            let limits = IdleLimits { alone: None, quiet: self.common.spec.quiet_stop };
            if limits.any() {
                let watcher = workspace.clone();
                thread::spawn(move || watcher.idle_loop(limits));
            }
        }
        if workspace.wait_ready(START_TIMEOUT).is_ok() {
            return Ok(workspace);
        }
        let why = lock(&workspace.engine).last_error.clone();
        let why = if why.is_empty() { format!("it was not ready within {}", timefmt::span(START_TIMEOUT)) } else { why };
        if started {
            let mut private = lock(&self.private);
            if private.get(&workspace.name).is_some_and(|open| Arc::ptr_eq(open, &workspace)) {
                private.remove(&workspace.name);
            }
            drop(private);
            let retired = workspace.clone();
            thread::spawn(move || retired.retire("The private engine did not start: ending its workspace"));
        }
        Err(why)
    }

    /// The next name no workspace has had since the server started: after a restart, sessions put
    /// back in theirs may hold some.
    fn fresh_name(&self, private: &BTreeMap<String, Arc<Workspace>>) -> String {
        let ended = lock(&self.ended);
        loop {
            let number = self.next_workspace.fetch_add(1, Ordering::Relaxed) + 1;
            let name = format!("w{number}");
            if !private.contains_key(&name) && !ended.iter().any(|(gone, _)| *gone == name) {
                // Kept, so that after a restart a new workspace can't take the name of one a
                // session's bridge is about to put it back in.
                let _ = files::write_atomic(&workspace_counter(&self.common.spec.app), number.to_string().as_bytes());
                return name;
            }
        }
    }

    /// After the server restarted, the bridge puts its session back in the private workspace it
    /// was in, so it can't fall onto the shared engine unnoticed. The workspace starts again
    /// empty, and the session's next tool call says so. Answers with the workspace the session is
    /// in now.
    fn rejoin(&self, client: &Arc<Client>, params: Option<&Value>) -> Value {
        let name = params.and_then(|params| params.get("name")).and_then(Value::as_str).unwrap_or(SHARED);
        let ours = name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if name == SHARED || !ours || self.common.spec.live.is_some() {
            return json!({ "workspace": lock(&client.workspace).clone() });
        }
        let app = &self.common.spec.app;
        let owed = match self.start_workspace(Some(name), client) {
            Ok(workspace) => {
                self.move_to(client, &workspace);
                format!("The {app} server restarted, and workspace `{name}` came back empty: the documents open in it are gone. Send the call again to go on.")
            }
            Err(why) => format!("The {app} server restarted, and workspace `{name}` could not start again: {why}. This session is on the shared engine now."),
        };
        *lock(&client.owed) = Some(owed);
        json!({ "workspace": lock(&client.workspace).clone() })
    }

    /// Moves the session to an open private workspace, which shares its engine with the sessions
    /// already there.
    fn join_workspace(&self, client: &Arc<Client>, name: &str) -> Value {
        let found = lock(&self.private).get(name).cloned();
        if let Some(workspace) = found {
            // One still starting is joined once its engine is ready, never before: if it fails,
            // its workspace goes, and the session must not be in it.
            if let Err(why) = workspace.wait_ready(START_TIMEOUT) {
                let current = lock(&client.workspace).clone();
                return tool_result(true, &format!("Workspace `{name}` has no engine running: {why}. This session is still on `{current}`."));
            }
            return self.move_to(client, &workspace);
        }
        let ended = lock(&self.ended).iter().rev().find(|(ended, _)| ended == name).map(|(_, at)| *at);
        if let Some(at) = ended {
            return tool_result(
                true,
                &format!(
                    "Workspace `{name}` ended {} ago, {} after its last session left; its unsaved documents are gone. workspace_open without a name starts a new one.",
                    timefmt::ago(at),
                    timefmt::span(self.common.private_idle())
                ),
            );
        }
        let open: Vec<String> = self
            .workspaces()
            .iter()
            .map(|workspace| {
                let sessions = workspace.sessions();
                format!("{} ({sessions} session{})", workspace.name, if sessions == 1 { "" } else { "s" })
            })
            .collect();
        tool_result(true, &format!("There is no workspace `{name}`. Open now: {}. workspace_open without a name starts a new one.", open.join(", ")))
    }

    /// Moves the session to a workspace whose engine is running, and says what that means.
    fn move_to(&self, client: &Arc<Client>, to: &Arc<Workspace>) -> Value {
        let from = {
            // Held while it moves, so a workspace isn't ended as a session joins it.
            let private = lock(&self.private);
            if to.is_private() && !private.contains_key(&to.name) {
                drop(private);
                return self.join_workspace(client, &to.name);
            }
            let mut current = lock(&client.workspace);
            if *current == to.name {
                let text = if to.is_private() {
                    format!("This session is already in workspace `{}`.", to.name)
                } else {
                    "This session is already on the shared engine.".to_string()
                };
                return tool_result(false, &text);
            }
            let from = private.get(current.as_str()).cloned().unwrap_or_else(|| self.shared.clone());
            *current = to.name.clone();
            client.told_busy.store(false, Ordering::SeqCst);
            from
        };
        // The bridge keeps it, to put the session back in it after the server restarts.
        client.send_value(&json!({ "jsonrpc": "2.0", "method": "hub/workspace", "params": { "name": to.name } }));
        // The quiet times start again: the one the session left may now have nobody.
        from.touch();
        to.touch();
        self.common.log.write(&format!("Session {} ({}) moved from workspace {} to {}", client.id, lock(&client.name), from.name, to.name));
        let idle = timefmt::span(self.common.private_idle());
        let left = if from.is_private() {
            match from.sessions() {
                0 => format!(" Workspace `{}` has no session now: it ends in {idle}, with its unsaved documents, unless one joins it.", from.name),
                _ => format!(" Workspace `{}` goes on with its other sessions.", from.name),
            }
        } else {
            String::new()
        };
        let text = if !to.is_private() {
            format!("This session is on the shared engine now.{left}")
        } else {
            match to.sessions() {
                1 => format!(
                    "This session is in workspace `{name}` now: a private engine, apart from the other sessions. Other sessions can join it with workspace_open {{\"name\": \"{name}\"}}; workspace_leave goes back to the shared engine.{left}",
                    name = to.name
                ),
                n => format!(
                    "This session is in workspace `{}` now, with {} other session{}.{left}",
                    to.name,
                    n - 1,
                    if n == 2 { "" } else { "s" }
                ),
            }
        };
        tool_result(false, &text)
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

    /// Ends the private workspaces nobody has used for a while.
    fn retire_loop(self: Arc<Self>) {
        let limit = self.common.private_idle();
        let tick = idle_tick(limit);
        while !self.common.stopping.load(Ordering::Relaxed) {
            let private: Vec<Arc<Workspace>> = lock(&self.private).values().cloned().collect();
            for workspace in private {
                if workspace.retire_now(limit) == Idle::Stop {
                    self.retire_workspace(&workspace, limit);
                }
            }
            thread::sleep(tick);
        }
    }

    fn retire_workspace(&self, workspace: &Arc<Workspace>, limit: Duration) {
        {
            // Decided again with the workspaces held: a session may have joined meanwhile.
            let mut private = lock(&self.private);
            if workspace.retire_now(limit) != Idle::Stop {
                return;
            }
            private.remove(&workspace.name);
        }
        self.retired(workspace, format!("No session for {}: the private workspace ends, with its unsaved documents", timefmt::span(limit)));
    }

    /// Ends a private workspace nobody is in, now: its last session let it go.
    fn end_workspace_now(&self, workspace: &Arc<Workspace>) -> bool {
        {
            let mut private = lock(&self.private);
            if workspace.sessions() > 0 || !private.contains_key(&workspace.name) {
                return false;
            }
            private.remove(&workspace.name);
        }
        self.retired(workspace, "Its last session let it go: the private workspace ends".to_string());
        true
    }

    /// A private workspace taken out of the list: remembered as ended, and its engine stopped.
    fn retired(&self, workspace: &Arc<Workspace>, why: String) {
        let mut ended = lock(&self.ended);
        ended.push_back((workspace.name.clone(), timefmt::now_secs()));
        while ended.len() > ENDED_KEPT {
            ended.pop_front();
        }
        drop(ended);
        let retired = workspace.clone();
        thread::spawn(move || retired.retire(&why));
    }

    /// The app's name as sessions know it: the desktop app's for a live server.
    fn app_name(&self) -> String {
        self.common.spec.live.as_ref().map_or_else(|| self.common.spec.app.clone(), |live| live.name.clone())
    }

    /// What a session is told, once, when another is working on the same shared engine.
    fn busy_notice(&self, others: &[String]) -> String {
        let who = others.join(", ");
        let app = self.app_name();
        match &self.common.spec.live {
            Some(_) => format!(
                "Another AI session ({who}) is working in {app} right now, in the same window. Ask the user whether to wait until it has finished. \
                 Then send the call again: this notice comes only once."
            ),
            None => format!(
                "Another AI session ({who}) is working in {app} right now, and shares its open documents, selection and undo history with you. \
                 Ask the user whether to wait until it has finished, or to work apart on a private engine of your own (workspace_open). \
                 Then send the call again: this notice comes only once."
            ),
        }
    }

    /// `app_release`: the session has finished with the app. Unless another session has used it
    /// recently, its engine stops now instead of after the idle wait; a private workspace it
    /// leaves empty ends now.
    fn call_app_release(&self, client: &Arc<Client>) -> Value {
        // It no longer counts as using the app, and has nothing more to be told.
        *lock(&client.last_work) = None;
        lock(&client.owed).take();
        let workspace = self.workspace_of(client);
        let app = self.app_name();
        if workspace.is_private() {
            let name = workspace.name.clone();
            let _ = self.move_to(client, &self.shared.clone());
            let text = if self.end_workspace_now(&workspace) {
                format!("Released: workspace `{name}` has ended, with its engine. This session is back on the shared engine.")
            } else {
                format!("Released: this session left workspace `{name}`, which goes on with its other sessions. It is back on the shared engine.")
            };
            return tool_result(false, &text);
        }
        // Sessions that used it within the quiet limit are still using it; those that worked longer
        // ago would have it stopped for them by now anyway, and are told on their next call.
        let others = workspace.others_working(client, self.common.spec.quiet_stop);
        if !others.is_empty() {
            return tool_result(
                false,
                &format!("Released. {} also used {app} recently, so it keeps running for them; it stops by itself once nobody uses it.", others.join(", ")),
            );
        }
        let text = match &self.common.spec.live {
            Some(_) => format!("Released: this server has let go of {app}, which stays open with its documents. The next call attaches to it again."),
            None => format!("Released: the {app} engine has stopped, freeing its memory and letting the app be updated. The next call starts it again, without the documents that were open."),
        };
        let earlier: Vec<Arc<Client>> = workspace.members().into_iter().filter(|other| other.id != client.id && lock(&other.last_work).is_some()).collect();
        if !workspace.stop_now(&format!("Session {} released the app: stopping the engine", client.id)) {
            return tool_result(false, &format!("Released: the {app} engine wasn't running."));
        }
        if self.common.spec.live.is_none() {
            for other in earlier {
                *lock(&other.owed) = Some(format!(
                    "The {app} engine was stopped, as another session had finished with it: documents that were open in it are gone. Send the call again to start a new one."
                ));
            }
        }
        tool_result(false, &text)
    }

    fn handle_own(self: &Arc<Self>, client: &Arc<Client>, id: Option<Value>, method: &str, params: Option<&Value>) {
        let id = id.unwrap_or(Value::Null);
        match method {
            "status" => client.send_value(&rpc::result(&id, self.status())),
            "workspace" => client.send_value(&rpc::result(&id, self.rejoin(client, params))),
            // The desktop app wants the library: whichever engine has it lets it go.
            "closeLibrary" => {
                let mut outcome = Ok(());
                for workspace in self.workspaces() {
                    let open = lock(&workspace.engine).library.is_some();
                    if open {
                        outcome = outcome.and(workspace.switch_library(None));
                    }
                }
                client.send_value(&rpc::result(&id, json!({ "ok": outcome.is_ok(), "error": outcome.err() })));
            }
            "shutdown" => {
                client.send_value(&rpc::result(&id, json!({ "stopping": true })));
                self.common.log.write("Shutdown requested");
                self.stop_engines(SHUTDOWN_GRACE);
                thread::spawn(|| {
                    thread::sleep(Duration::from_millis(300));
                    std::process::exit(0);
                });
            }
            _ => client.send_value(&rpc::error(&id, -32601, &format!("Unknown hub method: {method}"))),
        }
    }

    fn status(&self) -> Value {
        let sessions: Vec<String> =
            lock(&self.common.clients).iter().filter(|c| c.initialized.load(Ordering::Relaxed)).map(|c| lock(&c.name).clone()).collect();
        let workspaces = self.workspaces();
        let pending: usize = workspaces.iter().map(|workspace| lock(&workspace.pending).len()).sum();
        // The private ones; the shared engine is the server's own, above.
        let private: Vec<Value> = workspaces
            .iter()
            .filter(|workspace| workspace.is_private())
            .map(|workspace| {
                let mut summary = workspace.summary();
                summary["chats"] = workspace.chats();
                let (memory, programs) = workspace.processes();
                summary["memory"] = json!(memory);
                summary["programs"] = programs;
                summary
            })
            .collect();
        let (engine_memory, engine_programs) = self.shared.processes();
        let memory = proc::running(std::process::id()).map_or(0, |server| server.memory);
        let engine = lock(&self.shared.engine);
        json!({
            "app": self.common.spec.app,
            "port": self.common.spec.port,
            "pid": std::process::id(),
            "memory": memory,
            "version": VERSION,
            "startedAt": self.started_at,
            "engine": {
                "state": engine.state.as_str(),
                "pid": engine.pid,
                "startedAt": engine.started_at,
                // Starting again after an idle stop is not a restart, and neither is a live server's
                // first start, which a request wakes too.
                "restarts": engine.generation.saturating_sub(engine.wakeups + u64::from(self.common.spec.live.is_none())),
                "server": engine.init.as_ref().map(rpc::server_label).unwrap_or_default(),
                "command": proc::display_command(&self.common.spec.engine),
                "idleStop": self.common.spec.idle_stop.map_or(0, |limit| limit.as_secs()),
                "quietStop": self.common.spec.quiet_stop.map_or(0, |limit| limit.as_secs()),
                "memory": engine_memory,
                "programs": engine_programs,
            },
            "library": engine.library,
            "sessions": sessions.len(),
            "sessionNames": sessions,
            "chats": self.shared.chats(),
            "requests": self.requests.load(Ordering::Relaxed),
            "activity": lock(&self.activity).last_hour(Instant::now()),
            "pending": pending,
            "lastError": engine.last_error,
            "stderrTail": engine.stderr_tail,
            "workspaces": private,
            "live": self.common.spec.live.as_ref().map(|live| json!({
                "control": live.control,
                "appOpen": control::port_in_use(live.control),
                "open": proc::display_command(&live.open),
            })),
        })
    }

    // ------------------------------------------------------------ live servers

    /// What a session is told as it connects to a live server: the engine's answer while it runs,
    /// else its answer from the last time. The very first time, the engine is started without
    /// opening the app (some tools start without it); when it can't, the session hears that the
    /// tools are listed once the app is open.
    fn live_init(&self) -> Map<String, Value> {
        if let Some(init) = lock(&self.shared.engine).init.clone() {
            return init;
        }
        if let Some(init) = lock(&self.common.cache).init.clone() {
            return init;
        }
        if let Some(init) = self.shared.start_without_app() {
            return init;
        }
        let live = self.common.spec.live.as_ref().expect("a live server");
        let instructions = format!(
            "{} is not open yet, and this is the first time this server is used, so its tools are not known yet: \
             call app_open to open it. Its tools are then listed.",
            live.name
        );
        let init = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": { "tools": { "listChanged": true } },
            "serverInfo": { "name": self.common.spec.app, "version": VERSION },
            "instructions": instructions,
        });
        init.as_object().cloned().unwrap_or_default()
    }

    /// The answer to a list request while the app is closed or the engine isn't running, from what
    /// the engine said last time, or an empty list. `None` for any other request, and while the
    /// engine runs attached to the open app. (Some tools keep running when their app is closed.)
    fn answer_without_app(&self, method: &str, first_page: bool) -> Option<Value> {
        let live = self.common.spec.live.as_ref()?;
        if lock(&self.shared.engine).state == EngineState::Ready && control::port_in_use(live.control) {
            return None;
        }
        let answer = match method {
            "logging/setLevel" => json!({}),
            "completion/complete" => json!({ "completion": { "values": [] } }),
            _ => {
                let (_, _, field) = LISTS.iter().find(|(list, _, _)| *list == method).filter(|_| first_page)?;
                let empty = || Value::Object(Map::from_iter([(field.to_string(), json!([]))]));
                let mut answer = lock(&self.common.cache).lists.get(method).cloned().unwrap_or_else(empty);
                if let Some(list) = answer.as_object_mut() {
                    // A later page can't be had without the engine.
                    list.remove("nextCursor");
                }
                if method == "tools/list" {
                    if let Some(tools) = answer.get_mut("tools").and_then(Value::as_array_mut) {
                        tools.extend(self.common.own_tools());
                    }
                }
                answer
            }
        };
        Some(answer)
    }

    /// Opens the desktop app unless it is open (something listens on its control port), and waits
    /// for its control port. Returns whether it was opened now.
    fn ensure_app(&self) -> Result<bool, String> {
        let live = self.common.spec.live.as_ref().expect("a live server");
        let _one_at_a_time = lock(&self.app_gate);
        if control::port_in_use(live.control) {
            return Ok(false);
        }
        let Some((program, args)) = live.open.split_first() else {
            return Err(format!(
                "{name} is not open, and the hub can't open it: its desktop app was not found. Open it with `--control {port}`, \
                 or tell the hub where it is: crafthub add {base} --app <path>.",
                name = live.name,
                port = live.control,
                base = live.base
            ));
        };
        self.common.log.write(&format!("Opening {}: {}", live.name, proc::display_command(&live.open)));
        proc::open_app(Path::new(program), args, &self.common.spec.env).map_err(|e| format!("Could not open {}: {e}", live.name))?;
        let deadline = Instant::now() + live.open_timeout;
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(250));
            if control::port_in_use(live.control) {
                self.common.log.write(&format!("{} is open, with its control server on port {}", live.name, live.control));
                return Ok(true);
            }
        }
        let file_name = Path::new(program).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let hint = if proc::is_running(&file_name) {
            format!(
                " It is running, so it was probably open already, without its control server: close it, and the next request opens it again with `--control {}`.",
                live.control
            )
        } else {
            String::new()
        };
        let why = format!("{} did not open its control port {} within {} s.{hint}", live.name, live.control, live.open_timeout.as_secs());
        self.common.log.write(&why);
        Err(why)
    }

    /// `app_open`: opens the desktop app and attaches the engine to it.
    fn call_app_open(&self) -> Value {
        let live = self.common.spec.live.as_ref().expect("a live server");
        let opened = match self.ensure_app() {
            Ok(opened) => opened,
            Err(why) => return tool_result(true, &why),
        };
        match self.shared.wait_ready(START_TIMEOUT) {
            Ok(_) => {
                let how = if opened { "is open now" } else { "was open already" };
                tool_result(
                    false,
                    &format!(
                        "{} {how}, and this server is attached to it (control port {}): its tools act on the window the user sees.",
                        live.name, live.control
                    ),
                )
            }
            Err(why) => tool_result(true, &why),
        }
    }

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

/// How long an engine may go unused before its server stops it: with no session connected
/// (`alone`), and with sessions connected that send no request (`quiet`). `None`: never.
#[derive(Clone, Copy, Debug)]
struct IdleLimits {
    alone: Option<Duration>,
    quiet: Option<Duration>,
}

impl IdleLimits {
    fn any(self) -> bool {
        self.alone.is_some() || self.quiet.is_some()
    }

    fn shortest(self) -> Duration {
        [self.alone, self.quiet].into_iter().flatten().min().unwrap_or(Duration::from_secs(60))
    }
}

/// Takes one off a count when it goes.
struct Counted<'a>(&'a AtomicUsize);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What to do about an engine nobody may be using.
#[derive(Debug, PartialEq, Eq)]
enum Idle {
    /// A session is connected or a request is in flight: the quiet time starts again.
    InUse,
    /// Leave it running; it can't be stopped for at least this long.
    NotYet(Duration),
    /// Stop it.
    Stop,
}

/// Whether to stop the engine: only a ready one, after `limit` (the one for the sessions connected,
/// see [`IdleLimits`]; `None`: never) with no request in flight (a session's to the engine, or the
/// engine's waiting on a session's answer) and no restart under way. One that is starting, failing
/// or already stopped is left to the engine loop.
fn idle_decision(limit: Option<Duration>, state: EngineState, in_flight: usize, switching: bool, quiet: Duration) -> Idle {
    if in_flight > 0 {
        return Idle::InUse;
    }
    let Some(limit) = limit else { return Idle::InUse };
    if state != EngineState::Ready || switching {
        return Idle::NotYet(limit);
    }
    match limit.checked_sub(quiet) {
        Some(left) if !left.is_zero() => Idle::NotYet(left),
        _ => Idle::Stop,
    }
}

/// Whether to end a private workspace: after `limit` with no session in it and no request in
/// flight, once its engine is not starting (the session that opened it waits for that). One that
/// keeps failing to start ends too, between two tries.
fn retire_decision(limit: Duration, starting: bool, sessions: usize, in_flight: usize, quiet: Duration) -> Idle {
    if sessions > 0 || in_flight > 0 {
        return Idle::InUse;
    }
    if starting {
        return Idle::NotYet(limit);
    }
    match limit.checked_sub(quiet) {
        Some(left) if !left.is_zero() => Idle::NotYet(left),
        _ => Idle::Stop,
    }
}

/// How often the idle watcher looks while it has nothing better to go by: a tenth of the limit,
/// between 20 ms and 15 s.
fn idle_tick(limit: Duration) -> Duration {
    (limit / 10).clamp(Duration::from_millis(20), Duration::from_secs(15))
}

fn tool_result(is_error: bool, text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn library_tool_defs() -> Vec<Value> {
    let no_arguments = json!({ "type": "object", "properties": {} });
    vec![
        json!({
            "name": "library_list",
            "description": "List the user's photo libraries (the recent ones from the app's settings), with the one open now. Start here before working on the user's photos.",
            "inputSchema": no_arguments,
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "library_open",
            "description": "Open a photo library in this session's engine (the engine restarts with it, for every session that uses it). Fails, saying why, when another program (usually the desktop app) has that library open. A folder that is not a library yet is refused unless create is true.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "description": "The library folder (as library_list gives it), or its .lccat / catalog.snap file" },
                    "create": { "type": "boolean", "description": "Create a new, empty library in that folder" }
                }
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
        json!({
            "name": "library_close",
            "description": "Close the open library and go back to an empty, temporary session, so the desktop app can open it.",
            "inputSchema": no_arguments,
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
    ]
}

/// `app_release`, for a windowless server, or for the live server of the app named.
fn release_tool_def(live: Option<&str>) -> Value {
    let description = match live {
        Some(name) => format!(
            "Call when you have finished working in {name} in this chat. Unless another session has used it recently, this server lets go of the app \
             now instead of after the idle wait; the app stays open on the user's screen with its documents. The next call attaches to it again."
        ),
        None => "Call when you have finished working with this app in this chat, after saving what you made. Unless another session has used it \
                 recently, its engine stops now instead of after the idle wait, freeing its memory and letting the app be updated; anything unsaved \
                 in it is lost. A private workspace you are alone in ends. The next call starts the app again."
            .to_string(),
    };
    json!({
        "name": "app_release",
        "description": description,
        "inputSchema": { "type": "object", "properties": {} },
        "annotations": { "title": "Done with this app", "readOnlyHint": false, "destructiveHint": live.is_none(), "idempotentHint": true }
    })
}

/// Why a library can't be opened in this workspace: another one has it.
fn library_held(path: &str, holder: &str) -> String {
    let there = if holder == SHARED { "workspace_leave".to_string() } else { format!("workspace_open {{\"name\": \"{holder}\"}}") };
    let place = if holder == SHARED { "the shared engine".to_string() } else { format!("workspace `{holder}`") };
    format!("`{path}` is open in {place}: a library can be open in one engine at a time. Work on it there ({there}), or close it there first (library_close).")
}

/// The tools that move a session between the shared engine and private ones. `idle`: how long a
/// private workspace lasts with no session.
fn workspace_tool_defs(idle: Duration) -> Vec<Value> {
    let idle = timefmt::span(idle);
    vec![
        json!({
            "name": "workspace_list",
            "description": "List this app's workspaces: `shared`, the engine every session uses, and the private engines sessions opened, with how many sessions each has and which one this session is in.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "workspace_open",
            "description": format!(
                "Only when the user asks for separate work on this app (for example two AI sessions working apart): moves this session onto a private engine, \
                 so its documents, selection and undo history are apart from the other sessions'. Without name, starts a new workspace and returns its name; \
                 with name, joins that open workspace, so sessions can share it. Documents don't move with the session: save them to a file and open the file there. \
                 The same file open in two workspaces is two copies, and the last save wins. A private workspace with no session for {idle} ends, with its unsaved documents."
            ),
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "An open workspace to join, as workspace_list gives it; leave out to start a new one" } }
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
        json!({
            "name": "workspace_leave",
            "description": format!(
                "Moves this session back to the shared engine. The private workspace it leaves keeps its documents until it ends, {idle} after its last session left."
            ),
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
    ]
}

/// How often a session's read wakes to see whether it was let go.
const SESSION_WAKE: Duration = Duration::from_secs(1);

/// How long a write to a session may wait for it to take what it is sent.
const SESSION_WRITE_LIMIT: Duration = Duration::from_secs(30);

/// A session's next line; `None` when it closed, or was let go for not reading what it was sent.
/// A wake with nothing to read keeps what came of the line so far.
fn session_line(reader: &mut BufReader<TcpStream>, client: &Client) -> Option<String> {
    use std::io::BufRead;
    let mut buf = Vec::new();
    loop {
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) if buf.is_empty() => return None,
            Ok(_) => break,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                if client.overflowed.load(Ordering::SeqCst) {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    while matches!(buf.last(), Some(b'\n' | b'\r')) {
        buf.pop();
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn trim_path(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['\\', '/']);
    // Keep a bare root such as `/` or `C:\`.
    if trimmed.is_empty() || trimmed.ends_with(':') {
        path
    } else {
        trimmed
    }
}

/// Whether two paths are the same folder: by what the system resolves them to (case, `..`, links)
/// when both exist, else by their text.
/// Whether `path` is the folder `root` or in it, as the system finds them: links resolved, and on
/// Windows whatever the case. A folder still to be made is placed by those before it that exist.
fn inside(path: &str, root: &str) -> bool {
    // One part at a time, from the start: each folder that exists is taken as the system finds it
    // (its links resolved, so that a `..` after it climbs from where it really is), and a `..`
    // after a folder still to be made steps back over its name.
    fn resolve(path: &str) -> PathBuf {
        let mut resolved = PathBuf::new();
        for part in Path::new(path).components() {
            match part {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    resolved.pop();
                }
                part => {
                    resolved.push(part);
                    if let Ok(real) = std::fs::canonicalize(&resolved) {
                        resolved = real;
                    }
                }
            }
        }
        resolved
    }
    let (path, root) = (resolve(path), resolve(root));
    if cfg!(windows) {
        let lower = |path: &Path| path.components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
        lower(&path).starts_with(&lower(&root))
    } else {
        path.starts_with(&root)
    }
}

fn same_place(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => same_path(a, b),
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let (a, b) = (trim_path(a), trim_path(b));
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn is_library(dir: &Path) -> bool {
    dir.join("catalog.snap").is_file()
        || std::fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|e| e.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lccat"))))
}

/// Library paths anywhere in an app's settings: `libraryPath`, `recentLibraries`, and the `paths`
/// of a recent-catalogs list.
fn collect_library_paths(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if matches!(key.as_str(), "libraryPath" | "recentLibraries" | "paths") {
                    match value {
                        Value::String(path) => out.push(path.clone()),
                        Value::Array(paths) => out.extend(paths.iter().filter_map(|p| p.as_str().map(str::to_owned))),
                        _ => {}
                    }
                } else {
                    collect_library_paths(value, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_library_paths(item, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_is_inside_a_folder_only_when_it_is_in_it() {
        let base = std::env::temp_dir().join(format!("crafthub-inside-test-{}", std::process::id()));
        let photos = base.join("Photos");
        std::fs::create_dir_all(photos.join("Holidays")).unwrap();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        assert!(inside(&text(&photos.join("Holidays")), &text(&photos)));
        assert!(inside(&text(&photos), &text(&photos)), "the folder itself");
        // One still to be made, in it or not.
        assert!(inside(&text(&photos.join("New").join("Library")), &text(&photos)));
        assert!(!inside(&text(&base.join("Elsewhere")), &text(&photos)));
        // A name that only starts the same isn't in it.
        assert!(!inside(&text(&base.join("Photos2")), &text(&photos)));
        // Climbing out with `..` doesn't count, also after a folder still to be made.
        assert!(!inside(&text(&photos.join("..").join("Secrets")), &text(&photos)));
        assert!(!inside(&text(&photos.join("not yet").join("..").join("..").join("Elsewhere").join("Lib")), &text(&photos)));
        assert!(inside(&text(&photos.join("not yet").join("..").join("Lib")), &text(&photos)));
        if cfg!(windows) {
            assert!(inside(&text(&photos.join("Holidays")).to_uppercase(), &text(&photos)), "on Windows, whatever the case");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn finds_library_paths_in_settings() {
        let settings = json!({
            "library": { "libraryPath": "F:\\Photos\\Spain", "recentLibraries": ["F:\\Photos\\Spain", "F:\\Photos\\Vienna"] },
            "paths": ["F:\\Classic\\Classic.lccat"],
            "other": { "libraryPath": "" }
        });
        let mut paths = Vec::new();
        collect_library_paths(&settings, &mut paths);
        assert!(paths.contains(&"F:\\Photos\\Vienna".to_string()));
        assert!(paths.contains(&"F:\\Classic\\Classic.lccat".to_string()));
    }

    #[test]
    fn work_is_counted_minute_by_minute_for_the_last_hour() {
        let mut activity = Activity::new();
        let start = activity.since;
        let at = |secs: u64| start + Duration::from_secs(secs);
        activity.record(at(5));
        activity.record(at(50));
        activity.record(at(65));
        let hour = activity.last_hour(at(70));
        assert_eq!(hour.len(), 60);
        // This minute last, the one before it next to last.
        assert_eq!(&hour[58..], &[2, 1]);
        assert_eq!(hour.iter().sum::<u32>(), 3);

        // Minutes without work count nothing, and an hour later the old work is gone.
        assert_eq!(&activity.last_hour(at(65 + 120))[57..], &[1, 0, 0]);
        activity.record(at(65 + 3600));
        assert_eq!(activity.last_hour(at(65 + 3600)).iter().sum::<u32>(), 1);
        // Hours of silence wipe it all at once.
        assert_eq!(activity.last_hour(at(5 * 3600)).iter().sum::<u32>(), 0);
    }

    const TEN_MINUTES: Duration = Duration::from_secs(600);

    fn quiet_for(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    const LIMIT: Option<Duration> = Some(TEN_MINUTES);

    #[test]
    fn a_ready_engine_nobody_used_for_the_limit_is_stopped() {
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(600)), Idle::Stop);
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(4000)), Idle::Stop);
    }

    #[test]
    fn a_quiet_engine_is_left_running_until_the_limit() {
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(0)), Idle::NotYet(TEN_MINUTES));
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(599)), Idle::NotYet(quiet_for(1)));
    }

    #[test]
    fn a_request_in_flight_or_no_limit_keeps_it_running() {
        // A long request, or one of the engine's waiting on a session's answer (a question to the
        // person, say), which counts the same.
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 1, false, quiet_for(4000)), Idle::InUse);
        // Set to never.
        assert_eq!(idle_decision(None, EngineState::Ready, 0, false, quiet_for(4000)), Idle::InUse);
    }

    #[test]
    fn the_limit_follows_whether_sessions_are_connected() {
        let limits = IdleLimits { alone: Some(TEN_MINUTES), quiet: Some(Duration::from_secs(1800)) };
        assert_eq!(limits.shortest(), TEN_MINUTES);
        assert!(limits.any());
        assert!(!IdleLimits { alone: None, quiet: None }.any());
        // 20 minutes without a request stop an engine nobody is connected to, not one whose
        // sessions are still connected.
        assert_eq!(idle_decision(limits.alone, EngineState::Ready, 0, false, quiet_for(1200)), Idle::Stop);
        assert_eq!(idle_decision(limits.quiet, EngineState::Ready, 0, false, quiet_for(1200)), Idle::NotYet(quiet_for(600)));
    }

    #[test]
    fn only_a_ready_engine_is_stopped() {
        for state in [EngineState::Starting, EngineState::Failed, EngineState::Idle, EngineState::Stopped] {
            assert_eq!(idle_decision(LIMIT, state, 0, false, quiet_for(4000)), Idle::NotYet(TEN_MINUTES), "{state:?}");
        }
        // Nor one a library change or an update is restarting.
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, true, quiet_for(4000)), Idle::NotYet(TEN_MINUTES));
    }

    #[test]
    fn a_private_workspace_ends_after_the_limit_with_nobody_in_it_whatever_its_engine_does() {
        assert_eq!(retire_decision(TEN_MINUTES, false, 0, 0, quiet_for(600)), Idle::Stop);
        assert_eq!(retire_decision(TEN_MINUTES, false, 0, 0, quiet_for(599)), Idle::NotYet(quiet_for(1)));
        // A session in it, or a request under way, keeps it.
        assert_eq!(retire_decision(TEN_MINUTES, false, 1, 0, quiet_for(4000)), Idle::InUse);
        assert_eq!(retire_decision(TEN_MINUTES, false, 0, 1, quiet_for(4000)), Idle::InUse);
        // Nor while its engine starts: the session that opened it is waiting to move in.
        assert_eq!(retire_decision(TEN_MINUTES, true, 0, 0, quiet_for(4000)), Idle::NotYet(TEN_MINUTES));
    }

    #[test]
    fn the_watcher_looks_often_enough_but_not_too_often() {
        assert_eq!(idle_tick(TEN_MINUTES), Duration::from_secs(15));
        assert_eq!(idle_tick(Duration::from_secs(60)), Duration::from_secs(6));
        assert_eq!(idle_tick(Duration::from_millis(50)), Duration::from_millis(20));
    }

    #[test]
    fn compares_paths_without_trailing_separators() {
        assert!(same_path("/photos/spain/", "/photos/spain"));
        assert_eq!(trim_path("/"), "/");
        assert_eq!(trim_path("C:\\"), "C:\\");
    }
}
