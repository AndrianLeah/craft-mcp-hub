//! Writing files that other programs also read, and that may hold their secrets.

use crate::paths;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Why a file wasn't written. As text it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// It is read-only (what a link leads to, for one), and is left alone.
    ReadOnly(PathBuf),
    /// In the words of the system.
    System(String),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            WriteError::ReadOnly(file) => write!(f, "{} is read-only", file.display()),
            WriteError::System(why) => f.write_str(why),
        }
    }
}

impl From<io::Error> for WriteError {
    fn from(error: io::Error) -> WriteError {
        WriteError::System(error.to_string())
    }
}

/// Replaces a file's content in one step: readers see the old file or the new one, never half.
///
/// The new file is private to the user while it is written and then takes over the old file's
/// permissions (on Windows its access list), so a settings file holding API keys is never readable
/// by more people than before.
/// A symbolic link is written through, not replaced: settings kept in a dotfiles folder stay linked.
pub fn write_atomic(path: &Path, content: &[u8]) -> Result<(), WriteError> {
    replace(path, content, Readers::AsBefore)
}

/// As [`write_atomic`], for a secret: the file is this user's alone, whatever the old one was.
pub fn write_private(path: &Path, content: &[u8]) -> Result<(), WriteError> {
    replace(path, content, Readers::OnlyMe)
}

/// As [`write_atomic`], for a file that is there for other programs to read, such as an app menu
/// entry: like any new file, also in place of one that was private or read-only.
pub fn write_shared(path: &Path, content: &[u8]) -> Result<(), WriteError> {
    replace(path, content, Readers::Anyone)
}

/// Who may read a file that is written.
#[derive(Clone, Copy, PartialEq)]
enum Readers {
    /// Who could read the old one; only the user when there was none.
    AsBefore,
    OnlyMe,
    /// Whoever may read the files the user makes.
    Anyone,
}

fn replace(path: &Path, content: &[u8], readers: Readers) -> Result<(), WriteError> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(dir) = target.parent() {
        // The hub's folder, when this is the first thing in it, is for this user only.
        if dir.starts_with(paths::hub_home()) {
            create_private_dir(dir)?;
        } else {
            fs::create_dir_all(dir)?;
        }
    }
    // A file made read-only is left alone, as on Windows, where it couldn't be replaced anyway.
    if readers != Readers::Anyone && fs::metadata(&target).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(WriteError::ReadOnly(target));
    }
    // A name of its own, so that two programs writing the same file at once don't share it.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".crafthub-tmp-{}-{n}", std::process::id()));
    let temp = target.with_file_name(name);
    let existing = fs::metadata(&target).ok().filter(|_| readers == Readers::AsBefore);
    let mut options = if readers == Readers::Anyone { OpenOptions::new() } else { private_options() };
    let written = options.write(true).create(true).truncate(true).open(&temp).and_then(|mut file| {
        // Before anything is in it.
        #[cfg(windows)]
        if existing.is_some() {
            access_list::copy(&target, &temp)?;
        }
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        if let Some(existing) = existing {
            fs::set_permissions(&temp, existing.permissions())?;
        }
        fs::rename(&temp, &target)
    });
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    Ok(written?)
}

/// Options for opening a file that only the user may read: callers say how it is opened.
pub fn private_options() -> OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = OpenOptions::new();
        options.mode(0o600);
        options
    }
    #[cfg(not(unix))]
    OpenOptions::new()
}

/// Who may use a file, on Windows, where its permissions are only whether it is read-only.
#[cfg(windows)]
mod access_list {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const DACL_SECURITY_INFORMATION: u32 = 4;

