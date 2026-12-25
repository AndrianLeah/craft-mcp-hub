//! What the tests stand on: a hub folder and a home folder of their own for each test, `crafthub`
//! run the way a person or an AI client runs it, and waiting with a deadline rather than for a
//! fixed time.

use crate::common::{install_dir, isolate, once_let_go_of};
use crate::engine;
use crafthub::greeting::{self, Greeting};
use crafthub::protocol;
use crafthub::sync::lock;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// The longest anything may take. A test that is right never comes near it: it is there so that
/// one that is wrong fails instead of hanging, even on a slow CI machine. Longer than the hub itself
/// waits for a server and then for its engine.
pub const DEADLINE: Duration = Duration::from_secs(120);

/// The first argument with which this test program is a server that looks for updates.
pub const SERVE_WITH_UPDATES: &str = "serve-with-updates";

/// Asks `check` again and again until it gives a value. Fails the test at the deadline.
pub fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + DEADLINE;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Why a test didn't run here (see [`skip`]).
pub struct Skipped(pub &'static str);

/// Ends the test without a verdict: it can't be done on this computer. The runner says so, so that
/// it isn't taken for one that passed.
pub fn skip(why: &'static str) -> ! {
    std::panic::resume_unwind(Box::new(Skipped(why)))
}

/// A path as an argument. The test folders are made by the tests, so they are always Unicode.
pub fn arg(path: &Path) -> &str {
    path.to_str().expect("test paths are Unicode")
}

fn exe(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

/// This run's folder, with copies of the two programs in it.
struct Run {
    dir: PathBuf,
    hub: PathBuf,
    engine: PathBuf,
}

static RUN: OnceLock<Run> = OnceLock::new();

/// Servers and engines run from copies, so one left running (a test stopped halfway) never keeps
/// the next build from replacing the originals: Windows doesn't overwrite a program that runs.
fn run() -> &'static Run {
    RUN.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("crafthub-e2e-tests-{}", std::process::id()));
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).expect("the run's folder can be made");
        let hub = bin.join(exe("crafthub"));
        fs::copy(env!("CARGO_BIN_EXE_crafthub"), &hub).expect("crafthub can be copied");
        let engine = bin.join(exe("fake-engine"));
        fs::copy(std::env::current_exe().expect("the test program knows where it is"), &engine).expect("the test program can be copied");
        Run { dir, hub, engine }
    })
}

/// Makes the copies before the first test starts a program: on Linux one that is being started has
/// what is open for writing here open too, and a program open for writing can't be run. Each is run
/// once: an antivirus holds a program it doesn't know, for longer than the hub waits for one's help
/// when every test starts it at the same moment (seen on Windows, 2026-12-24).
pub fn prepare() {
    let Run { dir, hub, engine } = run();
    let first = dir.join("first");
    for program in [hub, engine] {
        let mut command = Command::new(program);
        isolate(&mut command, &first.join("hub"), &first.join("user")).env(engine::RECORD_VAR, first.join("engine-starts.jsonl")).arg("--help");
        let said = command.stdin(Stdio::null()).output().expect("the tests' programs run");
        assert!(said.status.success(), "{} --help: {said:?}", program.display());
    }
}

/// Removes this run's folder, once every test is done.
pub fn clean_up() {
    if let Some(run) = RUN.get() {
        remove_dir(&run.dir);
    }
}

/// Removes a folder, waiting a little for programs that are ending to let go of their files.
fn remove_dir(dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while dir.exists() && fs::remove_dir_all(dir).is_err() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
}

/// Whether something listens on the port, asked the way the hub asks. That something has let go of
/// its port is asked with [`let_go_of`].
pub fn port_in_use(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err()
}

/// Has a port that is free, or about to be.
pub fn listen_on(port: u16) -> TcpListener {
    let mut listener = None;
    once_let_go_of(|| {
        listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok();
        listener.is_some()
    });
    listener.expect("the port is free")
}

/// Whether what had the port has let go of it.
pub fn let_go_of(port: u16) -> bool {
    once_let_go_of(|| !port_in_use(port))
}

/// Where the tests' servers listen: below the ports systems give outgoing connections (from 32768
/// on Linux, 49152 on Windows and macOS), so nothing takes a port between the moment a test picks
/// it and the moment its server listens on it, and above the hub's own default ports.
const PORTS: std::ops::Range<u16> = 21000..29000;

/// A port nothing listens on, and that no other test of this run has been given. Each run starts
/// at a random place in the range, so that two runs at once don't pick the same ports.
pub fn free_port() -> u16 {
    free_port_and(0)
}

/// As [`free_port`], with the port this much above it: both free, and given together.
pub fn free_port_and(above: u16) -> u16 {
    use std::hash::{BuildHasher, Hasher};
    static GIVEN: Mutex<Option<(u16, HashSet<u16>)>> = Mutex::new(None);
    let mut given = lock(&GIVEN);
    let (next, taken) = given.get_or_insert_with(|| {
        let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
        ((random % u64::from(PORTS.end - PORTS.start)) as u16, HashSet::new())
    });
    for _ in PORTS {
        let port = PORTS.start + *next;
        *next = (*next + 1) % (PORTS.end - PORTS.start);
        let both = [port, port + above];
        if both.iter().all(|port| !taken.contains(port) && !port_in_use(*port)) {
            taken.extend(both);
            return port;
        }
    }
    panic!("no free port between {} and {}", PORTS.start, PORTS.end);
}

