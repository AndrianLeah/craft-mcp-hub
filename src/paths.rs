//! Where things live on each system.

use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// The drive the home folder is on, as a folder: `C:\` on Windows, `/` elsewhere.
pub fn home_drive() -> String {
    let home = home_dir();
    match home.ancestors().last().filter(|top| top.has_root()) {
        Some(top) => top.to_string_lossy().into_owned(),
        None if cfg!(windows) => "C:\\".to_string(),
        None => "/".to_string(),
    }
}

/// Every drive of this computer, as a folder: on Windows the drive letters of its disks that are
/// ready (`C:\`, `F:\`), elsewhere `/`. An engine that has no file access without folders is given
/// these for any file. Network drives are left out: one that is away could hold this up, and an
/// engine refuses a folder that isn't there.
pub fn drives() -> Vec<String> {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetLogicalDrives() -> u32;
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        // The drives of this computer: removable, fixed, CD or DVD, RAM disk.
        const LOCAL: [u32; 4] = [2, 3, 5, 6];
        // SAFETY: takes nothing and returns a bit mask of the drive letters in use.
        let letters = unsafe { GetLogicalDrives() };
        let drives: Vec<String> = (0..26u8)
            .filter(|bit| letters & (1 << bit) != 0)
            .map(|bit| format!("{}:\\", (b'A' + bit) as char))
            .filter(|drive| {
                let wide: Vec<u16> = drive.encode_utf16().chain([0]).collect();
                // SAFETY: a NUL-terminated wide string that outlives the call. It doesn't touch
                // the drive.
                LOCAL.contains(&unsafe { GetDriveTypeW(wide.as_ptr()) })
            })
            // A card reader or a DVD drive with nothing in it is no folder.
            .filter(|drive| std::path::Path::new(drive).is_dir())
            .collect();
        if drives.is_empty() {
            vec![home_drive()]
        } else {
            drives
        }
    }
    #[cfg(not(windows))]
    {
        vec![home_drive()]
    }
}

/// The hub's own folder (settings, token, logs). It is in the home folder rather than the platform's
/// app-data folder on purpose: Claude's desktop app on Windows is an MSIX package, and what its child
/// processes write under AppData lands in a private copy that other programs can't see.
/// `CRAFTHUB_HOME` gives another, as a full path or from the current folder.
pub fn hub_home() -> PathBuf {
    match env_dir("CRAFTHUB_HOME") {
        Some(dir) => std::path::absolute(&dir).unwrap_or(dir),
        None => usual_home(),
    }
}

/// The hub's folder when no other is given.
pub fn usual_home() -> PathBuf {
    home_dir().join(".crafthub")
}

/// What in the hub's folder is the hub's own: the folder itself, or, when `CRAFTHUB_HOME` or a link
/// leads to one that holds other things too, only the hub's things in it. What a link in it leads to
/// isn't. Nothing while it isn't there.
pub fn hubs_own(home: &Path, usual: &Path) -> Vec<PathBuf> {
    let Ok(inside) = std::fs::read_dir(home) else { return Vec::new() };
    let hubs = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // The last are files being written (see `files::write_atomic`).
        HUB_FILES.contains(&name.as_str()) || ["bin", "lang"].contains(&name.as_str()) || name.contains(".crafthub-tmp-")
    };
    let (own, others): (Vec<PathBuf>, Vec<PathBuf>) = inside.flatten().map(|entry| entry.path()).partition(hubs);
    let usual = same_place(&home.to_string_lossy(), &usual.to_string_lossy()) && !usual.is_symlink();
    if others.is_empty() || usual {
        vec![home.to_path_buf()]
    } else {
        own.into_iter().filter(|path| !path.is_symlink()).collect()
    }
}

