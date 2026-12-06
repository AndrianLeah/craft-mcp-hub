//! Running other programs: quietly, captured, owned with everything they start, or detached.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// How long [`run`] lets a program take before it ends it.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(60);

/// Keeps a console program from opening a console window when we have none ourselves (Windows).
pub fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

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
        let name = program.file_name().map_or_else(|| program.display().to_string(), |name| name.to_string_lossy().into_owned());
        return Output { ok: false, stdout: String::new(), text: format!("{name} did not finish within {}: it was ended", crate::timefmt::span(timeout)) };
    };
    // Its output is what came by then; a pipe still held open somewhere is not waited for.
    let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(200));
    let stdout = String::from_utf8_lossy(&stdout.recv_timeout(left).unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&stderr.recv_timeout(Duration::from_millis(200)).unwrap_or_default()).into_owned();
    let text = format!("{stdout}{stderr}").trim().to_string();
    Output { ok: status.success(), stdout, text }
}

/// Reads a pipe to its end on a thread of its own, so a program that fills one pipe can't block on
/// it while the other is read.
fn read_all(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (done, read) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = done.send(bytes);
    });
    read
}

/// A program the hub runs and owns, with every program it starts: they end together. On Unix it
/// leads a process group of its own (on Linux the system also ends it if the thread that started
/// it ends); on Windows it runs in a job that the system ends with everything in it once the hub
/// lets the job go, which it does when it ends, however it ends.
pub struct Owned {
    pub child: Child,
    #[cfg(windows)]
    job: Option<job::Job>,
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
        let child = command.spawn()?;
        #[cfg(windows)]
        {
            // Between its start and here it can't have started much: an engine starts its helpers
            // later, while it works.
            let job = job::Job::holding(&child).ok();
            Ok(Owned { child, job })
        }
        #[cfg(not(windows))]
        Ok(Owned { child })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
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
mod job {
    //! A Windows job that ends everything in it when its last handle closes.
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimits {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        counts: [u64; 6],
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

    extern "system" {
        fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *mut c_void, length: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn TerminateJobObject(job: *mut c_void, exit_code: u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub struct Job(*mut c_void);

    // SAFETY: a job handle is a kernel handle, usable from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        /// A new job ending everything in it when it is let go, with the process in it (and every
        /// process it starts from now on).
        pub fn holding(child: &Child) -> io::Result<Job> {
            // SAFETY: each call takes plain values or a pointer to a live local; failures are
            // checked, and the handle is closed by Drop.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = Job(handle);
                let mut limits = ExtendedLimits::default();
                limits.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = std::mem::size_of::<ExtendedLimits>() as u32;
                if SetInformationJobObject(handle, JOB_OBJECT_EXTENDED_LIMIT_INFORMATION, (&mut limits as *mut ExtendedLimits).cast(), size) == 0 {
                    return Err(io::Error::last_os_error());
                }
                if AssignProcessToJobObject(handle, child.as_raw_handle().cast()) == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }

        pub fn end(&self) {
            // SAFETY: our own open handle.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: our own open handle, closed once; the system ends what is still in the job.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// A command line for people to read, and to compare two commands with.
pub fn display_command(args: &[String]) -> String {
    args.iter()
        .map(|a| if a.is_empty() || a.contains([' ', '\t', '"']) { format!("\"{}\"", a.replace('"', "\\\"")) } else { a.clone() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Starts a program that outlives us and shares nothing with us: no console, no stdio, its own
/// process group.
pub fn spawn_detached(program: &Path, args: &[String]) -> io::Result<()> {
    spawn_detached_in(program, args, &crate::paths::hub_home())
}

/// Opens a desktop app the way [`spawn_detached`] starts a program, in the app's own folder.
pub fn open_app(program: &Path, args: &[String]) -> io::Result<()> {
    let folder = program.parent().filter(|dir| dir.is_dir()).map_or_else(crate::paths::hub_home, Path::to_path_buf);
    spawn_detached_in(program, args, &folder)
}

fn spawn_detached_in(program: &Path, args: &[String], dir: &Path) -> io::Result<()> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if dir.is_dir() {
        command.current_dir(dir);
    }
    detach(command)
}

/// Whether a program by this file name is running, as far as the system's process list tells.
pub fn is_running(file_name: &str) -> bool {
    if cfg!(windows) {
        let filter = format!("IMAGENAME eq {file_name}");
        let listed = run(Path::new("tasklist"), &["/FI", filter.as_str(), "/NH"]);
        listed.ok && listed.stdout.to_ascii_lowercase().contains(&file_name.to_ascii_lowercase())
    } else {
        // `pgrep -x` matches the first 15 characters of the name on Linux.
        let short: String = file_name.chars().take(15).collect();
        run(Path::new("pgrep"), &["-x", short.as_str()]).ok
    }
}

#[cfg(windows)]
fn detach(mut command: Command) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    keep_std_handles_private();
    // Out of the client's job object when it allows that, so closing the client doesn't take the server along.
    let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    match command.creation_flags(base | CREATE_BREAKAWAY_FROM_JOB).spawn() {
        Ok(_) => Ok(()),
        Err(_) => command.creation_flags(base).spawn().map(|_| ()),
    }
}

/// Children inherit every inheritable handle, and ours include the pipes the AI client talks to us
/// through: a server holding those open would keep the client waiting after we exit.
#[cfg(windows)]
fn keep_std_handles_private() {
    use std::ffi::c_void;
    extern "system" {
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
        fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 1;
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
fn detach(mut command: Command) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid is async-signal-safe and touches nothing of ours.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    // Reap it if it ends while we are still running.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Ends a process by id, for a server that doesn't answer a shutdown request. On Unix it is asked
/// first (SIGTERM), so a server stops its engines, and ended after 3 seconds if it is still there;
/// on Windows it is ended at once, and its engines with it (they run in jobs it holds).
pub fn kill(pid: u32) {
    #[cfg(unix)]
    {
        let pid = pid as libc::pid_t;
        // SAFETY: plain values; signal 0 only asks whether the process is there.
        unsafe {
            libc::kill(pid, libc::SIGTERM);
            let deadline = Instant::now() + Duration::from_secs(3);
            while libc::kill(pid, 0) == 0 && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(50));
            }
            libc::kill(pid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let pid = pid.to_string();
        let _ = quiet(Command::new("taskkill").args(["/F", "/PID", &pid]).stdout(Stdio::null()).stderr(Stdio::null())).status();
    }
}

/// Whether a process by this id is running (a Unix process that ended but isn't reaped yet isn't).
pub fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let out = run_for(Path::new("ps"), &["-o", "stat=", "-p", &pid.to_string()], Duration::from_secs(10));
        out.ok && !out.stdout.trim().is_empty() && !out.stdout.trim().starts_with('Z')
    }
    #[cfg(windows)]
    {
        let filter = format!("PID eq {pid}");
        let listed = run_for(Path::new("tasklist"), &["/FI", filter.as_str(), "/NH", "/FO", "CSV"], Duration::from_secs(10));
        listed.ok && listed.stdout.contains(&format!("\"{pid}\""))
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
            !alive(started)
        });
        assert!(gone, "the program {started} started by {leader} is still running");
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