/// A program of the test's own on a port: what it does with each connection, it does in a thread of
/// that connection's. It lets go of the port when this is dropped.
pub struct Program {
    pub port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Program {
    /// On a port the system picks: none of the tests' servers is given one of those.
    pub fn anywhere(with: impl Fn(TcpStream) + Send + Sync + 'static) -> Program {
        Program::on(0, with)
    }

    pub fn on(port: u16, with: impl Fn(TcpStream) + Send + Sync + 'static) -> Program {
        let listener = listen_on(port);
        listener.set_nonblocking(true).expect("the port can be watched without waiting");
        let port = listener.local_addr().expect("the port it listens on").port();
        let (stop, with) = (Arc::new(AtomicBool::new(false)), Arc::new(with));
        let stopping = stop.clone();
        let thread = thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((connection, _)) => {
                        let with = with.clone();
                        // On Windows a connection waits, or doesn't, as its listener does.
                        connection.set_nonblocking(false).expect("a connection that waits");
                        thread::spawn(move || with(connection));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Program { port, stop, thread: Some(thread) }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The token of the hub in this folder.
fn token_in(home: &Path) -> Option<String> {
    fs::read_to_string(home.join("access-token")).ok().map(|token| token.trim().to_string())
}

/// Greets the server at the other end as the hub's programs do. Returns whether it has the token
/// too, and has been shown that this side does.
pub fn greet(token: &str, reader: &mut impl BufRead, mut stream: &TcpStream) -> bool {
    let port = stream.peer_addr().expect("where it is connected").port();
    let greeting = Greeting::to(port).expect("a number for the connection");
    let mut send = |line: Value| stream.write_all(format!("{line}\n").as_bytes()).is_ok();
    if !send(greeting.hello()) {
        return false;
    }
    let mut said = String::new();
    let said = reader.read_line(&mut said).ok().and_then(|_| serde_json::from_str::<Value>(&said).ok());
    let answer = said.as_ref().and_then(protocol::challenge_of).and_then(|server| greeting.answer(token, &server));
    answer.is_some_and(send)
}

/// Greets who has connected to a program of the test's own as a server of the hub in this folder
/// does. Returns what it goes on to say, once it is let in.
pub fn let_in(home: &Path, connection: &TcpStream) -> Option<BufReader<TcpStream>> {
    let port = connection.local_addr().ok()?.port();
    let mut said = BufReader::new(connection.try_clone().ok()?);
    greeting::let_in(&mut said, &mut &*connection, port, &token_in(home)?, |_| false).then_some(said)
}

/// The child an engine with this process id wrote down since its latest start, in the stand-in
/// engine's records (oldest first). Not the first child ever written down for the id: an engine
/// that ended earlier may have had the same id, as Windows gives ended processes' ids out again.
pub fn latest_child(starts: &[Value], engine: u64) -> Option<u64> {
    let start = starts.iter().rposition(|record| record["pid"] == engine && record.get("app").is_none())?;
    starts[start + 1..].iter().find(|record| record["of"] == engine).and_then(|record| record["child"].as_u64())
}

/// A process the test has seen: its id, and when it started. Windows gives the id of a process
/// that has ended to the next one it starts, sometimes within a second, so by the time a test
/// waits for a process to end its id may be another program's: the start tells them apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Process {
    pub id: u64,
    started: Option<u64>,
}

impl Process {
    /// The process running under `id` now: to be taken while it surely is the one meant.
    pub fn seen(id: u64) -> Process {
        Process { id, started: crafthub::proc::start_mark(id as u32) }
    }

    /// Whether it still runs: something runs under its id, and started when it did.
    pub fn runs(&self) -> bool {
        self.started.is_some() && crafthub::proc::start_mark(self.id as u32) == self.started
    }

    /// A process that had the same id before this one, and has ended: what a test finds when it
    /// waits for an earlier process whose id Windows has given out again.
    pub fn earlier_with_its_id(&self) -> Process {
        Process { id: self.id, started: self.started.map(|at| at.saturating_sub(1)) }
    }
}

/// Waits until none of these processes runs. Fails the test at the deadline.
pub fn wait_gone(what: &str, processes: &[Process]) {
    wait_for(what, || processes.iter().all(|process| !process.runs()).then_some(()));
}

/// Ends a process at once, giving it no chance to clean up: the way a crash ends it.
pub fn kill_hard(pid: u64) {
    let pid = pid.to_string();
    let mut command = if cfg!(windows) {
        let mut taskkill = Command::new("taskkill");
        taskkill.args(["/F", "/PID", &pid]);
        taskkill
    } else {
        let mut kill = Command::new("kill");
        kill.args(["-9", &pid]);
        kill
    };
    let _ = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// A hub of its own for one test: its settings, token and logs in a temporary folder, and a home
/// folder of its own so that the AI clients' settings files it looks at are the test's too.
/// Whatever servers it started are stopped when it is dropped.
pub struct TestHub {
    name: String,
    dir: PathBuf,
    /// The hub's folder (`CRAFTHUB_HOME`).
    pub home: PathBuf,
    /// The home folder the hub sees.
    pub user: PathBuf,
    record: PathBuf,
    ports: Mutex<Vec<u16>>,
    /// Engines attached to a desktop app keep running when the app goes away.
    outlives_app: AtomicBool,
    /// The hub is told where a `claude` program is, the stand-in.
    claude_code: AtomicBool,
    /// How long the servers give an engine to get ready, when not the usual minute.
    start_deadline_ms: Mutex<Option<u64>>,
    bridges: AtomicUsize,
}

impl TestHub {
    pub fn new(name: &str) -> TestHub {
        let dir = run().dir.join(name);
        remove_dir(&dir);
        let (home, user) = (dir.join("hub"), dir.join("user"));
        for folder in [&home, &user] {
            fs::create_dir_all(folder).expect("the test's folders can be made");
        }
        TestHub {
            name: name.to_string(),
            record: dir.join("engine-starts.jsonl"),
            dir,
            home,
            user,
            ports: Mutex::new(Vec::new()),
            outlives_app: AtomicBool::new(false),
            claude_code: AtomicBool::new(false),
            start_deadline_ms: Mutex::new(None),
            bridges: AtomicUsize::new(0),
        }
    }

    /// The stand-in engine's program.
    pub fn engine(&self) -> &'static Path {
        &run().engine
    }

    /// The `crafthub` program the tests run.
    pub fn program(&self) -> &'static Path {
        &run().hub
    }

    /// `crafthub`, with everything it reads from the environment pointed at the test's folders.
    /// The servers it starts, and their engines, inherit the same.
    fn command(&self) -> Command {
        let mut command = Command::new(self.program());
        isolate(&mut command, &self.home, &self.user)
            .current_dir(&self.dir)
            .env(engine::RECORD_VAR, &self.record)
            .env_remove(engine::OUTLIVES_APP_VAR)
            .stdin(Stdio::null());
        if self.outlives_app.load(Ordering::Relaxed) {
            command.env(engine::OUTLIVES_APP_VAR, "1");
        }
        if self.claude_code.load(Ordering::Relaxed) {
            command.env("CRAFTHUB_CLAUDE", self.engine());
        }
        if let Some(ms) = *lock(&self.start_deadline_ms) {
            command.env("CRAFTHUB_START_DEADLINE_MS", ms.to_string());
        }
        command
    }

    /// Installs the stand-in for Claude Code's `claude` program (`claude.rs`), which changes
    /// `.claude/.claude.json` in the test's home folder.
    pub fn has_claude_code(&self) {
        self.claude_code.store(true, Ordering::Relaxed);
    }

    /// Has Claude Code refuse from now on the servers that hold one of these words.
    pub fn claude_code_refuses(&self, words: &str) {
        fs::write(self.record.with_extension("claude-refuses"), words).expect("the stand-in claude can be told to refuse");
    }

    /// Has the engines started from now on start a program of their own, which sleeps until it is
    /// ended.
    pub fn engines_start_a_child(&self) {
        fs::write(self.record.with_extension("child"), "").expect("the stand-in engine can be told to start a child");
    }

    /// Has the engines started from now on never answer `initialize`.
    pub fn engines_never_get_ready(&self) {
        fs::write(self.record.with_extension("mute"), "").expect("the stand-in engine can be told to hang");
    }

    /// Has the engines started from now on answer `initialize` again.
    pub fn engines_get_ready(&self) {
        fs::remove_file(self.record.with_extension("mute")).expect("the stand-in engine can be told to answer");
    }

    /// Has the engines started from now on take this long to answer `initialize`.
    pub fn engines_take_to_start(&self, time: Duration) {
        fs::write(self.record.with_extension("slow"), time.as_millis().to_string()).expect("the stand-in engine can be told to be slow");
    }

    /// Has the servers started from now on give an engine this long to get ready.
    pub fn engines_must_be_ready_within(&self, ms: u64) {
        *lock(&self.start_deadline_ms) = Some(ms);
    }

    /// Has the engines started from now on stay when their input closes.
    pub fn engines_ignore_closed_input(&self) {
        fs::write(self.record.with_extension("deaf"), "").expect("the stand-in engine can be told to stay");
    }

    /// Has the engines exit again when their input closes, those running included.
    pub fn engines_heed_closed_input(&self) {
        fs::remove_file(self.record.with_extension("deaf")).expect("the stand-in engine can be told to listen");
    }

    /// Has the engines started from now on take a moment to finish once their input closes, and
    /// write down that they did.
    pub fn engines_tidy_up(&self) {
        fs::write(self.record.with_extension("tidy"), "").expect("the stand-in engine can be told to tidy up");
    }

    /// Whether the engine with this process id finished in its own time, when its input closed.
    pub fn tidied_up(&self, engine: u64) -> bool {
        fs::read_to_string(self.record.with_extension("tidied")).unwrap_or_default().lines().any(|pid| pid == engine.to_string())
    }

    /// The program the engine with this process id started (see `engines_start_a_child`), once it
    /// has.
    pub fn child_of(&self, engine: &Process) -> Process {
        Process::seen(wait_for("the engine to start its child", || latest_child(&self.starts(), engine.id)))
    }

    /// Has the stand-in tool's help name the Craft suite's agent link from now on, as an app's
    /// tool does once it works in the app's open window by itself.
    pub fn tools_have_the_agent_link(&self) {
        fs::write(self.record.with_extension("agent-link"), "").expect("the stand-in engine can be given the agent link");
    }

    /// Has the stand-in tool hang when it is asked for its help from now on, and what the hub knows
    /// of its help be a day old, so that it is asked again.
    pub fn tools_hang_on_their_help(&self) {
        fs::write(self.record.with_extension("silent-help"), "").expect("the stand-in engine can be told not to answer");
        let file = self.home.join("tool-help.json");
        let mut known: Value = serde_json::from_str(&fs::read_to_string(&file).expect("its help was read before")).expect("the hub keeps JSON");
        for answer in known.as_object_mut().expect("an answer for each tool").values_mut() {
            answer["checked"] = json!(answer["checked"].as_u64().expect("when it was read") - 25 * 60 * 60);
        }
        fs::write(&file, known.to_string()).expect("what the hub knows can be made older");
    }

    /// Adds the stand-in engine as an app started like FigCraft whose tool has the agent link, with
    /// a copy of the stand-in under a short name of its own as its desktop app (the hub tells
    /// whether the app runs by its program's name), and gives its live server a free port. The
    /// desktop app publishes its window in `app_settings(id)` while `let_agents_in` says so.
    /// Nothing is turned on. Returns the live server's port.
    pub fn add_window_app(&self, id: &str) -> u16 {
        self.tools_have_the_agent_link();
        fs::write(self.record.with_extension("window"), self.app_settings(id).to_string_lossy().as_bytes())
            .expect("the stand-in app can be given its settings folder");
        // Unique within its first 15 characters, all that `pgrep` compares on Linux.
        let tag = self.name.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
        let program = self.dir.join(format!("a{:04}{tag:08x}{}", std::process::id() % 10_000, std::env::consts::EXE_SUFFIX));
        place_engine(self, &program);
        let engine = arg(self.engine());
        let port = self.on_free_port(|port| {
            ["add", id, "--cli", engine, "--app", arg(&program), "--like", "figcraft", "--port", port, "--off"].map(String::from).to_vec()
        });
        let live = format!("{id}-live");
        let live_port = self.on_free_port(|port| ["port", live.as_str(), port].map(String::from).to_vec());
        lock(&self.ports).extend([port, live_port]);
        live_port
    }

    /// Has the person let agents use the stand-in desktop app with the agent link, or not.
    pub fn let_agents_in(&self, yes: bool) {
        let consent = self.record.with_extension("consent");
        if yes {
            fs::write(consent, "").expect("consent can be given");
        } else {
            let _ = fs::remove_file(consent);
        }
    }

    /// Has the engine refuse to start from now on: it exits at once, saying why.
    pub fn refuse_engine_starts(&self) {
        fs::write(self.record.with_extension("refuse"), "").expect("the stand-in engine can be told not to start");
    }

    /// Has the engine refuse to start from now on, saying many other things before why.
    pub fn refuse_engine_starts_at_length(&self) {
        let lines: String = (1..=400).map(|n| format!("fake-engine: thing {n}\n")).collect();
        fs::write(self.record.with_extension("refuse"), lines).expect("the stand-in engine can be told not to start");
    }

    /// Has the engines started from now on keep running when their desktop app goes away, as
    /// FigCraft's tool does, and reach it again on each call.
    pub fn engines_outlive_their_app(&self) {
        self.outlives_app.store(true, Ordering::Relaxed);
    }

    /// Runs `crafthub` with these arguments and returns what it printed. Fails the test when the
    /// command fails.
    pub fn run(&self, args: &[&str]) -> String {
        self.try_run(args).unwrap_or_else(|said| panic!("`crafthub {}` failed: {said}", args.join(" ")))
    }

    /// Runs `crafthub`: what it printed, or, when it fails, everything it said.
    fn try_run(&self, args: &[&str]) -> Result<String, String> {
        let output = self.command().args(args).output().expect("crafthub runs");
        let printed = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            Ok(printed)
        } else {
            Err(format!("{printed}{}", String::from_utf8_lossy(&output.stderr)))
        }
    }

    /// Runs `crafthub` with these arguments, which must fail, and returns what it said.
    pub fn run_failing(&self, args: &[&str]) -> String {
        let (worked, said) = self.ask(args);
        assert!(!worked, "`crafthub {}` should have failed: {said}", args.join(" "));
        said
    }

    /// Runs `crafthub` with these arguments, which must do well, and returns all it said, its
    /// warnings too.
    pub fn said(&self, args: &[&str]) -> String {
        let (worked, said) = self.ask(args);
        assert!(worked, "`crafthub {}` failed: {said}", args.join(" "));
        said
    }

    /// Runs `crafthub`: whether it did well, and what it said, on its two outputs.
    pub fn ask(&self, args: &[&str]) -> (bool, String) {
        let output = self.command().args(args).output().expect("crafthub runs");
        (output.status.success(), format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
    }

    /// Adds the stand-in engine as a custom app, the way a person adds one, on a free port. It is
    /// not turned on: no AI client is told about it. Returns its port.
    pub fn add_app(&self, id: &str) -> u16 {
        let engine = arg(self.engine());
        let port = self.on_free_port(|port| ["add", id, "--cli", engine, "--port", port, "--off"].map(String::from).to_vec());
        lock(&self.ports).push(port);
        port
    }

    /// Adds the stand-in engine as an app started like FigCraft, with the stand-in desktop app as
    /// its desktop app, and gives its live server (`<id>-live`) and the desktop app's control
    /// server free ports. Nothing is turned on. Returns the app's port, its live server's and the
    /// control port.
    pub fn add_live_app(&self, id: &str) -> (u16, u16, u16) {
        let engine = arg(self.engine());
        let port =
            self.on_free_port(|port| ["add", id, "--cli", engine, "--app", engine, "--like", "figcraft", "--port", port, "--off"].map(String::from).to_vec());
        let live = format!("{id}-live");
        let live_port = self.on_free_port(|port| ["port", live.as_str(), port].map(String::from).to_vec());
        let control = self.on_free_port(|port| ["control", id, port].map(String::from).to_vec());
        lock(&self.ports).extend([port, live_port]);
        (port, live_port, control)
    }

    /// Adds the stand-in engine as an app started like a known one (`--like`), without reading its
    /// help, on a free port. It is not turned on. Returns its port.
    pub fn add_app_like(&self, id: &str, like: &str) -> u16 {
        let engine = arg(self.engine());
        let port = self.on_free_port(|port| ["add", id, "--cli", engine, "--like", like, "--port", port, "--off"].map(String::from).to_vec());
        lock(&self.ports).push(port);
        port
    }

    /// Adds an app of the catalog, as the hub finds it, or one that is there already again, on a free
    /// port. It is not turned on. Returns its port.
    pub fn add_on_a_free_port(&self, id: &str) -> u16 {
        let port = self.on_free_port(|port| ["add", id, "--port", port, "--off"].map(String::from).to_vec());
        lock(&self.ports).push(port);
        port
    }

    /// `crafthub setup`, which gives the apps it adds their usual ports: their servers are stopped at
    /// the end like the others. Returns what it said.
    pub fn set_up(&self) -> Result<String, String> {
        let outcome = self.try_run(&["setup"]);
        let settings: toml::Table = fs::read_to_string(self.home.join("config.toml")).unwrap_or_default().parse().unwrap_or_default();
        let apps = settings.get("apps").and_then(toml::Value::as_table).cloned().unwrap_or_default();
        let ports = apps.values().filter_map(|app| app.get("port")?.as_integer()).filter_map(|port| u16::try_from(port).ok());
        lock(&self.ports).extend(ports);
        outcome
    }

    pub fn add_app_at(&self, id: &str, port: u16) {
        self.run(&["add", id, "--cli", arg(self.engine()), "--port", &port.to_string(), "--off"]);
        lock(&self.ports).push(port);
    }

    /// Adds the stand-in engine's copy at `tool` as an app started like a known one, and gives its
    /// live server a free port too. Nothing is turned on.
    pub fn add_app_with_tool(&self, id: &str, tool: &Path, like: &str) {
        let port = self.on_free_port(|port| ["add", id, "--cli", arg(tool), "--like", like, "--port", port, "--off"].map(String::from).to_vec());
        let live = format!("{id}-live");
        let live_port = self.on_free_port(|port| ["port", live.as_str(), port].map(String::from).to_vec());
        lock(&self.ports).extend([port, live_port]);
    }

    /// Has the servers started from now on stop their engine after this many minutes with no
    /// session, and exit after as long with nothing connected, instead of 10
    /// (`idle_stop_minutes` in the hub's settings).
    pub fn stop_idle_engines_after(&self, minutes: f64) {
        self.set_top("idle_stop_minutes", minutes);
    }

    /// Has the servers started from now on stop their engine after this many minutes without a
    /// request while sessions stay connected, instead of 30 (`quiet_stop_minutes`).
    pub fn stop_quiet_engines_after(&self, minutes: f64) {
        self.set_top("quiet_stop_minutes", minutes);
    }

    fn set_top(&self, key: &str, minutes: f64) {
        let file = self.home.join("config.toml");
        let settings = fs::read_to_string(&file).unwrap_or_default();
        let before = format!("{key} = ");
        let others: String = settings.split_inclusive('\n').filter(|line| !line.starts_with(&before)).collect();
        // At the top: a setting for every app goes before the apps' tables.
        fs::write(&file, format!("{key} = {minutes}\n{others}")).expect("the hub's settings can be written");
    }

    /// Moves the app's server to another free port (`crafthub port`). Returns the new port.
    pub fn move_app(&self, id: &str) -> u16 {
        let port = self.on_free_port(|port| ["port", id, port].map(String::from).to_vec());
        lock(&self.ports).push(port);
        port
    }

    /// Runs a `crafthub` command that takes a port, on a free one, and returns the port. A port
    /// can't be held from the moment it is found free to the moment `crafthub` checks it, and
    /// another program may take it in between: then the command is run again on another port.
    pub fn on_free_port(&self, args: impl Fn(&str) -> Vec<String>) -> u16 {
        for _ in 0..5 {
            let port = free_port();
            let args = args(&port.to_string());
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match self.try_run(&args) {
                Ok(_) => return port,
                Err(said) if said.contains("already used") => continue,
                Err(said) => panic!("`crafthub {}` failed: {said}", args.join(" ")),
            }
        }
        panic!("five free ports in a row were taken by other programs before crafthub could use them");
    }

    /// Starts a server for the stand-in engine that looks for a newer version of it all the time
    /// (see `engine_cases::serve_with_updates`): the hub's own fetches the tools of real apps only,
    /// and looks every ten minutes. It stops the engine after `quiet` seconds without a request
    /// (0: never). Returns its port.
    pub fn serve_with_updates(&self, quiet: u64) -> u16 {
        let port = free_port();
        let mut command = Command::new(self.engine());
        isolate(&mut command, &self.home, &self.user).env(engine::RECORD_VAR, &self.record).args([SERVE_WITH_UPDATES, &port.to_string(), &quiet.to_string()]);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut server = command.spawn().expect("the test program runs as a server");
        thread::spawn(move || server.wait());
        lock(&self.ports).push(port);
        self.wait_for_server(port, "the server and its engine to start", |status| status["engine"]["state"] == "ready");
        port
    }

    /// Has a newer version of the stand-in engine's program come out: the next look for one finds
    /// it, once. Waits until it has.
    pub fn publish_an_update(&self) {
        let update = self.record.with_extension("update");
        fs::write(&update, "").expect("an update can be published");
        wait_for("the update to be found", || (!update.exists()).then_some(()));
    }

    /// Starts `crafthub connect <app>` as an AI client does: a session talking MCP over its stdio.
    pub fn connect(&self, app: &str) -> Session {
        let n = self.bridges.fetch_add(1, Ordering::Relaxed) + 1;
        let stderr = File::create(self.dir.join(format!("bridge-{n}.stderr.txt"))).expect("the bridge's error output can be kept");
        let mut child =
            self.command().args(["connect", app]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(stderr).spawn().expect("crafthub connect starts");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("the bridge's output");
        let (lines, received) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                let message = serde_json::from_str(&line).unwrap_or(Value::String(line));
                if lines.send(message).is_err() {
                    break;
                }
            }
        });
        Session { child, stdin, received, kept: VecDeque::new(), next_id: 0 }
    }