/// The name of everything the hub keeps in its folder: what uninstalling deletes there. Each has
/// its path from a function below; the ones beside another (a lock, a signature, a file being
/// written) are listed too. The languages people add (`lang`) are theirs.
pub const HUB_FILES: [&str; 17] = [
    "config.toml",
    "config.lock",
    // The settings' lock up to 1.2.2: while it is there, a program of then left open waits.
    "config.toml.lock",
    "clients.lock",
    "access-token",
    "token.lock",
    // The token up to 1.3.0.
    "token",
    "logs",
    "backup",
    "catalog.toml",
    "catalog.toml.sig",
    "tools",
    "install-dir",
    "update-check.json",
    "tool-help.json",
    "live",
    "run",
];

/// One of the hub's own files, by its name in [`HUB_FILES`].
fn own(name: &str) -> PathBuf {
    debug_assert!(HUB_FILES.contains(&name), "{name} isn't in HUB_FILES, so uninstalling would leave it behind");
    hub_home().join(name)
}

pub fn config_file() -> PathBuf {
    own("config.toml")
}

/// The settings' lock (see `config::update`).
pub fn config_lock() -> PathBuf {
    own("config.lock")
}

/// The lock on the AI clients' settings files, held while the hub changes one.
pub fn clients_lock() -> PathBuf {
    own("clients.lock")
}

pub fn token_file() -> PathBuf {
    own("access-token")
}

/// The token of the programs up to version 1.3.0 (see [`earlier`](crate::earlier)).
pub fn earlier_token_file() -> PathBuf {
    own("token")
}

pub fn log_dir() -> PathBuf {
    own("logs")
}

pub fn backup_dir() -> PathBuf {
    own("backup")
}

pub fn catalog_cache() -> PathBuf {
    own("catalog.toml")
}

/// What the live servers keep: the tools each desktop app had last time, and control tokens.
pub fn live_dir() -> PathBuf {
    own("live")
}

/// Where the hub keeps the command-line tools it downloaded itself, one folder per app. On macOS
/// the ArtCraft launcher installs only the desktop app, so the hub fetches the tool that goes with it.
pub fn tools_dir() -> PathBuf {
    own("tools")
}

/// Where the Windows install script puts the hub's programs. Not among [`HUB_FILES`]: a folder of
/// this name on another system is the person's own, and on Windows the programs run from it.
pub fn bin_dir() -> PathBuf {
    hub_home().join("bin")
}

/// Where the install scripts note the folder they put the programs in, when they were told another
/// than the usual one (`CRAFTHUB_INSTALL_DIR`): the full path, in UTF-8.
pub fn install_dir_file() -> PathBuf {
    own("install-dir")
}

/// What the servers note about themselves for the next one of their app.
pub fn run_dir() -> PathBuf {
    own("run")
}

/// What each tool's help said (see `profiles::agent_link`).
pub fn tool_help_file() -> PathBuf {
    own("tool-help.json")
}

/// When GitHub was last asked for a newer hub, and what it answered.
pub fn update_check_file() -> PathBuf {
    own("update-check.json")
}

/// Language files people put there for the panel. Theirs: uninstalling keeps them.
pub fn lang_dir() -> PathBuf {
    hub_home().join("lang")
}

/// The folder a variable names; `None` when it isn't set, or is empty.
pub(crate) fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// A folder every computer has at the same place (`/Applications`, `/usr/bin`), where apps are
/// installed. The tests stand a folder of their own before it, with `CRAFTHUB_TEST_ROOT`.
pub fn system_dir(place: &str) -> PathBuf {
    match env_dir("CRAFTHUB_TEST_ROOT") {
        Some(root) => root.join(place.trim_start_matches('/')),
        None => PathBuf::from(place),
    }
}

/// The per-user settings folder, where the apps keep their own settings.
pub fn app_config_dir() -> PathBuf {
    if cfg!(windows) {
        env_dir("APPDATA").unwrap_or_else(|| home_dir().join("AppData").join("Roaming"))
    } else if cfg!(target_os = "macos") {
        home_dir().join("Library").join("Application Support")
    } else {
        env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home_dir().join(".config"))
    }
}

