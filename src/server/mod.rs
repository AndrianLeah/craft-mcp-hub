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
//!
//! Locks are taken in this order, never the other way round, and none of them is held while the disk
//! or another program is waited for:
//! - `private`, then `clients`, then a client's `workspace`;
//! - `private`, or `library_gate` and then `switch_gate`, or `app_gate`, then an `engine`;
//! - an `engine`, then `clients` or a client's `on_hold`, then the workspace's others (`pending`,
//!   `asked`, `child`, `engine_in`, `wake`).

use crate::control::{self, Occupant};
use crate::logger::Logger;
use crate::paths::{inside, same_path, same_place, trim_path};
use crate::protocol::{self, initialized, list_id, listed, HubMethod, ENGINE_INIT_ID, INITIALIZED, MCP_VERSION, MCP_VERSIONS, ONCE, SHARED};
use crate::protocol::{ENGINE_START_DEADLINE, START_TIMEOUT};
use crate::route;
use crate::rpc::{self, clip, read_line};
use crate::status::{ChatStatus, EngineState, EngineStatus, LiveStatus, ProgramStatus, Status, WorkspaceStatus, NO_PROGRAM};
use crate::sync::lock;

mod client;
mod engine;
mod idle;
use crate::{files, orphans, proc, timefmt, token, VERSION};
use client::*;
use engine::*;
use idle::*;
mod tools;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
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
#[cfg(test)]
mod testing;
use sessions::is_work;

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

/// How recently another session must have worked in a shared engine for a session starting to
/// use it to be told (see `busy_notice`).
const BUSY_WINDOW: Duration = Duration::from_secs(2 * 60);

/// The file that keeps the number of the app's last private workspace, across its servers.
fn workspace_counter(app: &str) -> PathBuf {
    crate::paths::run_dir().join(format!("{app}.workspace"))
}

fn last_workspace(app: &str) -> u64 {
    std::fs::read_to_string(workspace_counter(app)).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

/// [`ENGINE_START_DEADLINE`], or the milliseconds in `CRAFTHUB_START_DEADLINE_MS` (for the tests).
fn start_deadline() -> Duration {
    std::env::var("CRAFTHUB_START_DEADLINE_MS").ok().and_then(|ms| ms.parse().ok()).map_or(ENGINE_START_DEADLINE, Duration::from_millis)
}

/// How long an engine asked to exit (its input closed) has before it is ended.
const EXIT_GRACE: Duration = Duration::from_secs(5);

/// How long engines asked to exit have when the server itself stops (turned off, restarted, a
/// signal): shorter, as someone is waiting.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// How long a server that is stopping waits for its sessions to take what they are being sent.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// How long a private workspace may have no session before it ends, when engines are never stopped
/// for being idle.
const PRIVATE_IDLE: Duration = Duration::from_secs(10 * 60);

/// How many ended private workspaces are remembered, to say so when one is asked for.
const ENDED_KEPT: usize = 50;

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
    /// What comes next, once the engine is being stopped on purpose.
    ending: Option<Ending>,
    /// What became of the engine before this one, for the sessions that worked in it: see
    /// [`Client::take_loss`].
    gone: String,
}

struct Pending {
    client: Arc<Client>,
    orig_id: Value,
    progress_token: Option<Value>,
    /// A first page of tools, to which the hub's own tools are added.
    add_tools: bool,
    /// See [`is_work`].
    work: bool,
}

/// A request of the engine's, put to a session.
struct Asked {
    client: Arc<Client>,
    /// The engine's id for it; the session knows it by the server's.
    engine_id: Value,
}

/// A question of the server's own, put to a session.
struct OwnAsk {
    /// The session's id.
    client: u64,
    answer: Sender<Map<String, Value>>,
}

