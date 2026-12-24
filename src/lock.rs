//! Locks between the hub's programs, on files. The system lets go of a lock when the program that
//! holds it ends, however it ends, so none is ever left behind.

use crate::files;
use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// How long a change to a file waits for the changes before it. Each takes a moment; on a computer
/// with a busy disk, seconds, and several assistants may each make one at once.
pub const TURN: Duration = Duration::from_secs(30);

/// Held until it is dropped. The file stays: deleting it would let one program lock the deleted
/// file while another locks a new one.
#[derive(Debug)]
pub struct Lock(File);

impl Drop for Lock {
    /// Closing the file isn't enough: except on Windows, a program that is being started at that
    /// moment has a copy of it until it runs, and would keep the lock for as long.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Takes the lock on `file`, waiting for whoever holds it. `None` when it is still held after `wait`.
pub fn take(file: &Path, wait: Duration) -> io::Result<Option<Lock>> {
    if let Some(dir) = file.parent() {
        files::create_private_dir(dir)?;
    }
    let locked = files::private_options().write(true).create(true).truncate(false).open(file)?;
    let deadline = Instant::now() + wait;
    while held(&locked.try_lock()) {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(25));
    }
    Ok(Some(Lock(locked)))
}

/// Whether trying a lock found that someone holds it. Any other error comes from a disk that has no
/// locks, as some network ones: each system has several for it, and the file is open by then. The
/// lock counts as taken there: two changes at the same moment are rare, and refusing every change
/// would be worse.
fn held(tried: &Result<(), TryLockError>) -> bool {
    matches!(tried, Err(TryLockError::WouldBlock))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn a_lock_is_held_by_one_at_a_time() {
        let dir = Folder::new("lock");
        let file = dir.join("hub").join("config.lock");
        let first = take(&file, Duration::ZERO).unwrap().expect("nobody holds it");
        assert!(take(&file, Duration::from_millis(60)).unwrap().is_none(), "held");
        let let_go = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                let _second = take(&file, Duration::from_secs(20)).unwrap().expect("let go of meanwhile");
                assert!(let_go.load(Ordering::SeqCst), "taken while the first still held it");
            });
            thread::sleep(Duration::from_millis(200));
            let_go.store(true, Ordering::SeqCst);
            drop(first);
        });
        assert!(take(&file, Duration::ZERO).unwrap().is_some());
    }

    /// On Windows no program gets a copy.
    #[cfg(unix)]
    #[test]
    fn a_lock_is_let_go_of_though_a_program_being_started_has_a_copy() {
        let dir = Folder::new("lock-copied");
        let file = dir.join("config.lock");
        let held = take(&file, Duration::ZERO).unwrap().expect("nobody holds it");
        let starting = crate::testing::Starting::new();
        assert!(take(&file, Duration::ZERO).unwrap().is_none(), "held");
        drop(held);
        assert!(take(&file, Duration::ZERO).unwrap().is_some());
        starting.run();
    }

    #[test]
    fn a_disk_without_locks_stops_no_change() {
        let without: &[i32] = if cfg!(windows) {
            &[1, 50] // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED
        } else if cfg!(target_os = "macos") {
            &[45, 77, 102] // ENOTSUP, ENOLCK, EOPNOTSUPP
        } else {
            &[37, 38, 95] // ENOLCK, ENOSYS, EOPNOTSUPP
        };
        for code in without {
            assert!(!held(&Err(TryLockError::Error(io::Error::from_raw_os_error(*code)))), "error {code}");
        }
        assert!(held(&Err(TryLockError::WouldBlock)) && !held(&Ok(())));
    }

    /// A program that holds the lock and is ended (Ctrl-C, a crash) must not stop the next one.
    /// The test starts itself again to have such a program.
    #[test]
    fn a_program_that_is_ended_lets_go_of_its_lock() {
        const HELD: &str = "CRAFTHUB_TEST_HOLDS_LOCK";
        if let Some(file) = std::env::var_os(HELD) {
            // The test below takes it for an instant again and again, to see whether this one has it.
            let _lock = take(Path::new(&file), Duration::from_secs(10)).unwrap().expect("nobody keeps it");
            thread::sleep(Duration::from_secs(60));
            return;
        }
        let dir = Folder::new("lock-left");
        let file = dir.join("download.lock");
        let mut holder = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lock::tests::a_program_that_is_ended_lets_go_of_its_lock"])
            .env(HELD, &file)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let began = Instant::now();
        while take(&file, Duration::ZERO).unwrap().is_some() {
            assert!(began.elapsed() < Duration::from_secs(20), "the other program never took the lock");
            thread::sleep(Duration::from_millis(20));
        }
        holder.kill().unwrap();
        holder.wait().unwrap();
        assert!(take(&file, Duration::from_secs(5)).unwrap().is_some(), "still held by a program that ended");
    }
}