/// The per-user data folder.
pub fn local_data_dir() -> PathBuf {
    if cfg!(windows) {
        env_dir("LOCALAPPDATA").unwrap_or_else(|| home_dir().join("AppData").join("Local"))
    } else if cfg!(target_os = "macos") {
        home_dir().join("Library").join("Application Support")
    } else {
        env_dir("XDG_DATA_HOME").unwrap_or_else(|| home_dir().join(".local").join("share"))
    }
}

/// The per-user cache folder.
pub fn cache_dir() -> PathBuf {
    if cfg!(windows) {
        local_data_dir()
    } else if cfg!(target_os = "macos") {
        home_dir().join("Library").join("Caches")
    } else {
        env_dir("XDG_CACHE_HOME").unwrap_or_else(|| home_dir().join(".cache"))
    }
}

/// When a file was last written and how big it is: enough to tell whether it has changed.
pub type FileStamp = (std::time::SystemTime, u64);

pub fn file_stamp(file: &std::path::Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The name of a file or folder, to be read: the whole path when it has none, as a disk's root.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

fn sibling(stem: &str) -> PathBuf {
    let me = std::env::current_exe().unwrap_or_default();
    let name = exe_name(stem);
    let is_me = me.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&name));
    if is_me {
        me
    } else {
        me.with_file_name(name)
    }
}

/// The command-line binary: it runs the servers and is what AI clients launch.
pub fn hub_exe() -> PathBuf {
    sibling("crafthub")
}

/// The control panel binary, installed next to the command-line one. Inside the macOS app it is
/// named after the app.
pub fn panel_exe() -> PathBuf {
    let panel = sibling("crafthub-panel");
    let in_app = panel.with_file_name(crate::APP_NAME);
    if cfg!(target_os = "macos") && !panel.is_file() && in_app.is_file() {
        in_app
    } else {
        panel
    }
}

/// A program on PATH. On Windows `name` is tried with the usual executable extensions.
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let names: Vec<String> =
        if cfg!(windows) && !name.contains('.') { ["exe", "cmd", "bat"].iter().map(|ext| format!("{name}.{ext}")).collect() } else { vec![name.to_string()] };
    first_in(&std::env::var_os("PATH")?, &names)
}

/// The first file with one of these names in the folders of `path`. An empty part (`;;`, or a `;` at
/// the end) isn't one: a file in the current folder would be taken for it.
fn first_in(path: &std::ffi::OsStr, names: &[String]) -> Option<PathBuf> {
    let folders = std::env::split_paths(path).filter(|dir| !dir.as_os_str().is_empty());
    folders.flat_map(|dir| names.iter().map(move |name| dir.join(name))).find(|file| file.is_file())
}

// ---------------------------------------------------------------- paths people type

/// A path as a person typed it, as a full one: from the home folder when it begins with `~`, else
/// from the current folder, with no separator at its end.
pub fn full(typed: &str) -> String {
    let path = from_home(typed);
    trim_path(&std::path::absolute(&path).unwrap_or(path).to_string_lossy()).to_string()
}

/// A path that may begin with `~`, the home folder. Not every shell puts it in: Windows PowerShell
/// and cmd leave it to the program.
pub fn from_home(typed: &str) -> PathBuf {
    match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => home_dir().join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(typed),
    }
}

// ---------------------------------------------------------------- comparing paths

/// A path without the separators at its end; a bare root such as `/` or `C:\` is kept whole.
pub fn trim_path(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['\\', '/']);
    // Keep a bare root such as `/` or `C:\`.
    if trimmed.is_empty() || trimmed.ends_with(':') {
        path
    } else {
        trimmed
    }
}

