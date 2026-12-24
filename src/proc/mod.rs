//! Running other programs: quietly, captured, owned with everything they start, or detached.

use crate::{paths, sync};
#[cfg(windows)]
use std::ffi::c_void;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

/// How long [`run`] lets a program take before it ends it.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(60);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_SUSPENDED: u32 = 0x0000_0004;

/// Keeps a console program from opening a console window when we have none ourselves (Windows).
pub fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(all(test, windows))]
thread_local! {
    /// A pause between a program's start and its job, as a busy machine can make one: tests only.
    static PAUSE_BEFORE_JOB: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

#[derive(Default)]
pub struct Output {
    pub ok: bool,
    pub stdout: String,
    /// stdout and stderr together, trimmed.
    pub text: String,
}

/// Runs a program to the end and captures what it printed, giving it [`RUN_TIMEOUT`].
pub fn run<S: AsRef<std::ffi::OsStr>>(program: &Path, args: &[S]) -> Output {
    run_for(program, args, RUN_TIMEOUT)
}

/// Runs a program to the end and captures what it printed. One still running after `timeout` is
/// ended, with everything it started, and the run fails saying so: a program that hangs (a tool
/// that waits for something, an app started by mistake) never holds the hub up or stays behind.
pub fn run_for<S: AsRef<std::ffi::OsStr>>(program: &Path, args: &[S], timeout: Duration) -> Output {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut owned = match Owned::spawn(quiet(&mut command)) {
        Ok(owned) => owned,
        Err(e) => return Output { ok: false, stdout: String::new(), text: e.to_string() },
    };
    let stdout = read_all(owned.child.stdout.take());
    let stderr = read_all(owned.child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match owned.child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => break None,
        }
    };
    // What it started and left running ends with it, as everything the hub starts does.
    owned.end_tree();
    let Some(status) = status else {
        let _ = owned.child.wait();
        let name = paths::file_name(program);
        return Output { ok: false, stdout: String::new(), text: format!("{name} did not finish within {}: it was ended", crate::timefmt::span(timeout)) };
    };
    let (stdout, stderr) = (stdout.text(), stderr.text());
    let text = format!("{stdout}{stderr}").trim().to_string();
    Output { ok: status.success(), stdout, text }
}

/// What a program prints on a pipe, as it comes.
struct Printed {
    bytes: Arc<Mutex<Vec<u8>>>,
    /// Hung up at the end of the pipe.
    reading: mpsc::Receiver<()>,
}