    #[link(name = "advapi32")]
    extern "system" {
        fn GetFileSecurityW(file: *const u16, information: u32, descriptor: *mut c_void, size: u32, needed: *mut u32) -> i32;
        fn SetFileSecurityW(file: *const u16, information: u32, descriptor: *const c_void) -> i32;
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// The file's access list, as the system keeps it. `None` on a disk that has none.
    fn read(path: &Path) -> Option<Vec<u32>> {
        let path = wide(path);
        let mut needed = 0;
        // SAFETY: a NUL-terminated string and a buffer of the size given, both alive for the call;
        // the first call only asks for the size. The buffer is of `u32`, as the structure is.
        unsafe {
            GetFileSecurityW(path.as_ptr(), DACL_SECURITY_INFORMATION, std::ptr::null_mut(), 0, &mut needed);
            let mut list = vec![0u32; (needed as usize).div_ceil(4)];
            let read = GetFileSecurityW(path.as_ptr(), DACL_SECURITY_INFORMATION, list.as_mut_ptr().cast(), needed, &mut needed);
            (read != 0 && !list.is_empty()).then_some(list)
        }
    }

    /// Gives the new file `to` the access list of `from`, in the same folder. One like every new
    /// file's there is left as it is: some network folders let nobody set one.
    pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
        let Some(list) = read(from).filter(|list| read(to).as_ref() != Some(list)) else { return Ok(()) };
        // SAFETY: as in `read`; the structure is one the system gave.
        match unsafe { SetFileSecurityW(wide(to).as_ptr(), DACL_SECURITY_INFORMATION, list.as_ptr().cast()) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }
}

/// Text without the byte order marks some editors put at its start, which parsers refuse.
pub fn without_bom(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
}

/// Creates a folder (and its parents) that only the user may enter. One that is there stays as it is.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Makes a folder that only the user may enter, also of one that is there: for the hub's own.
pub fn make_private(dir: &Path) -> io::Result<()> {
    create_private_dir(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Text with the line endings another has.
pub fn with_line_endings_of(like: &str, text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    if like.contains("\r\n") {
        text.replace('\n', "\r\n")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[cfg(unix)]
    #[test]
    fn a_file_opened_privately_is_the_user_s_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Folder::new("private");
        let file = dir.join("token");
        private_options().write(true).create_new(true).open(&file).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_read_only_file_is_left_alone() {
        let dir = Folder::new("read-only");
        let file = dir.join("settings.json");
        fs::write(&file, "{}").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions.clone()).unwrap();
        let refused = write_atomic(&file, b"{\"changed\":true}").unwrap_err();
        assert_eq!(refused.to_string(), format!("{} is read-only", fs::canonicalize(&file).unwrap().display()));
        assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions).unwrap();
    }

    #[test]
    fn replaces_content_and_leaves_no_temporary_file() {
        let dir = Folder::new("files");
        let file = dir.join("settings.json");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(fs::read_dir(&*dir).unwrap().count(), 1);
    }

    /// A settings file whose access was limited, because it holds keys, stays so.
    #[cfg(windows)]
    #[test]
    fn keeps_who_may_read_a_file() {
        let dir = Folder::new("files-access");
        let (limited, plain) = (dir.join("limited.json"), dir.join("plain.json"));
        let icacls = |file: &Path, change: &[&str]| {
            let mut args = vec![file.to_string_lossy().into_owned()];
            args.extend(change.iter().map(|arg| arg.to_string()));
            let out = crate::proc::run(Path::new("icacls"), &args);
            assert!(out.ok, "{}", out.text);
            out.stdout
        };
        for file in [&limited, &plain] {
            write_atomic(file, b"one").unwrap();
        }
        let me = std::env::var("USERNAME").unwrap();
        // In a folder that passes nothing on, a new file has entries of its own, which only this
        // takes away: on GitHub's Windows computers the temporary folder is one.
        icacls(&limited, &["/reset"]);
        icacls(&limited, &["/inheritance:r", "/grant:r", &format!("{me}:F")]);
        for file in [&limited, &plain] {
            let before = icacls(file, &[]);
            write_atomic(file, b"two").unwrap();
            assert_eq!(icacls(file, &[]), before);
            assert_eq!(fs::read_to_string(file).unwrap(), "two");
        }
        // The entry given above, the only one, and the line that says how many files were looked at.
        assert_eq!(icacls(&limited, &[]).lines().filter(|line| line.contains(":(")).count(), 1);
    }

    /// Whatever the old one was: the desktop's programs, which may run as others, read it.
    #[cfg(unix)]
    #[test]
    fn a_shared_file_is_like_any_new_one() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Folder::new("files-shared");
        let (file, plain) = (dir.join("app.desktop"), dir.join("plain"));
        fs::write(&plain, "").unwrap();
        let mode = |file: &Path| fs::metadata(file).unwrap().permissions().mode() & 0o777;
        write_shared(&file, b"one").unwrap();
        assert_eq!(mode(&file), mode(&plain));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o400)).unwrap();
        write_shared(&file, b"two").unwrap();
        assert_eq!((mode(&file), fs::read_to_string(&file).unwrap().as_str()), (mode(&plain), "two"));
    }

    #[cfg(unix)]
    #[test]
    fn keeps_a_private_file_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Folder::new("files-mode");
        let file = dir.join("settings.json");
        write_atomic(&file, b"one").unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
    }
}