/// Whether `path` is the folder `root` or in it, as the system finds them: links resolved, and on
/// Windows whatever the case. A folder still to be made is placed by those before it that exist.
pub fn inside(path: &str, root: &str) -> bool {
    // One part at a time, from the start: each folder that exists is taken as the system finds it
    // (its links resolved, so that a `..` after it climbs from where it really is), and a `..`
    // after a folder still to be made steps back over its name.
    fn resolve(path: &str) -> PathBuf {
        let mut resolved = PathBuf::new();
        for part in Path::new(path).components() {
            match part {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    resolved.pop();
                }
                part => {
                    resolved.push(part);
                    if let Ok(real) = std::fs::canonicalize(&resolved) {
                        resolved = real;
                    }
                }
            }
        }
        resolved
    }
    let parts = |path: &str| resolve(path).components().map(|part| compared(&part.as_os_str().to_string_lossy())).collect::<Vec<_>>();
    parts(path).starts_with(&parts(root))
}

/// A path's text as the system compares it: on Windows, whatever the case.
fn compared(text: &str) -> String {
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.to_string()
    }
}

/// Whether two paths are the same folder or file: by what the system resolves them to (case, `..`, links)
/// when both exist, else by their text.
pub fn same_place(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => same_path(a, b),
    }
}