/// Reads a pipe to its end on a thread of its own, so a program that fills one pipe can't block on
/// it while the other is read.
fn read_all(pipe: Option<impl Read + Send + 'static>) -> Printed {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let (until_the_end, reading) = mpsc::channel();
    if let Some(mut pipe) = pipe {
        let bytes = Arc::clone(&bytes);
        thread::spawn(move || {
            let _until_the_end: mpsc::Sender<()> = until_the_end;
            let mut chunk = [0; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => sync::lock(&bytes).extend_from_slice(&chunk[..read]),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });
    }
    Printed { bytes, reading }
}

impl Printed {
    /// What it printed, once it has ended. Its pipe ends then too, unless something it left behind
    /// still holds it: that isn't waited for past a moment, and what came by then is what there is.
    fn text(&self) -> String {
        let _ = self.reading.recv_timeout(Duration::from_secs(2));
        String::from_utf8_lossy(&sync::lock(&self.bytes)).into_owned()
    }
}

/// A program the hub runs and owns, with every program it starts: they end together. On Unix it
/// leads a process group of its own (on Linux the system also ends it if the thread that started
/// it ends); on Windows it runs in a job that the system ends with everything in it once the hub
/// lets the job go, which it does when it ends, however it ends. On Windows it starts paused, and
/// runs only once it is in its job, so nothing it starts can begin outside it.
pub struct Owned {
    pub child: Child,
    #[cfg(windows)]
    job: Option<job::Job>,
}

/// Held by each thread that starts an owned program, until the program is ours, and by [`exit`].
static STARTING: RwLock<()> = RwLock::new(());

/// Ends this program, once every program it is starting is its own and so ends with it, and starts
/// no more. (On Windows one that isn't yet is paused, and nobody else would ever let it run: it would
/// stay for good, with its file in use.)
pub fn exit(code: i32) -> ! {
    let _none_starting = sync::write(&STARTING);
    #[allow(clippy::disallowed_methods, reason = "nothing is being started now")]
    std::process::exit(code)
}

impl Owned {
    pub fn spawn(command: &mut Command) -> io::Result<Owned> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // SAFETY: setpgid and prctl are async-signal-safe and touch nothing of ours.
            unsafe {
                command.pre_exec(|| {
                    if libc::setpgid(0, 0) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    #[cfg(target_os = "linux")]
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
        }
        // Without a console window, as `quiet` (every owned program is started quietly), and
        // paused until it is in its job.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let _starting = sync::read(&STARTING);
        #[allow(unused_mut)]
        let mut child = command.spawn()?;
        #[cfg(windows)]
        {
            #[cfg(test)]
            thread::sleep(PAUSE_BEFORE_JOB.with(std::cell::Cell::get));
            let job = job::Job::holding(&child).ok();
            if let Err(e) = job::resume(&child) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            Ok(Owned { child, job })
        }
        #[cfg(not(windows))]
        Ok(Owned { child })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// The programs it started that are still running, by process id, not itself: those in its
    /// job on Windows, in its process group on Unix.
    pub fn started(&self) -> Vec<u32> {
        let own = self.id();
        #[cfg(windows)]
        let all = self.job.as_ref().map(job::Job::members).unwrap_or_default();
        #[cfg(unix)]
        let all = group_members(own);
        all.into_iter().filter(|pid| *pid != own).collect()
    }

    /// Whether everything it starts ends with it: always on Unix (its process group), on Windows
    /// when its job could be made.
    pub fn contained(&self) -> bool {
        #[cfg(windows)]
        return self.job.is_some();
        #[cfg(not(windows))]
        true
    }

    /// Ends the program and every program it started, at once.
    pub fn end_tree(&mut self) {
        #[cfg(unix)]
        {
            // The group is the leader's process id. Asked while the leader isn't reaped yet (or,
            // after, while its group still has members), so the number is still ours.
            let group = self.child.id() as libc::pid_t;
            // SAFETY: plain values; a group that is gone gives ESRCH.
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.end();
        }
        let _ = self.child.kill();
    }

    /// Whether the program has ended: `Some` with its exit code (`None` inside when it has none)
    /// once it has, without waiting.
    pub fn exited(&mut self) -> Option<Option<i32>> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(status.code()),
            Ok(None) => None,
            Err(_) => Some(None),
        }
    }

    /// Gives the program `grace` to end, ends it (with everything it started) if it hasn't, and
    /// ends what it left behind if it has. Returns its exit code.
    pub fn finish(mut self, grace: Duration) -> Option<i32> {
        let deadline = Instant::now() + grace;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => break None,
            }
        };
        self.end_tree();
        let status = status.or_else(|| self.child.wait().ok());
        status.and_then(|status| status.code())
    }
}

#[cfg(windows)]
mod job;

/// A running program, as the panel shows it: its name, the memory it holds and when it started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    /// The program's file name, without its folder.
    pub name: String,
    /// The memory it holds now (its resident set, or working set on Windows), in bytes.
    pub memory: u64,
    /// When it started, in seconds since the epoch; 0 when the system doesn't say.
    pub started_at: u64,
}

/// What a running program is, or `None` when it has ended or can't be looked at.
pub fn running(pid: u32) -> Option<Running> {
    os::running(pid)
}

/// When the process under this id started, as finely as the system says, in a unit of its own
/// (hundreds of nanoseconds on Windows, clock ticks on Linux, microseconds on macOS): to tell it
/// from a later process given the same id, as Windows does within a second. `None` when nothing
/// runs under the id (a program that has ended isn't running, also while its parent still holds
/// it), or it can't be looked at. Asked of the system directly, so it answers at once.
pub fn start_mark(pid: u32) -> Option<u64> {
    os::start_mark(pid)
}