    /// The hub token, once a server or a bridge has made it.
    pub fn token(&self) -> Option<String> {
        token_in(&self.home)
    }

    /// A connection to the server on the port that it has let in, as the panel opens one.
    pub fn hub_connection(&self, port: u16) -> Option<Raw> {
        let token = self.token()?;
        // Only on Windows does connecting to a port nobody has take long. Elsewhere there is no look
        // first: it has the port itself for an instant, and a program that begins just then a copy.
        if cfg!(windows) && !port_in_use(port) {
            return None;
        }
        let mut raw = Raw::open(port)?;
        raw.greet(&token).then_some(raw)
    }

    /// What the server on the port says it is doing (`hub/status`); `None` when none answers.
    pub fn status(&self, port: u16) -> Option<Value> {
        let mut raw = self.hub_connection(port)?;
        raw.send(&json!({ "jsonrpc": "2.0", "id": "status", "method": "hub/status" }));
        raw.answer(&json!("status"))?.get("result").cloned()
    }

    /// Whether this hub started a server on the port: one answers there with this hub's status, or
    /// an app's log says one started there, or tried to. What a test asks to tell that a command
    /// started nothing, rather than `port_in_use`: any program on the computer may hold a port for
    /// an instant, and a bind can fail for other reasons than the port being taken.
    pub fn server_started_on(&self, port: u16) -> bool {
        let said = [format!("started on 127.0.0.1:{port} ("), format!("Cannot use port {port}:")];
        let logs = fs::read_dir(self.home.join("logs")).into_iter().flatten().flatten();
        self.status(port).is_some()
            || logs.filter_map(|entry| fs::read_to_string(entry.path()).ok()).any(|log| said.iter().any(|line| log.contains(line.as_str())))
    }