/// Whether two paths are the same as written: separators at the end aside, and on Windows whatever
/// the case.
pub fn same_path(a: &str, b: &str) -> bool {
    compared(trim_path(a)) == compared(trim_path(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{link_to, Folder};

    #[test]
    fn a_typed_path_is_made_whole() {
        let (home, sep) = (home_dir().to_string_lossy().into_owned(), std::path::MAIN_SEPARATOR);
        for (typed, whole) in [
            ("~".to_string(), home.clone()),
            ("~/".into(), home.clone()),
            ("~/My photos/".into(), format!("{home}{sep}My photos")),
            (format!("{home}{sep}a{sep}{sep}"), format!("{home}{sep}a")),
            (home_drive(), home_drive()),
        ] {
            assert_eq!(full(&typed), whole, "{typed}");
        }
        // Another person's home folder is the shell's to know.
        for typed in ["~me", "~me/x", "photos"] {
            assert_eq!(Path::new(&full(typed)), std::env::current_dir().unwrap().join(typed), "{typed}");
        }
    }

    #[test]
    fn an_empty_part_of_path_is_no_folder() {
        let dir = Folder::new("path");
        let (name, here) = (exe_name("zz-cli"), exe_name("zz-here"));
        std::fs::write(dir.join(&name), "").unwrap();
        // The tests run in the package's folder, which has this file.
        let path = |parts: &[&Path]| std::env::join_paths(parts).unwrap();
        let empty = Path::new("");
        assert_eq!(first_in(&path(&[empty, &dir, empty]), &[here, name.clone()]), Some(dir.join(&name)));
        assert!(Path::new("Cargo.toml").is_file());
        assert_eq!(first_in(&path(&[&dir, empty]), &["Cargo.toml".to_string()]), None);
    }

    #[test]
    fn on_windows_paths_are_the_same_whatever_the_case() {
        assert_eq!(same_path(r"C:\Users\Nicolò\Città\", r"c:\users\NICOLÒ\CITTÀ"), cfg!(windows));
        assert_eq!(same_path("/Volumes/Art", "/volumes/art"), cfg!(windows));
        assert!(same_path("/Volumes/Art/", "/Volumes/Art") && !same_path("/Volumes/Art", "/Volumes/Arte"));
    }

    /// A file written into the hub's folder without a function here would be missing from
    /// [`HUB_FILES`], and stay behind when the hub is uninstalled.
    #[test]
    fn only_this_file_names_what_is_in_the_hubs_folder() {
        fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("a source folder").flatten().map(|entry| entry.path()) {
                if entry.is_dir() {
                    sources(&entry, found);
                } else if entry.extension().is_some_and(|ext| ext == "rs") && !entry.ends_with("paths.rs") {
                    found.push(entry);
                }
            }
        }
        let mut files = Vec::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 30, "{files:?}");
        let naming: Vec<_> = files.iter().filter(|file| std::fs::read_to_string(file).unwrap().contains("hub_home().join(")).collect();
        assert!(naming.is_empty(), "give these files' paths a function in src/paths.rs: {naming:?}");
    }

    #[test]
    fn a_folder_that_holds_other_things_too_is_not_the_hubs() {
        let base = Folder::new("hubs-own");
        let (home, usual) = (base.join("Tools"), base.join(".crafthub"));
        assert!(hubs_own(&home, &usual).is_empty(), "not there yet");
        for dir in [&home, &usual] {
            std::fs::create_dir(dir).unwrap();
            for file in ["config.toml", "config.toml.crafthub-tmp-12-0"] {
                std::fs::write(dir.join(file), "").unwrap();
            }
            assert_eq!(hubs_own(dir, &usual), std::slice::from_ref(dir));
            std::fs::write(dir.join("notes.txt"), "").unwrap();
        }
        let mut own = hubs_own(&home, &usual);
        own.sort();
        assert_eq!(own, ["config.toml", "config.toml.crafthub-tmp-12-0"].map(|file| home.join(file)));
        assert_eq!(hubs_own(&usual, &usual), std::slice::from_ref(&usual), "the usual one is the hub's whatever is in it");
        // What a link leads to isn't: neither from inside it, nor when the usual one is a link.
        link_to(&home.join("logs"), &usual);
        assert_eq!(hubs_own(&home, &usual).len(), 2, "without the link");
        let moved = base.join("moved");
        link_to(&moved, &home);
        assert_eq!(hubs_own(&home, &moved).len(), 2);
    }

    #[test]
    fn a_library_is_inside_a_folder_only_when_it_is_in_it() {
        let base = Folder::new("inside");
        let photos = base.join("Photos");
        std::fs::create_dir_all(photos.join("Holidays")).unwrap();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        assert!(inside(&text(&photos.join("Holidays")), &text(&photos)));
        assert!(inside(&text(&photos), &text(&photos)), "the folder itself");
        // One still to be made, in it or not.
        assert!(inside(&text(&photos.join("New").join("Library")), &text(&photos)));
        assert!(!inside(&text(&base.join("Elsewhere")), &text(&photos)));
        // A name that only starts the same isn't in it.
        assert!(!inside(&text(&base.join("Photos2")), &text(&photos)));
        // Climbing out with `..` doesn't count, also after a folder still to be made.
        assert!(!inside(&text(&photos.join("..").join("Secrets")), &text(&photos)));
        assert!(!inside(&text(&photos.join("not yet").join("..").join("..").join("Elsewhere").join("Lib")), &text(&photos)));
        assert!(inside(&text(&photos.join("not yet").join("..").join("Lib")), &text(&photos)));
        if cfg!(windows) {
            assert!(inside(&text(&photos.join("Holidays")).to_uppercase(), &text(&photos)), "on Windows, whatever the case");
        }
    }

    #[test]
    fn compares_paths_without_trailing_separators() {
        assert!(same_path("/photos/spain/", "/photos/spain"));
        assert_eq!(trim_path("/"), "/");
        assert_eq!(trim_path("C:\\"), "C:\\");
    }

    #[test]
    fn a_drive_root_is_not_the_drive_alone() {
        if cfg!(windows) {
            assert!(!same_path("C:\\", "C:"), "`C:` alone is the current folder on that drive");
            assert!(same_path("C:\\", "c:\\"));
            assert!(same_path("C:\\Photos\\", "c:\\photos"));
        } else {
            assert!(same_path("/", "/"));
            assert!(!same_path("/Photos", "/photos"), "case counts outside Windows");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_reached_through_a_link_is_the_same_place() {
        let dir = Folder::new("same-place");
        let (file, link) = (dir.join("crafthub"), dir.join("on-path"));
        std::fs::write(&file, "").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        assert!(same_place(&text(&link), &text(&file)));
        assert!(!same_path(&text(&link), &text(&file)), "as written they differ");
    }
}