/// The processes in a process group (the leader's id), the leader too.
#[cfg(unix)]
pub(crate) fn group_members(group: u32) -> Vec<u32> {
    os::group_members(group)
}

/// The session a process is in (`setsid`), if it is there.
#[cfg(unix)]
pub(crate) fn session_of(pid: u32) -> Option<u32> {
    // SAFETY: a plain value; it fails for a process that isn't there.
    let session = unsafe { libc::getsid(pid as libc::pid_t) };
    u32::try_from(session).ok().filter(|session| *session > 0)
}

/// What tells this run of the system from the others: another one each time it starts.
#[cfg(unix)]
pub(crate) fn boot_id() -> Option<String> {
    os::boot_id()
}

#[cfg(windows)]
#[path = "os_windows.rs"]
mod os;

#[cfg(target_os = "linux")]
#[path = "os_linux.rs"]
mod os;

#[cfg(target_os = "macos")]
#[path = "os_macos.rs"]
mod os;

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
#[path = "os_other.rs"]
mod os;

/// A command line for people to read, and to compare two commands with.
pub fn display_command(args: &[String]) -> String {
    args.iter()
        .map(|a| if a.is_empty() || a.contains([' ', '\t', '"']) { format!("\"{}\"", a.replace('"', "\\\"")) } else { a.clone() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Starts a program that outlives us and shares nothing with us: no console, no stdio, its own
/// process group.
pub fn spawn_detached(program: &Path, args: &[String]) -> io::Result<Detached> {
    spawn_detached_in(program, args, &[], &crate::paths::hub_home())
}

/// Opens a desktop app the way [`spawn_detached`] starts a program, in the app's own folder.
pub fn open_app(program: &Path, args: &[String], env: &[(String, String)]) -> io::Result<()> {
    let folder = program.parent().filter(|dir| dir.is_dir()).map_or_else(crate::paths::hub_home, Path::to_path_buf);
    spawn_detached_in(program, args, env, &folder).map(|_| ())
}

fn spawn_detached_in(program: &Path, args: &[String], env: &[(String, String)], dir: &Path) -> io::Result<Detached> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.envs(env.iter().map(|(name, value)| (name, value)));
    // As a full path: given from the current folder, it would be another one from `dir`.
    if std::env::var_os("CRAFTHUB_HOME").is_some() {
        command.env("CRAFTHUB_HOME", crate::paths::hub_home());
    }
    if dir.is_dir() {
        command.current_dir(dir);
    }
    Ok(Detached(Some(detach(command)?)))
}

/// A program started on its own, which goes on after whoever started it.
pub struct Detached(Option<Child>);

impl Detached {
    /// Whether it has ended.
    pub fn ended(&mut self) -> bool {
        self.0.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(Some(_))))
    }

    #[cfg(test)]
    pub(crate) fn id(&self) -> u32 {
        self.0.as_ref().map_or(0, Child::id)
    }
}

#[cfg(unix)]
impl Drop for Detached {
    /// If it ends while we are still running, someone has to take note of it.
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

/// Whether a program by this file name is running. The system is asked directly: `tasklist` takes
/// a second, and on a busy computer many, while the app's first call waits; `pgrep` takes the name
/// for a pattern, and on macOS leaves out the programs that started it.
pub fn is_running(file_name: &str) -> bool {
    os::is_running(file_name)
}

/// Whether `kept`, a program's name of which the system keeps at most so many bytes, is this file's.
#[cfg(any(unix, test))]
fn is_name_of(kept: &[u8], file_name: &str, at_most: usize) -> bool {
    kept == &file_name.as_bytes()[..file_name.len().min(at_most)]
}

#[cfg(windows)]
fn detach(mut command: Command) -> io::Result<Child> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    keep_std_handles_private();
    // Out of the client's job object when it allows that, so closing the client doesn't take the server along.
    let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    match command.creation_flags(base | CREATE_BREAKAWAY_FROM_JOB).spawn() {
        Ok(child) => Ok(child),
        Err(_) => command.creation_flags(base).spawn(),
    }
}

#[cfg(windows)]
const HANDLE_FLAG_INHERIT: u32 = 1;

#[cfg(windows)]
extern "system" {
    fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
}