    /// Waits until the server on the port says what `done` wants, and returns that status.
    pub fn wait_for_server(&self, port: u16, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        wait_for(what, || self.status(port).filter(&done))
    }

    /// Every start of the engine so far, oldest first, each with its process id and arguments.
    pub fn engine_starts(&self) -> Vec<Value> {
        self.starts().into_iter().filter(|start: &Value| start.get("app").is_none() && start.get("child").is_none()).collect()
    }

    /// Every start of the stand-in desktop app so far, oldest first.
    pub fn app_starts(&self) -> Vec<Value> {
        self.starts().into_iter().filter(|start: &Value| start.get("app").is_some()).collect()
    }

    fn starts(&self) -> Vec<Value> {
        fs::read_to_string(&self.record).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
    }

    /// Closes the stand-in desktop app, as a person closes the window, and waits for its control
    /// port to be free.
    pub fn close_app(&self, control: u16) {
        let pid = self.app_starts().last().and_then(|start| start["pid"].as_u64()).expect("the app was opened");
        kill_hard(pid);
        wait_for("the app to close", || (!port_in_use(control)).then_some(()));
    }

    /// The arguments of the engine's latest start.
    pub fn engine_args(&self) -> Vec<String> {
        let starts = self.engine_starts();
        let latest = starts.last().expect("the engine has started");
        serde_json::from_value(latest["args"].clone()).expect("the engine recorded its arguments")
    }

