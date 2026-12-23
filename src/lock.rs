//! Locks between the hub's programs, on files. The system lets go of a lock when the program that
//! holds it ends, however it ends, so none is ever left behind.

use crate::files;
use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// Held until it is dropped. The file stays: deleting it would let one program lock the deleted
/// file while another locks a new one.
#[derive(Debug)]
pub struct Lock(#[allow(dead_code)] File);

/// Takes the lock on `file`, waiting for whoever holds it. `None` when it is still held after `wait`.
pub fn take(file: &Path, wait: Duration) -> io::Result<Option<Lock>> {
    if let Some(dir) = file.parent() {
        files::create_private_dir(dir)?;
    }
    let locked = files::private_options().write(true).create(true).truncate(false).open(file)?;
    let deadline = Instant::now() + wait;
    loop {
        match locked.try_lock() {
            Ok(()) => return Ok(Some(Lock(locked))),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            Err(TryLockError::WouldBlock) => return Ok(None),
            // A home folder on a disk that has no locks, as some network ones: two changes at the
            // same moment are rare, and refusing every change would be worse.
            Err(TryLockError::Error(e)) if e.kind() == io::ErrorKind::Unsupported => return Ok(Some(Lock(locked))),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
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
        let file = dir.join("hub").join("config.toml.lock");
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

    /// A program that holds the lock and is ended (Ctrl-C, a crash) must not stop the next one.
    /// The test starts itself again to have such a program.
    #[test]
    fn a_program_that_is_ended_lets_go_of_its_lock() {
        const HELD: &str = "CRAFTHUB_TEST_HOLDS_LOCK";
        if let Some(file) = std::env::var_os(HELD) {
            let _lock = take(Path::new(&file), Duration::ZERO).unwrap().expect("nobody holds it");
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
