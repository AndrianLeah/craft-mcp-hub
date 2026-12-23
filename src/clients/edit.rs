//! Changing a client's settings file, which other programs change too: the hub's own, one at a time
//! under a lock, and the client, which knows nothing of it.

use super::{ClientError, Unfit};
use crate::{files, lock};
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

/// How many times a change starts over because the file was written meanwhile.
const TRIES: usize = 10;

/// Changes a file: reads it, makes `change` to its text (empty when there is no file), gives the old
/// text to `keep`, writes the new one, or deletes the file when the change leaves `None` (with
/// `folder_too`, its folder as well when nothing else is in it). When someone has written the file
/// since it was read, the change is made again to what they wrote. What `change` refuses changes
/// nothing.
pub(super) fn edit(
    file: &Path,
    lock: &Path,
    folder_too: bool,
    keep: impl Fn(&str) -> Result<(), ClientError>,
    change: impl Fn(&str) -> Result<Option<String>, Unfit>,
) -> Result<(), ClientError> {
    let _lock = lock::take(lock, Duration::from_secs(10))
        .map_err(|e| ClientError::NoLock { lock: lock.to_path_buf(), why: e.to_string() })?
        .ok_or_else(|| ClientError::Busy { file: file.to_path_buf(), lock: lock.to_path_buf() })?;
    for _ in 0..TRIES {
        let existing = read(file)?;
        let changed = change(existing.as_deref().unwrap_or("")).map_err(|why| ClientError::Unfit { file: file.to_path_buf(), why })?;
        if existing == changed {
            return Ok(());
        }
        if let Some(text) = &existing {
            keep(text)?;
        }
        if read(file)? == existing {
            let Some(text) = changed else {
                fs::remove_file(file).map_err(|e| ClientError::NotDeleted { file: file.to_path_buf(), why: e.to_string() })?;
                // A link to a folder is someone's own.
                if let Some(folder) = file.parent().filter(|folder| folder_too && fs::symlink_metadata(folder).is_ok_and(|it| it.is_dir())) {
                    let _ = fs::remove_dir(folder);
                }
                return Ok(());
            };
            return files::write_atomic(file, text.as_bytes()).map_err(|why| ClientError::NotWritten { file: file.to_path_buf(), why });
        }
    }
    Err(ClientError::AlwaysWritten { file: file.to_path_buf() })
}

/// The file's text; `None` when there is no file.
fn read(file: &Path) -> Result<Option<String>, ClientError> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ClientError::NotRead { file: file.to_path_buf(), why: e.to_string() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::cell::RefCell;
    use std::thread;

    fn line(line: String) -> impl Fn(&str) -> Result<Option<String>, Unfit> {
        move |text| Ok(Some(format!("{text}{line}\n")))
    }

    /// The panel and a command each add their apps to one file at the same moment: none is lost.
    #[test]
    fn two_programs_changing_a_file_lose_nothing() {
        let dir = Folder::new("edit-together");
        let (file, lock) = (dir.join("mcp.json"), dir.join("clients.lock"));
        thread::scope(|scope| {
            for who in ["panel", "command"] {
                let (file, lock) = (&file, &lock);
                scope.spawn(move || {
                    for n in 0..50 {
                        // On a slow disk one may wait for the lock longer than it is given: it says so, and tries again.
                        let done = (0..6).any(|_| match edit(file, lock, false, |_| Ok(()), line(format!("{who} {n}"))) {
                            Ok(()) => true,
                            Err(ClientError::Busy { .. }) => false,
                            Err(why) => panic!("{why}"),
                        });
                        assert!(done);
                    }
                });
            }
        });
        assert_eq!(fs::read_to_string(&file).unwrap().lines().count(), 100);
    }

    /// The folder made for a file goes with it; one with something else in it stays, and so does one
    /// that had no file to delete.
    #[test]
    fn a_folder_goes_with_the_file_it_was_made_for() {
        let dir = Folder::new("edit-folder");
        let (folder, lock) = (dir.join("client"), dir.join("clients.lock"));
        let file = folder.join("mcp.json");
        let delete = |folder_too| edit(&file, &lock, folder_too, |_| Ok(()), |_| Ok(None)).unwrap();
        fs::create_dir(&folder).unwrap();
        delete(true);
        assert!(folder.exists());
        fs::write(&file, "{}").unwrap();
        delete(false);
        assert!(folder.exists() && !file.exists());
        let other = folder.join("other.json");
        fs::write(&file, "{}").and_then(|()| fs::write(&other, "{}")).unwrap();
        delete(true);
        assert!(other.exists() && !file.exists());
        fs::remove_file(&other).and_then(|()| fs::write(&file, "{}")).unwrap();
        delete(true);
        assert!(!folder.exists());
    }

    /// The client saves its settings while the hub is changing them: both changes are there.
    #[test]
    fn what_the_client_writes_meanwhile_is_kept() {
        let dir = Folder::new("edit-meanwhile");
        let (file, lock) = (dir.join("mcp.json"), dir.join("clients.lock"));
        fs::write(&file, "before\n").unwrap();
        let kept = RefCell::new(Vec::new());
        let keep = |text: &str| {
            if kept.borrow().is_empty() {
                fs::write(&file, "before\nclient\n").unwrap();
            }
            kept.borrow_mut().push(text.to_string());
            Ok(())
        };
        edit(&file, &lock, false, keep, line("hub".to_string())).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "before\nclient\nhub\n");
        assert_eq!(kept.into_inner(), ["before\n", "before\nclient\n"]);

        // One that writes all the time is given up on, and never written over.
        let busy = RefCell::new(0);
        let keep = |_: &str| {
            *busy.borrow_mut() += 1;
            fs::write(&file, format!("{}\n", busy.borrow())).unwrap();
            Ok(())
        };
        assert_eq!(edit(&file, &lock, false, keep, line("hub".to_string())), Err(ClientError::AlwaysWritten { file: file.clone() }));
        assert_eq!(fs::read_to_string(&file).unwrap(), format!("{TRIES}\n"));
    }
}