    /// The folder an app keeps its own settings in on this system, where the hub looks for the
    /// libraries it used recently.
    pub fn app_settings(&self, folder: &str) -> PathBuf {
        let base = if cfg!(windows) {
            self.user.join("AppData").join("Roaming")
        } else if cfg!(target_os = "macos") {
            self.user.join("Library").join("Application Support")
        } else {
            self.user.join(".config")
        };
        base.join(folder)
    }

    fn stop_server(&self, port: u16) {
        let Some(status) = self.status(port) else { return };
        if let Some(mut raw) = self.hub_connection(port) {
            raw.send(&json!({ "jsonrpc": "2.0", "id": "stop", "method": "hub/shutdown" }));
            let _ = raw.answer(&json!("stop"));
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while port_in_use(port) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        // Still there: ended, but only if it is still this test's server, which answers this
        // test's token with the same process id. The port may be another test's by now, and the
        // process id another program's, as Windows gives them out again quickly.
        if let Some(pid) = self.status(port).filter(|now| port_in_use(port) && now["pid"] == status["pid"]).and_then(|now| now["pid"].as_u64()) {
            kill_hard(pid);
        }
    }

    /// The logs and what the bridges said, for a test that failed.
    fn show_what_happened(&self) {
        let mut files: Vec<PathBuf> = fs::read_dir(self.home.join("logs")).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        files.extend(fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_file()));
        files.sort();
        for file in files {
            let text = fs::read_to_string(&file).unwrap_or_default();
            eprintln!("---- {}: {} ----\n{}", self.name, file.display(), text.trim_end());
        }
    }
}

