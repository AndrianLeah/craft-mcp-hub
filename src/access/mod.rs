//! Who may open the hub's folder, where its token is, its logs, and the copies of the AI clients'
//! settings, with the keys in them.
//!
//! On macOS and Linux each of these is made for this user alone (see [`files`](crate::files)). On
//! Windows a file is open to those its folder is open to, and a folder to those the one around it
//! is, and to whom a program opens it later: a sandbox, for one, runs its commands as another user,
//! and opens to that one the folders it works in. So each of the hub's programs looks at the folder
//! as it starts, and closes it to all but this user, Windows and the computer's administrators.

#[cfg(windows)]
mod os_windows;
#[cfg(windows)]
pub use os_windows::copy;

use crate::paths;
use std::fs;
use std::io;
use std::path::Path;

/// Closes the hub's folder, and all that is in it, to everybody else. Says why when it can't.
pub fn close_home() -> Result<(), String> {
    let home = paths::hub_home();
    close_at(&home, &paths::bin_dir()).map_err(|why| format!("{}: {why}", home.display()))
}

#[cfg(windows)]
fn close_at(home: &Path, programs: &Path) -> io::Result<()> {
    // Where they are, should a link lead there: closing the link would close nothing.
    let Ok(home) = fs::canonicalize(home) else { return Ok(()) };
    let programs = fs::canonicalize(programs).unwrap_or_else(|_| programs.to_path_buf());
    let mut outcome = Ok(());
    for own in paths::hubs_own(&home, &paths::usual_home()) {
        // What can be closed is, also after one that can't.
        outcome = outcome.and(os_windows::close(&own, &programs));
    }
    outcome
}

#[cfg(not(windows))]
fn close_at(_home: &Path, _programs: &Path) -> io::Result<()> {
    Ok(())
}

/// Closes a file just made, for a secret, whatever its folder is open to. On a disk where that
/// can't be, it stays as the others are there.
pub fn close_file(file: &Path) {
    #[cfg(windows)]
    let _ = os_windows::close(file, &paths::bin_dir());
    #[cfg(not(windows))]
    let _ = file;
}

/// What to say when the hub's folder is closed to the user this program runs as.
pub fn refused() -> Option<String> {
    refused_at(&paths::hub_home())
}

fn refused_at(home: &Path) -> Option<String> {
    let closed = fs::read_dir(home).is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied);
    closed.then(|| format!("The hub's folder ({}) is closed to this user. In a sandbox, run this command outside it.", home.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{close_to_me, Folder};

    #[test]
    fn a_user_the_folder_is_closed_to_is_told_what_to_do() {
        let dir = Folder::new("refused");
        let home = dir.join("hub");
        assert_eq!(refused_at(&home), None, "not there yet");
        fs::create_dir(&home).unwrap();
        assert_eq!(refused_at(&home), None);
        let open_again = close_to_me(&home);
        let (closed, told) = (fs::read_dir(&home).is_err(), refused_at(&home));
        open_again();
        // To the computer's administrator nothing is closed on macOS and Linux.
        assert!(closed || cfg!(unix));
        assert_eq!(told.is_some(), closed);
        assert!(told.is_none_or(|told| told.contains("is closed to this user") && told.contains("run this command outside it")));
    }
}
