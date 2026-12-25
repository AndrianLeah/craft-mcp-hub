//! What the tests of the library, of the panel and the end-to-end ones share. Each of the three is
//! a program of its own, and takes this file in as a module.

// Each uses a part of it.
#![allow(dead_code)]

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// An empty folder of a test's own, deleted when the test is done with it, also when it fails.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let nth = MADE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("crafthub-test-{name}-{}-{nth}", std::process::id()));
        // One left by a run that was stopped halfway, whose process had the same id.
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a folder for the test");
        Folder(dir)
    }
}

impl Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Gives a program started for a test a computer of its own: the hub's folder is `hub`, the home
/// folder and all that is found from it `user`, and no app or AI client is installed. Whatever runs
/// the hub or the panel for a test takes its environment from here, so that none reaches this
/// computer's. (On Linux, an app a package has put in `/usr/bin` is still found on PATH.)
pub fn isolate<'a>(command: &'a mut Command, hub: &Path, user: &Path) -> &'a mut Command {
    let system = system_root(user);
    command
        .env("CRAFTHUB_HOME", hub)
        .env("CRAFTHUB_TEST_ROOT", &system)
        .env("HOME", user)
        .env("USERPROFILE", user)
        .env("APPDATA", user.join("AppData").join("Roaming"))
        .env("LOCALAPPDATA", user.join("AppData").join("Local"))
        .env("XDG_CONFIG_HOME", user.join(".config"))
        .env("XDG_DATA_HOME", user.join(".local").join("share"))
        .env("XDG_CACHE_HOME", user.join(".cache"))
        .env("CLAUDE_CONFIG_DIR", user.join(".claude"))
        .env("CODEX_HOME", user.join(".codex"))
        .env("GEMINI_CLI_HOME", user)
        .env("COPILOT_HOME", user.join(".copilot"))
        .env("CRAFTHUB_NO_UPDATE_CHECK", "1")
        .env("PATH", system_path());
    for programs in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        command.env(programs, system.join("Program Files"));
    }
    for unset in ["FLATPAK_XDG_CONFIG_HOME", "CRAFTHUB_CLAUDE", "CRAFTHUB_INSTALL_DIR", "CRAFTHUB_START_DEADLINE_MS"] {
        command.env_remove(unset);
    }
    command
}

/// The folder that stands before the places every computer has (`/Applications`, `/opt`) for a
/// program given `user` by [`isolate`].
fn system_root(user: &Path) -> PathBuf {
    user.join("system")
}

/// Where the programs of the app called `name` are installed, for a program given `user` by
/// [`isolate`].
pub fn install_dir(user: &Path, name: &str) -> PathBuf {
    let system = system_root(user);
    if cfg!(windows) {
        system.join("Program Files").join(name)
    } else if cfg!(target_os = "macos") {
        system.join("Applications").join(format!("{name}.app")).join("Contents").join("MacOS")
    } else {
        system.join("opt").join(name)
    }
}

/// A PATH with the system's own programs only.
fn system_path() -> std::ffi::OsString {
    let folders: Vec<PathBuf> = match std::env::var_os("SystemRoot").filter(|_| cfg!(windows)).map(PathBuf::from) {
        Some(windows) => {
            let system = windows.join("System32");
            vec![system.clone(), windows, system.join("Wbem"), system.join("WindowsPowerShell").join("v1.0")]
        }
        None => ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from).to_vec(),
    };
    std::env::join_paths(folders).expect("the system's folders make a PATH")
}

/// Whether `free`, a look at a port that something has just let go of, finds it so. It is given a
/// moment, a long one as a busy computer is slow: except on Windows, a program that is being started
/// has a copy of all its parent has open until it runs, so of the port too when another test starts
/// one just then (seen on macOS and Linux, 2026-12-24). On Windows only a session's bridge that looks
/// for its server has the port, for an instant. So this doesn't tell whether a command came back
/// before its server had gone: `turning_an_app_off_ends_every_engine_and_what_they_started` does.
pub fn once_let_go_of(mut free: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(if cfg!(windows) { 1 } else { 10 });
    loop {
        if free() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// A program held where it has a copy of all that is open here, and doesn't run yet: what each
/// program is for an instant as it is started, except on Windows.
#[cfg(unix)]
pub struct Starting {
    here: std::os::unix::net::UnixStream,
    started: thread::JoinHandle<std::io::Result<std::process::ExitStatus>>,
}

#[cfg(unix)]
impl Starting {
    pub fn new() -> Starting {
        use std::io::{Read, Write};
        use std::os::unix::{net::UnixStream, process::CommandExt};

        let (mut here, mut there) = UnixStream::pair().expect("a pair of connections");
        // Were it never told to run, it wouldn't stay for good.
        there.set_read_timeout(Some(Duration::from_secs(10))).expect("a time to wait");
        let mut program = Command::new("true");
        // SAFETY: it only writes and reads, which are async-signal-safe.
        unsafe {
            program.pre_exec(move || {
                there.write_all(b"x")?;
                there.read_exact(&mut [0])
            });
        }
        let started = thread::spawn(move || program.status());
        here.read_exact(&mut [0]).expect("it is being started");
        Starting { here, started }
    }

    /// Lets it run, which closes its copies, and waits for it to end.
    pub fn run(mut self) {
        std::io::Write::write_all(&mut self.here, b"x").expect("it waits to be told");
        assert!(self.started.join().expect("it was started").is_ok_and(|status| status.success()));
    }
}

/// Makes `link`, a link that leads to the folder `to`.
pub fn link_to(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).expect("a link can be made");
    // Of the kind anybody may make there.
    #[cfg(windows)]
    assert!(Command::new("cmd").args(["/c", "mklink", "/J"]).args([link, to]).output().expect("cmd runs").status.success());
}

/// Closes a folder to the user the tests run as, until what it returns is called.
pub fn close_to_me(dir: &Path) -> impl FnOnce() + '_ {
    #[cfg(unix)]
    let set = move |mode| {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).expect("the folder's mode can be set");
    };
    #[cfg(unix)]
    set(0o000);
    #[cfg(windows)]
    let me = std::env::var("USERNAME").expect("the user's name");
    #[cfg(windows)]
    icacls(dir, &["/deny", &format!("{me}:(RD)")]);
    move || {
        #[cfg(unix)]
        set(0o700);
        #[cfg(windows)]
        icacls(dir, &["/remove:d", &me]);
    }
}

/// The computer's guests, by their number, as `icacls` takes it: for the tests, those who have no
/// business in the hub's folder. In an access list written as text they are `BG`.
#[cfg(windows)]
pub const GUESTS: &str = "*S-1-5-32-546";

/// Changes who may use a file or a folder, with Windows' own program for it.
#[cfg(windows)]
pub fn icacls(path: &Path, change: &[&str]) {
    let out = Command::new("icacls").arg(path).args(change).output().expect("icacls runs");
    assert!(out.status.success(), "icacls {} {change:?}: {}", path.display(), String::from_utf8_lossy(&out.stderr));
}

/// Who may use a file or a folder, as Windows writes it in text, the same in every language:
/// `D:P(A;OICI;FA;;;SY)...`, one bracket for each entry.
#[cfg(windows)]
pub fn access_list(path: &Path) -> String {
    let saved = Folder::new("access-list");
    let file = saved.join("list.txt");
    icacls(path, &["/save", &file.to_string_lossy()]);
    let utf16: Vec<u16> = fs::read(&file).expect("icacls saved it").as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16_lossy(&utf16).lines().nth(1).expect("the list is on the second line").to_string()
}