impl Drop for TestHub {
    fn drop(&mut self) {
        for port in std::mem::take(&mut *lock(&self.ports)) {
            self.stop_server(port);
        }
        // The hub never closes a desktop app it opened: that is the person's call. Only one still
        // running is ended, and only if it is that one: an app closed earlier may have given its
        // process id to another test's program by now, as Windows does quickly.
        for start in self.app_starts() {
            if let (Some(pid), Some(started_at)) = (start["pid"].as_u64(), start["startedAt"].as_u64()) {
                if crafthub::proc::running(pid as u32).is_some_and(|now| now.started_at == started_at && started_at != 0) {
                    kill_hard(pid);
                }
            }
        }
        if thread::panicking() {
            self.show_what_happened();
        }
        remove_dir(&self.dir);
    }
}

/// An AI client's session: `crafthub connect` with MCP on its stdio.
pub struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    received: Receiver<Value>,
    /// What arrived while the test was waiting for something else, in order.
    kept: VecDeque<Value>,
    next_id: u64,
}

impl Session {
    pub fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("the session is open");
        writeln!(stdin, "{message}").and_then(|_| stdin.flush()).expect("the bridge reads its input");
    }

    /// Sends a request and returns its id.
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = json!(self.next_id);
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Waits for the first message `wanted` picks and returns it. The others are kept, in order.
    pub fn expect(&mut self, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        if let Some(found) = self.kept.iter().position(&wanted) {
            return self.kept.remove(found).expect("it is there");
        }
        let deadline = Instant::now() + DEADLINE;
        loop {
            match self.received.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(message) if wanted(&message) => return message,
                Ok(message) => self.kept.push_back(message),
                Err(RecvTimeoutError::Timeout) => panic!("timed out waiting for {what}; received meanwhile: {:?}", self.kept),
                Err(RecvTimeoutError::Disconnected) => panic!("the bridge ended while waiting for {what}; received: {:?}", self.kept),
            }
        }
    }

    /// The answer to the request with this id.
    pub fn answer(&mut self, id: &Value) -> Value {
        self.expect(&format!("the answer to request {id}"), |message| message.get("id") == Some(id) && message.get("method").is_none())
    }

    pub fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.request(method, params);
        self.answer(&id)
    }

    /// The MCP handshake. Returns the server's answer to `initialize`.
    pub fn initialize(&mut self, client: &str) -> Value {
        self.initialize_with(client, json!({}))
    }

    /// Initializes, saying what the client can do (`{"sampling": {}}`).
    pub fn initialize_with(&mut self, client: &str, capabilities: Value) -> Value {
        let answer = self
            .call("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": capabilities, "clientInfo": { "name": client, "version": "1.0" } }));
        let result = answer.get("result").cloned().unwrap_or_else(|| panic!("{client} could not initialize: {answer}"));
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        result
    }

    /// Calls a tool and returns its result. Fails the test on an error answer.
    pub fn tool(&mut self, name: &str, arguments: Value) -> Value {
        let answer = self.call("tools/call", json!({ "name": name, "arguments": arguments }));
        answer.get("result").cloned().unwrap_or_else(|| panic!("{name} got an error answer: {answer}"))
    }

    /// Everything that has arrived and not been picked yet, without waiting.
    pub fn unclaimed(&mut self) -> Vec<Value> {
        while let Ok(message) = self.received.try_recv() {
            self.kept.push_back(message);
        }
        self.kept.iter().cloned().collect()
    }

    /// The notifications with this method among those not picked yet.
    pub fn notifications(&mut self, method: &str) -> Vec<Value> {
        self.unclaimed().into_iter().filter(|message| message["method"] == method).collect()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A plain connection to a server, without the bridge.
pub struct Raw {
    reader: BufReader<TcpStream>,
    stream: TcpStream,
}

impl Raw {
    pub fn open(port: u16) -> Option<Raw> {
        let stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(5)).ok()?;
        stream.set_read_timeout(Some(DEADLINE)).ok()?;
        // Each line goes out at once, as the hub's own connections send them.
        stream.set_nodelay(true).ok()?;
        Some(Raw { reader: BufReader::new(stream.try_clone().ok()?), stream })
    }

    /// As [`greet`].
    pub fn greet(&mut self, token: &str) -> bool {
        greet(token, &mut self.reader, &self.stream)
    }

    pub fn send(&mut self, message: &Value) {
        let _ = self.stream.write_all(format!("{message}\n").as_bytes());
    }

    /// The next message, or `None` once the server has closed the connection.
    pub fn read(&mut self) -> Option<Value> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&line).unwrap_or(Value::String(line))),
        }
    }

    /// Every message until the end of the connection, taken in as fast as they come and read then.
    /// `Err` with how many whole ones there were when it was cut instead of closed.
    pub fn rest(&mut self) -> Result<Vec<Value>, usize> {
        let mut said = Vec::new();
        let ended = self.reader.read_to_end(&mut said);
        let messages: Vec<Value> = said.split_inclusive(|byte| *byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect();
        let whole = ended.is_ok() && said.last().is_none_or(|last| *last == b'\n');
        if whole {
            Ok(messages)
        } else {
            Err(messages.len())
        }
    }

    /// The answer with this id, or the server's refusal.
    pub fn answer(&mut self, id: &Value) -> Option<Value> {
        loop {
            let message = self.read()?;
            if message.get("id") == Some(id) || message.get("hub").is_some() {
                return Some(message);
            }
        }
    }
}

