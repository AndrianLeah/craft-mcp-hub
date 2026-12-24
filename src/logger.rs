//! Plain-text log files in the hub's `logs` folder.

use crate::{files, paths, sync, timefmt};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A log that reaches this size is set aside as `<name>.old.log` and started afresh, so a server
/// that runs for weeks can't fill the disk.
const MAX_SIZE: u64 = 2 * 1024 * 1024;

pub struct Logger {
    path: PathBuf,
    old: PathBuf,
    writing: Mutex<()>,
}

impl Logger {
    /// The log `<name>.log`.
    pub fn new(name: &str) -> Logger {
        let dir = paths::log_dir();
        // What the apps' engines say, and the folders they are given, are for this user only.
        let _ = files::make_private(&dir);
        Logger::in_folder(&dir, name)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn in_folder(dir: &Path, name: &str) -> Logger {
        Logger { path: dir.join(format!("{name}.log")), old: dir.join(format!("{name}.old.log")), writing: Mutex::new(()) }
    }

    /// Adds a line. The file is opened for each: an app's bridges, one per chat, share theirs, and
    /// one that kept it open would go on writing to the file another has set aside.
    pub fn write(&self, msg: &str) {
        let _writing = sync::lock(&self.writing);
        let Some(mut file) = self.open() else { return };
        if file.metadata().is_ok_and(|now| now.len() > MAX_SIZE) {
            drop(file);
            let _ = fs::rename(&self.path, &self.old);
            let Some(fresh) = self.open() else { return };
            file = fresh;
        }
        let _ = file.write_all(format!("{}  {}\n", timefmt::stamp(), msg).as_bytes());
    }

    fn open(&self) -> Option<File> {
        files::private_options().create(true).append(true).open(&self.path).ok()
    }
}

/// The log file of an app's server.
pub fn server_log(app: &str) -> PathBuf {
    paths::log_dir().join(format!("{app}.log"))
}

/// How long a log is now.
pub fn length(log: &Path) -> u64 {
    fs::metadata(log).map_or(0, |log| log.len())
}

/// The last line written to a log since it was `before` long, without its time.
pub fn last_line(log: &Path, before: u64) -> Option<String> {
    let text = fs::read(log).ok()?;
    // A log started afresh meanwhile is all new.
    let new = text.get(before as usize..).unwrap_or(&text);
    let new = String::from_utf8_lossy(new);
    let line = new.lines().rev().find(|line| !line.trim().is_empty())?;
    Some(line.split_once("  ").map_or(line, |(_time, said)| said).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_log_that_grows_too_big_is_set_aside_and_started_afresh() {
        let dir = Folder::new("log");
        let (path, old) = (dir.join("fake.log"), dir.join("fake.old.log"));
        // Two chats' bridges write the same log.
        let (one, other) = (Logger::in_folder(&dir, "fake"), Logger::in_folder(&dir, "fake"));
        one.write("before");
        other.write("before too");
        let mut full = fs::read(&path).unwrap();
        full.resize(MAX_SIZE as usize + 10, b'x');
        fs::write(&path, full).unwrap();
        one.write("first line");
        other.write("second line");
        assert!(fs::metadata(&old).unwrap().len() > MAX_SIZE, "the full log is kept as fake.old.log");
        let fresh = fs::read_to_string(&path).unwrap();
        assert!(fresh.contains("first line") && fresh.contains("second line") && fresh.len() < 1000, "{fresh}");
    }

    #[cfg(unix)]
    #[test]
    fn logs_are_the_user_s_alone() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let dir = Folder::new("log-modes");
        // Made by an older hub, for everyone to read.
        let logs = dir.join("logs");
        fs::create_dir(&logs).unwrap();
        fs::set_permissions(&logs, fs::Permissions::from_mode(0o755)).unwrap();
        files::make_private(&logs).unwrap();
        Logger::in_folder(&logs, "fake").write("a line");
        assert_eq!((mode(&logs), mode(&logs.join("fake.log"))), (0o700, 0o600));
    }
}