/// Children inherit every inheritable handle, and ours include the pipes the AI client talks to us
/// through: a server holding those open would keep the client waiting after we exit.
#[cfg(windows)]
fn keep_std_handles_private() {
    extern "system" {
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
    }
    const STD_HANDLES: [i32; 3] = [-10, -11, -12];
    for std_handle in STD_HANDLES {
        // SAFETY: both calls take plain values and fail harmlessly on a handle that isn't valid.
        unsafe {
            let handle = GetStdHandle(std_handle as u32);
            if !handle.is_null() && handle as isize != -1 {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

#[cfg(unix)]
fn detach(mut command: Command) -> io::Result<Child> {
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid is async-signal-safe and touches nothing of ours.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command.spawn()
}

/// A running program as it was seen, told apart from another that is given its number once it has
/// ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub pid: u32,
    /// Its [`start_mark`].
    started: u64,
}

impl Seen {
    /// The program with this number, if it runs.
    pub fn now(pid: u32) -> Option<Seen> {
        start_mark(pid).map(|started| Seen { pid, started })
    }

    pub fn runs(&self) -> bool {
        Seen::now(self.pid) == Some(*self)
    }

    /// Ends it, if it still runs, for a server that doesn't answer a shutdown request. On Unix it
    /// is asked first (SIGTERM), so a server stops its engines, and ended after 3 seconds if it is
    /// still there; on Windows it is ended at once, and its engines with it (they run in jobs it
    /// holds).
    pub fn end(&self) {
        #[cfg(windows)]
        os::end(self.pid, self.started);
        #[cfg(unix)]
        {
            let tell = |signal| {
                if self.runs() {
                    // SAFETY: plain values.
                    unsafe {
                        libc::kill(self.pid as libc::pid_t, signal);
                    }
                }
            };
            tell(libc::SIGTERM);
            let deadline = Instant::now() + Duration::from_secs(3);
            while self.runs() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(50));
            }
            tell(libc::SIGKILL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_only_what_needs_it() {
        let cmd = vec!["C:\\Program Files\\X\\x-cli.exe".to_string(), "mcp".to_string(), "--headless".to_string()];
        assert_eq!(display_command(&cmd), "\"C:\\Program Files\\X\\x-cli.exe\" mcp --headless");
    }

    /// A shell running a program that sleeps for `secs`, in the background, then waiting for it:
    /// a program that starts another and hangs.
    fn hanging(secs: u32) -> (std::path::PathBuf, Vec<String>) {
        if cfg!(windows) {
            ("cmd".into(), vec!["/C".into(), format!("ping -n {} 127.0.0.1 > nul", secs + 1)])
        } else {
            ("sh".into(), vec!["-c".into(), format!("sleep {secs} & wait")])
        }
    }

    /// A program that goes on for a minute, and starts no other that would stay behind.
    fn waiting() -> (std::path::PathBuf, Vec<String>) {
        if cfg!(windows) {
            ("ping".into(), ["-n", "61", "127.0.0.1"].map(String::from).to_vec())
        } else {
            ("sleep".into(), vec!["60".into()])
        }
    }

    #[test]
    fn a_program_is_ended_only_as_the_one_that_was_seen() {
        let (program, args) = waiting();
        let mut child = quiet(Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())).spawn().unwrap();
        let seen = Seen::now(child.id()).unwrap();
        // Another one had its number before.
        let before = Seen { started: seen.started - 1, ..seen };
        before.end();
        assert!(seen.runs() && !before.runs(), "it isn't the one that was seen");
        assert!(child.try_wait().unwrap().is_none());
        seen.end();
        let deadline = Instant::now() + Duration::from_secs(10);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "it still runs");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!seen.runs());
        assert_eq!(Seen::now(seen.pid).filter(|now| *now == seen), None);
    }

    #[test]
    fn a_program_started_on_its_own_is_known_to_have_ended() {
        let (program, args) = waiting();
        let mut long = spawn_detached(&program, &args).unwrap();
        assert!(!long.ended());
        Seen::now(long.id()).unwrap().end();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !long.ended() {
            assert!(Instant::now() < deadline, "it isn't known to have ended");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_program_that_hangs_is_ended_with_what_it_started() {
        let (program, args) = hanging(60);
        let began = Instant::now();
        let out = run_for(&program, &args, Duration::from_millis(500));
        assert!(!out.ok);
        assert!(out.text.contains("did not finish within 500 ms: it was ended"), "{}", out.text);
        assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
    }

    #[test]
    fn a_program_that_ends_in_time_says_what_it_printed() {
        let (program, args) = if cfg!(windows) { ("cmd", vec!["/C", "echo hello"]) } else { ("sh", vec!["-c", "echo hello"]) };
        let out = run_for(Path::new(program), &args, Duration::from_secs(20));
        assert!(out.ok, "{}", out.text);
        assert_eq!(out.stdout.trim(), "hello");
    }

    /// A helper it started, out of reach of what ends its other programs, keeps its output open.
    #[test]
    fn what_a_program_printed_is_there_though_something_still_holds_its_pipe() {
        let (pipe, mut held) = std::io::pipe().unwrap();
        let printed = read_all(Some(pipe));
        std::io::Write::write_all(&mut held, b"figcraft-cli 0.21.0\n").unwrap();
        let began = Instant::now();
        assert_eq!(printed.text(), "figcraft-cli 0.21.0\n");
        assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
        drop(held);
        assert_eq!(printed.text(), "figcraft-cli 0.21.0\n");
    }

    #[test]
    fn a_running_program_is_found_by_its_file_name() {
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert!(is_running(&me), "{me} runs this test");
        assert!(!is_running("no-such-craft.exe"));
        assert!(!is_running(&me[1..]), "the whole name");
        if cfg!(windows) {
            assert!(is_running(&me.to_uppercase()), "on Windows, whatever the case");
        }
    }

    #[test]
    fn a_name_longer_than_the_system_keeps_is_known_by_its_start() {
        let long = "texturecraft-desktop";
        assert!(is_name_of(b"texturecraft-de", long, 15));
        assert!(is_name_of(long.as_bytes(), long, 31));
        assert!(!is_name_of(b"texturecraft-de", long, 31), "all of it is kept: that is another program");
        assert!(!is_name_of(b"texturecraft", long, 15));
        assert!(!is_name_of(b"", long, 15));
    }

    /// Its handle, or on Unix its entry until it is reaped, is still there: that is no program running.
    #[test]
    fn a_program_that_has_ended_is_not_running_while_its_parent_still_holds_it() {
        let (program, args) = if cfg!(windows) { ("cmd", vec!["/C", "exit 0"]) } else { ("sh", vec!["-c", "exit 0"]) };
        let mut child = quiet(&mut Command::new(program)).args(args).stdin(Stdio::null()).stdout(Stdio::null()).spawn().expect("the shell starts");
        let gone = (0..200).any(|_| {
            thread::sleep(Duration::from_millis(50));
            start_mark(child.id()).is_none()
        });
        let _ = child.wait();
        assert!(gone, "the program {} has ended and still counts as running", child.id());
        assert!(start_mark(std::process::id()).is_some(), "this test runs");
    }

    #[test]
    fn an_owned_program_ends_with_every_program_it_started() {
        let (program, args) = hanging(60);
        let mut command = Command::new(&program);
        command.args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut owned = Owned::spawn(quiet(&mut command)).expect("the shell starts");
        let leader = owned.id();
        // The sleeping program it started, found by its parent.
        let started = (0..100)
            .find_map(|_| {
                thread::sleep(Duration::from_millis(50));
                children_of(leader).into_iter().next()
            })
            .expect("the shell starts its program");
        owned.end_tree();
        let _ = owned.child.wait();
        let gone = (0..200).any(|_| {
            thread::sleep(Duration::from_millis(50));
            start_mark(started).is_none()
        });
        assert!(gone, "the program {started} started by {leader} is still running");
    }

    /// A program that starts another at once has it in its job, also when the hub is slow to put
    /// it there, as on a busy machine: it starts paused, and runs only once it is in its job.
    #[cfg(windows)]
    #[test]
    fn what_an_owned_program_starts_at_once_is_in_its_job() {
        let (program, args) = hanging(60);
        let mut command = Command::new(&program);
        command.args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        PAUSE_BEFORE_JOB.with(|pause| pause.set(Duration::from_millis(800)));
        let spawned = Owned::spawn(quiet(&mut command));
        PAUSE_BEFORE_JOB.with(|pause| pause.set(Duration::ZERO));
        let mut owned = spawned.expect("the shell starts");
        let started = (0..100)
            .find_map(|_| {
                thread::sleep(Duration::from_millis(50));
                children_of(owned.id()).into_iter().next()
            })
            .expect("the shell starts its program");
        let in_job = owned.started();
        owned.end_tree();
        let _ = owned.child.wait();
        assert!(in_job.contains(&started), "the program {started} began outside the job, which holds {in_job:?}");
        let gone = (0..200).any(|_| {
            thread::sleep(Duration::from_millis(50));
            start_mark(started).is_none()
        });
        assert!(gone, "the program {started} is still running");
    }

    /// A server told to stop as it starts its engine: the engine, paused until it is in its job, would
    /// stay so for good, with its program's file in use. The test starts itself again to be the server.
    #[cfg(windows)]
    #[test]
    fn a_program_being_started_as_we_end_ends_with_us() {
        const ENDING: &str = "CRAFTHUB_TEST_ENDS_AS_IT_STARTS";
        if std::env::var_os(ENDING).is_some() {
            thread::spawn(|| {
                let (program, args) = hanging(60);
                PAUSE_BEFORE_JOB.with(|pause| pause.set(Duration::from_secs(3)));
                let started = Owned::spawn(quiet(Command::new(program).args(args)));
                thread::sleep(Duration::from_secs(60));
                drop(started);
            });
            thread::sleep(Duration::from_secs(1));
            exit(0);
        }
        let mut ending = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "proc::tests::a_program_being_started_as_we_end_ends_with_us"])
            .env(ENDING, "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        ending.wait().unwrap();
        let mut left = Vec::new();
        let gone = (0..10).any(|_| {
            left = children_of(ending.id());
            left.is_empty()
        });
        left.iter().filter_map(|pid| Seen::now(*pid)).for_each(|program| program.end());
        assert!(gone, "left behind: {left:?}");
    }

    #[test]
    fn an_owned_program_lists_the_programs_it_started_with_what_they_are() {
        let (program, args) = hanging(60);
        let mut command = Command::new(&program);
        command.args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut owned = Owned::spawn(quiet(&mut command)).expect("the shell starts");
        // The program it starts shows up among those it started, with its name and memory.
        let helper = if cfg!(windows) { "ping" } else { "sleep" };
        let found = (0..100).find_map(|_| {
            thread::sleep(Duration::from_millis(50));
            owned.started().into_iter().filter_map(running).find(|program| program.name.to_lowercase().starts_with(helper) && program.memory > 0)
        });
        let me = running(std::process::id()).expect("this test runs");
        owned.end_tree();
        let _ = owned.child.wait();
        let found = found.expect("the program it started is listed, with its memory");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("after 1970").as_secs();
        assert!(found.started_at <= now && found.started_at + 120 > now, "{found:?}");
        assert!(me.memory > 0 && !me.name.is_empty(), "{me:?}");
    }

    /// The processes whose parent is `pid`.
    fn children_of(pid: u32) -> Vec<u32> {
        if cfg!(windows) {
            let filter = format!("(Get-CimInstance Win32_Process -Filter 'ParentProcessId={pid}' | Where-Object Name -ne 'conhost.exe').ProcessId");
            let out = run_for(Path::new("powershell"), &["-NoProfile", "-Command", filter.as_str()], Duration::from_secs(30));
            out.stdout.split_whitespace().filter_map(|id| id.parse().ok()).collect()
        } else {
            let out = run_for(Path::new("ps"), &["-A", "-o", "pid=,ppid="], Duration::from_secs(10));
            out.stdout
                .lines()
                .filter_map(|line| {
                    let mut fields = line.split_whitespace().filter_map(|field| field.parse::<u32>().ok());
                    let (child, parent) = (fields.next()?, fields.next()?);
                    (parent == pid).then_some(child)
                })
                .collect()
        }
    }
}