impl Drop for Raw {
    /// As the hub ends its own (`Conn`): a program another test starts as this one is made may have
    /// inherited a copy, and would keep the connection open.
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Has the hub register its apps with an AI client of the test's own, instead of the real ones,
/// so that an app turned on is registered somewhere, as the bridge checks before starting a server.
/// Returns that client's settings file.
pub fn use_test_client(hub: &TestHub) -> PathBuf {
    let client_file = hub.user.join("e2e-client").join("mcp.json");
    fs::create_dir_all(client_file.parent().unwrap()).unwrap();
    hub.run(&["clients", "off", "claude-code"]);
    hub.run(&["clients", "add", "e2e", "--file", arg(&client_file)]);
    hub.run(&["clients", "on", "e2e"]);
    client_file
}

/// The servers in a JSON client's settings file: none when there is no file.
pub fn servers_in(file: &Path) -> Value {
    let Ok(text) = fs::read_to_string(file) else { return json!({}) };
    serde_json::from_str::<Value>(&text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))["mcpServers"].clone()
}

/// What `crafthub list <app> --json` says of the app.
pub fn listed(hub: &TestHub, id: &str) -> Value {
    let listed: Value = serde_json::from_str(&hub.run(&["list", id, "--json"])).expect("list --json prints JSON");
    listed[0].clone()
}