/// What the server and its workspaces all use.
struct Common {
    spec: ServerSpec,
    log: Logger,
    /// This server among those the app has had. A session's bridge keeps it, and says after losing
    /// its connection which server had the session's documents. A live server has none: they are in
    /// the open app.
    instance: Option<String>,
    clients: Mutex<Vec<Arc<Client>>>,
    /// The ids the sessions are asked the engines' requests and the server's own questions under,
    /// never the same in two workspaces, so a session's answer finds the one that asked.
    next_asked: AtomicU64,
    stopping: AtomicBool,
    /// A live server's: what its engine answered last time.
    cache: Mutex<Cache>,
    /// Private workspaces taken out of the open ones, until their engines have exited: each has its
    /// library until then.
    retiring: Mutex<Vec<Arc<Workspace>>>,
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
    /// A live server's engine with the agent link was started while no window accepted agents:
    /// some tools then work without a window for their whole run, so it is started again once one
    /// does.
    without_window: AtomicBool,
    /// Held by whoever stops or restarts the engine, so that they take turns.
    switch_gate: Mutex<()>,
    /// Whether an engine at rest is to start.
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
    /// The number of the last new private workspace.
    last_workspace: AtomicU64,
    /// Held while that is written to disk, so that an earlier one can't be written over a later one.
    counter_gate: Mutex<()>,
    /// Held while a library is opened, so two workspaces can't open the same one at once.
    library_gate: Mutex<()>,
    requests: AtomicU64,
    /// The work asked of it, minute by minute.
    activity: Mutex<Activity>,
    next_client: AtomicU64,
    /// What uses the server now, so that it doesn't stop: each session, any other connection until
    /// it has asked the status and nothing else (as the panel does), and each line still to be
    /// written to either.
    uses: Arc<AtomicUsize>,
    started_at: u64,
    /// Held while a live server opens the desktop app, so that it is opened once.
    app_gate: Mutex<()>,
    /// The server's own questions to sessions waiting on their answer, by the id they were sent under.
    own_asks: Mutex<HashMap<u64, OwnAsk>>,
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
                if let Occupant::Ours(running) = control::occupant(&spec.app, spec.port) {
                    log.write(&format!("Not started: the server on port {} (pid {}) already serves {}", spec.port, running.pid, spec.app));
                    return 0;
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
        instance: spec.live.is_none().then(new_instance),
        spec,
        log,
        clients: Mutex::new(Vec::new()),
        next_asked: AtomicU64::new(first_asked_id()),
        stopping: AtomicBool::new(false),
        cache: Mutex::new(cache),
        retiring: Mutex::new(Vec::new()),
    });
    let server = Arc::new(Server {
        common: common.clone(),
        shared: Arc::new(Workspace::new(common.clone(), SHARED, first_state)),
        private: Mutex::new(BTreeMap::new()),
        ended: Mutex::new(VecDeque::new()),
        last_workspace: AtomicU64::new(last_workspace(&common.spec.app)),
        counter_gate: Mutex::new(()),
        library_gate: Mutex::new(()),
        requests: AtomicU64::new(0),
        activity: Mutex::new(Activity::new()),
        next_client: AtomicU64::new(0),
        uses: Arc::new(AtomicUsize::new(0)),
        started_at: timefmt::now_secs(),
        app_gate: Mutex::new(()),
        own_asks: Mutex::new(HashMap::new()),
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
            let (server, in_use) = (server.clone(), InUse::of(&server.uses));
            thread::spawn(move || server.serve_client(stream, in_use));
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
                ending: None,
                gone: String::new(),
            }),
            engine_changed: Condvar::new(),
            child: Mutex::new(None),
            engine_in: Mutex::new(None),
            exit_note: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(0),
            asked: Mutex::new(HashMap::new()),
            without_window: AtomicBool::new(false),
            switch_gate: Mutex::new(()),
            wake: Mutex::new(false),
            wake_changed: Condvar::new(),
        }
    }

    fn is_private(&self) -> bool {
        self.name != SHARED
    }

    /// Where a session of this workspace is, for its bridge to keep: with this server's instance
    /// when it has something here that would go with the server. (It moved to a private one to
    /// have.)
    fn place(&self, client: &Client) -> Value {
        let instance = self.common.instance.as_ref().filter(|_| self.is_private() || client.has_worked_in(&self.name));
        match instance {
            Some(instance) => json!({ "name": self.name, "instance": instance }),
            None => json!({ "name": self.name }),
        }
    }

    /// Tells the bridge of a session that is here where it is.
    fn tell_place(&self, client: &Client) {
        // Held, so that it can't be told of a move before this.
        let at = lock(&client.workspace);
        if *at == self.name {
            client.send_value(&json!({ "jsonrpc": "2.0", "method": HubMethod::Workspace.as_str(), "params": self.place(client) }));
        }
    }

    /// The session has something to lose here now, or no longer: in the shared engine its place
    /// says so.
    fn standing_changed(&self, client: &Client) {
        if self.common.instance.is_some() && !self.is_private() {
            self.tell_place(client);
        }
    }

    /// What the session did here is done with: see [`Client::let_go`].
    fn let_go(&self, client: &Client) {
        if client.let_go(&self.name) {
            self.standing_changed(client);
        }
    }

    /// What sessions that worked in its engine are told once it is gone, given what happened to it.
    fn gone(&self, what_happened: &str) -> String {
        format!("The {} engine {what_happened}: documents that were open in it are gone. Send the call again to go on.", self.common.spec.app)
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
    fn processes(&self) -> (u64, Vec<ProgramStatus>) {
        // The ids under the lock, what they are after it: asking the system takes a moment.
        let Some((pid, started)) = lock(&self.child).as_ref().map(|engine| (engine.id(), engine.started())) else {
            return (0, Vec::new());
        };
        let memory = proc::running(pid).map_or(0, |engine| engine.memory);
        let programs = started
            .into_iter()
            .filter_map(proc::running)
            .filter(|program| !program.name.eq_ignore_ascii_case("conhost.exe"))
            .map(|program| ProgramStatus { pid: program.pid, name: program.name, memory: program.memory, started_at: program.started_at })
            .collect();
        (memory, programs)
    }

    /// The sessions using its engine, for the status: each one's client, whether it has a request
    /// under way in it, and how long since it last asked for work.
    fn chats(&self) -> Vec<ChatStatus> {
        let busy: std::collections::HashSet<u64> = lock(&self.pending).values().map(|pending| pending.client.id).collect();
        self.members()
            .iter()
            .map(|c| ChatStatus { client: lock(&c.name).clone(), working: busy.contains(&c.id), idle_for: lock(&c.last_work).map(|at| at.elapsed().as_secs()) })
            .collect()
    }

    /// What the status says about a private one.
    fn status(&self) -> WorkspaceStatus {
        let sessions = self.sessions();
        let chats = self.chats();
        let (memory, programs) = self.processes();
        let engine = lock(&self.engine);
        WorkspaceStatus {
            name: self.name.clone(),
            state: engine.state,
            pid: engine.pid,
            started_at: engine.started_at,
            sessions,
            library: engine.library.clone(),
            chats,
            memory,
            programs,
        }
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

impl ServerSpec {
    /// How long a private workspace may have no session before it ends: as long as an engine may
    /// sit idle, or [`PRIVATE_IDLE`] when engines are never stopped.
    fn private_idle(&self) -> Duration {
        self.idle_stop.unwrap_or(PRIVATE_IDLE)
    }
}

impl Server {
    // ------------------------------------------------------------ sessions

    /// Ends the server: its engines first, then its process, once whoever is connected has what it
    /// was sent. (The system drops what a program had still to send when it ends.)
    fn stop(&self) -> ! {
        self.stop_engines(SHUTDOWN_GRACE);
        for client in lock(&self.common.clients).iter() {
            client.say_no_more();
        }
        // They leave when they find the end of what they are sent.
        let deadline = Instant::now() + LAST_WORDS;
        while !lock(&self.common.clients).is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        std::process::exit(0);
    }

    /// Stops every engine for good, with everything each started: asked to exit (their input
    /// closed), then ended after `grace`. The server is stopping.
    fn stop_engines(&self, grace: Duration) {
        self.common.stopping.store(true, Ordering::Relaxed);
        // All at once: they have the same time to exit.
        let mut all = self.workspaces();
        all.extend(lock(&self.common.retiring).iter().cloned());
        thread::scope(|scope| {
            for workspace in all {
                scope.spawn(move || workspace.finish_stop(workspace.begin_end(), grace));
            }
        });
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
        self.stop();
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

    /// Ends the server once nothing has used it for `limit`: nothing in `uses`, no private
    /// workspace, nothing in flight, and the engine untouched for that long. Its engine is stopped
    /// first, with what it started.
    fn exit_loop(self: Arc<Self>, limit: Duration) {
        let tick = idle_tick(limit);
        while !self.common.stopping.load(Ordering::Relaxed) {
            thread::sleep(tick);
            if self.unused_for(limit) {
                self.common.log.write(&format!("Nothing has used this server for {}: it stops. The next AI session starts it again.", timefmt::span(limit)));
                self.stop();
            }
        }
    }

    fn unused_for(&self, limit: Duration) -> bool {
        if self.uses.load(Ordering::SeqCst) > 0 || !lock(&self.private).is_empty() {
            return false;
        }
        let shared = &self.shared;
        if shared.in_flight() > 0 {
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
        // The start of the engine a newer program came after: that one runs the old program.
        let mut outdated: Option<u64> = None;
        while !self.common.stopping.load(Ordering::Relaxed) {
            if outdated.is_none() {
                match update() {
                    Ok(true) => {
                        self.common.log.write("A newer version of the engine's program was installed; the engine restarts on it once no session is connected");
                        outdated = Some(lock(&self.shared.engine).generation);
                    }
                    Ok(false) => {}
                    Err(why) => self.common.log.write(&format!("Could not update the engine's program (the current one keeps working): {why}")),
                }
            }
            if outdated.is_some_and(|start| self.take_up_update(start)) {
                outdated = None;
            }
            thread::sleep(if outdated.is_some() { timing.idle_check } else { timing.every });
        }
    }

    /// Has the engine run its updated program, unless a session is connected. Returns whether it
    /// does, or will from its next start: `outdated` is the last start on the program before.
    fn take_up_update(&self, outdated: u64) -> bool {
        let shared = &self.shared;
        // Not while an idle stop or a library change has the engine; and decided with it held, as a
        // session may have arrived meanwhile.
        let _one_at_a_time = lock(&shared.switch_gate);
        {
            let engine = lock(&shared.engine);
            // Stopped and started again since, or about to be by the next request.
            if engine.generation > outdated || engine.state == EngineState::Idle {
                self.common.log.write("The updated program needs no restart: the engine has started since, or starts on the next request");
                return true;
            }
            if shared.sessions() > 0 || shared.in_flight() > 0 {
                return false;
            }
        }
        self.common.log.write("Restarting the engine on the updated program");
        match shared.restart_engine(shared.gone("was started again on a newer version of its program")) {
            Ok(()) => self.common.log.write("The engine runs the updated program"),
            Err(why) => self.common.log.write(&format!("The engine did not restart on the updated program: {why}")),
        }
        true
    }
}

/// Something new each time the server starts.
fn once() -> u32 {
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_err() {
        bytes = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos().to_le_bytes();
    }
    u32::from_le_bytes(bytes)
}

/// See `Common::instance`.
fn new_instance() -> String {
    format!("{:08x}-{}", once(), std::process::id())
}

/// Where the ids the sessions are asked under start: somewhere new each time the server starts, so
/// an answer a session gives to a request of the server before (its bridge reconnects to the new
/// one by itself) can't pass for the answer to another request. Below 2^53, so a JavaScript client
/// reads every id exactly.
fn first_asked_id() -> u64 {
    u64::from(once()) << 20
}

/// One of the server's uses, for as long as it is held.
struct InUse(Arc<AtomicUsize>);

impl InUse {
    fn of(uses: &Arc<AtomicUsize>) -> InUse {
        uses.fetch_add(1, Ordering::SeqCst);
        InUse(uses.clone())
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