/// An app's log (`fake`: its server's; `fake-client`: its bridges').
pub fn log(hub: &TestHub, name: &str) -> String {
    fs::read_to_string(hub.home.join("logs").join(format!("{name}.log"))).unwrap_or_default()
}

/// How many servers the app has had in this test's hub, as its log says: a new one may have the
/// process id of the old.
pub fn server_starts(hub: &TestHub, app: &str) -> usize {
    log(hub, app).lines().filter(|line| line.contains(" started on 127.0.0.1:")).count()
}

/// Calls echo until the session has an answer again: while its bridge reconnects, it is told to come
/// back shortly. The answer may be that its documents went with the server.
pub fn echo_once_back(session: &mut Session) -> Value {
    wait_for("the session to work again", || session.call("tools/call", json!({ "name": "echo", "arguments": { "text": "back" } })).get("result").cloned())
}

/// What the stand-in engine put in a tool's answer.
pub fn content(result: &Value) -> &Value {
    &result["structuredContent"]
}

/// The text of a tool's answer.
pub fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no text in {result}"))
}

pub fn initialize_request(id: Value, client: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": client, "version": "1.0" }
    } })
}

/// The path of a photo library with this name in the test's own `Photos`.
pub fn library(hub: &TestHub, name: &str) -> String {
    arg(&library_at(hub.user.join("Photos").join(name))).to_string()
}

/// A photo library's folder: the hub knows one by its catalog.
pub fn library_at(dir: PathBuf) -> PathBuf {
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("catalog.snap"), "").unwrap();
    dir
}

/// The text of a tool's answer, read as JSON (the hub's library tools answer that way).
pub fn text_json(result: &Value) -> Value {
    let text = result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no text in {result}"));
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

pub fn pid(value: &Value) -> u64 {
    value.as_u64().unwrap_or_else(|| panic!("not a process id: {value}"))
}

/// The process whose id this is, as it is now (see `Process`): taken when the test learns the id,
/// while it surely is the one meant.
pub fn seen(value: &Value) -> Process {
    Process::seen(pid(value))
}

/// A session's first call while another works in the same app is answered with the one-time
/// notice; returns it.
pub fn told_another_is_working(session: &mut Session) -> Value {
    let told = session.tool("echo", json!({ "text": "anyone here?" }));
    assert_eq!(told["isError"], true, "{told}");
    assert!(text(&told).starts_with("Another AI session ("), "{told}");
    told
}

/// The stand-in engine's program at `to` too: a hard link, so that it is never a file just written.
/// On Linux a program can't start while a file it was copied to is still open for writing, and
/// with every test running at once, another test's new process may hold it open a moment.
pub fn place_engine(hub: &TestHub, to: &Path) {
    if fs::hard_link(hub.engine(), to).is_err() {
        fs::copy(hub.engine(), to).unwrap();
        thread::sleep(Duration::from_millis(500));
    }
}

/// Puts the stand-in engine where PdfCraft's tool is installed. ArtCraft's list has the app under
/// `pdfcraft`, with `printcraft` as the id it had before.
pub fn install_pdfcraft(hub: &TestHub) -> PathBuf {
    let program = install_dir(&hub.user, "PdfCraft").join(crafthub::paths::exe_name("pdfcraft-cli"));
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    place_engine(hub, &program);
    program
}

/// Describes a JSON client to the hub, with its settings file there, and enables it if asked.
pub fn add_client(hub: &TestHub, id: &str, file: &Path, enable: bool) {
    fs::create_dir_all(file.parent().expect("a settings file has a folder")).unwrap();
    hub.run(&["clients", "add", id, "--file", arg(file)]);
    if enable {
        hub.run(&["clients", "on", id]);
    }
}

pub fn config_file(hub: &TestHub) -> PathBuf {
    hub.home.join("config.toml")
}

/// The hub's settings, parsed.
pub fn settings(hub: &TestHub) -> toml::Table {
    let text = fs::read_to_string(config_file(hub)).unwrap_or_default();
    text.parse().unwrap_or_else(|e| panic!("the settings don't parse ({e}): {text}"))
}

/// An app's settings, parsed.
pub fn app_settings(hub: &TestHub, id: &str) -> toml::Value {
    settings(hub).get("apps").and_then(|apps| apps.get(id)).cloned().unwrap_or_else(|| panic!("{id} isn't in the settings"))
}

/// Whether `command` is the hub's own program, though perhaps by another path (macOS's temporary
/// folder is behind a link, and Windows may give a short name for it).
pub fn is_hub_program(hub: &TestHub, command: &str) -> bool {
    let real = fs::canonicalize(command).ok();
    real.is_some() && real == fs::canonicalize(hub.program()).ok()
}

pub fn same_folder(a: &Path, b: &Path) -> bool {
    let a = fs::canonicalize(a).ok();
    a.is_some() && a == fs::canonicalize(b).ok()
}

/// The stand-in engine's program name on this system.
pub fn engine_name(hub: &TestHub) -> String {
    hub.engine().file_name().expect("a program has a name").to_string_lossy().into_owned()
}
