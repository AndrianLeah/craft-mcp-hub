//! Finding an app's command-line tool on this computer.
//!
//! Windows is tested with the installed apps; the other systems aren't yet. On macOS the ArtCraft
//! launcher installs only the desktop app (`/Applications/<Name>.app`), whose bundle has no
//! command-line tool. The tool is a separate download, which the hub fetches itself into its tools
//! folder (see `fetch`). The Linux locations follow the catalog (Flatpak id, package name) and the
//! usual conventions.

use crate::catalog::CatalogApp;
use crate::{paths, sync};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !item.is_empty() && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// The names the command-line tool may have: `<binary>-cli`, also under the app's former ids.
fn cli_names(app: &CatalogApp) -> Vec<String> {
    let binary = if app.binary.is_empty() { app.id.clone() } else { app.binary.clone() };
    unique(std::iter::once(binary).chain(app.former_ids.iter().cloned())).into_iter().map(|b| format!("{b}-cli")).collect()
}

/// The names the app's install folder may have.
fn folder_names(app: &CatalogApp) -> Vec<String> {
    unique([app.name.clone(), app.mac_bundle_name.clone()].into_iter().chain(app.former_names.iter().cloned()))
}

#[cfg(windows)]
fn install_dirs(app: &CatalogApp) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    bases.push(paths::local_data_dir().join("Programs"));
    bases.dedup();
    // The ArtCraft launcher installs some apps in a folder of its own (Program Files\ArtCraft\FilmCraft).
    let launcher: Vec<PathBuf> = bases.iter().map(|base| base.join("ArtCraft")).collect();
    bases.extend(launcher);
    let names = folder_names(app);
    bases.iter().flat_map(|base| names.iter().map(move |name| base.join(name))).collect()
}

#[cfg(target_os = "macos")]
fn install_dirs(app: &CatalogApp) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for base in crate::macapp::app_dirs() {
        for name in folder_names(app) {
            let contents = base.join(format!("{name}.app")).join("Contents");
            for sub in ["MacOS", "Resources", "Resources/bin", "Helpers"] {
                dirs.push(contents.join(sub));
            }
        }
    }
    dirs.extend([paths::system_dir("/usr/local/bin"), paths::system_dir("/opt/homebrew/bin"), paths::home_dir().join(".local/bin")]);
    dirs
}

#[cfg(all(unix, not(target_os = "macos")))]
fn install_dirs(app: &CatalogApp) -> Vec<PathBuf> {
    let mut dirs = vec![paths::system_dir("/usr/bin"), paths::system_dir("/usr/local/bin"), paths::home_dir().join(".local/bin")];
    let binary = if app.binary.is_empty() { app.id.clone() } else { app.binary.clone() };
    for name in unique(std::iter::once(binary).chain(folder_names(app))) {
        dirs.push(paths::system_dir("/opt").join(&name));
        dirs.push(paths::system_dir("/opt").join(&name).join("bin"));
        dirs.push(paths::system_dir("/usr/lib").join(&name));
    }
    dirs
}

/// A Flatpak install: the tool runs inside the app's sandbox.
#[cfg(all(unix, not(target_os = "macos")))]
fn flatpak(app: &CatalogApp) -> Option<Vec<String>> {
    if app.flatpak_id.is_empty() {
        return None;
    }
    let installed =
        [paths::system_dir("/var/lib/flatpak/app"), paths::local_data_dir().join("flatpak/app")].iter().any(|base| base.join(&app.flatpak_id).is_dir());
    let flatpak = paths::find_in_path("flatpak")?;
    let cli = cli_names(app).into_iter().next()?;
    installed.then(|| vec![flatpak.to_string_lossy().into_owned(), "run".to_string(), format!("--command={cli}"), app.flatpak_id.clone()])
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn flatpak(_app: &CatalogApp) -> Option<Vec<String>> {
    None
}

/// How long an app's answer is kept. Looking through every install folder and PATH for every app
/// adds up when the panel refreshes every couple of seconds, and apps aren't installed that often.
const KEEP: Duration = Duration::from_secs(15);

/// How long what is in the folders named for apps is kept: finding it can mean reading thousands of
/// folders, on a disk that would never come to rest while the panel is open.
const KEEP_FOLDERS: Duration = Duration::from_secs(5 * 60);

/// What looking for something gave: when, with which folders named for apps, and what was found.
struct Look<T> {
    at: Instant,
    folders: Vec<String>,
    found: T,
}

impl<T> Look<T> {
    /// Whether it still answers for these folders.
    fn holds(&self, keep: Duration, folders: &[String], now: Instant) -> bool {
        now.saturating_duration_since(self.at) < keep && self.folders == folders
    }
}

/// What was found the last time it was looked for, until [`forget_all`].
#[derive(Default)]
struct Looked {
    /// How to run each app's tool, by the app's id.
    apps: HashMap<String, Look<Option<Vec<String>>>>,
    /// The tools in the folders named for apps, as [`tools_under`] gives them.
    folders: Option<Look<HashMap<String, PathBuf>>>,
}

static LOOKED: LazyLock<Mutex<Looked>> = LazyLock::new(Mutex::default);

/// How to run the app's command-line tool, or `None` when the app isn't installed. `folders` are
/// the folders the user named for apps (`app_folders` in the settings), looked in first.
///
/// The answer is kept for a few seconds, for the same folders.
pub fn find_cli(app: &CatalogApp, folders: &[String]) -> Option<Vec<String>> {
    sync::lock(&LOOKED).cli(app, folders, Instant::now())
}

impl Looked {
    fn cli(&mut self, app: &CatalogApp, folders: &[String], now: Instant) -> Option<Vec<String>> {
        if let Some(look) = self.apps.get(&app.id).filter(|look| look.holds(KEEP, folders, now)) {
            // A tool that was found must still be there; one that wasn't is looked for again later.
            if look.found.as_ref().is_none_or(|cli| cli.first().is_some_and(|program| Path::new(program).is_file())) {
                return look.found.clone();
            }
        }
        // The folders the user named first: they said where their apps are.
        let named = self.in_folders(app, folders, now).map(|file| vec![file.to_string_lossy().into_owned()]);
        let cli = named.or_else(|| installed(app));
        self.apps.insert(app.id.clone(), Look { at: now, folders: folders.to_vec(), found: cli.clone() });
        cli
    }

    /// The app's tool in the folders the user named.
    fn in_folders(&mut self, app: &CatalogApp, folders: &[String], now: Instant) -> Option<PathBuf> {
        if folders.is_empty() {
            return None;
        }
        if let Some(look) = self.folders.as_ref().filter(|look| look.holds(KEEP_FOLDERS, folders, now)) {
            let tool = tool_among(app, &look.found);
            // One that has gone may only have moved.
            if tool.as_deref().is_none_or(Path::is_file) {
                return tool;
            }
        }
        tool_among(app, self.look_through(folders, now))
    }

    fn look_through(&mut self, folders: &[String], now: Instant) -> &HashMap<String, PathBuf> {
        &self.folders.insert(Look { at: now, folders: folders.to_vec(), found: tools_under(folders) }).found
    }
}

/// How far into a folder the user named the tools are looked for: the folder, and three levels
/// of folders in it (`D:\Portable\ArtCraft\PhotoCraft\bin`).
const FOLDER_DEPTH: usize = 3;
/// The folders looked through at most in each folder named, so that naming a whole drive can't
/// keep the hub busy.
const FOLDER_LIMIT: usize = 5000;

/// Whether a file's name, in lowercase, is a command-line tool's: `<binary>-cli`.
fn tool_name(lowercase: &str) -> bool {
    lowercase.strip_suffix(".exe").unwrap_or(lowercase).ends_with("-cli")
}

/// The command-line tools in these folders and the folders in them, by file name in lowercase:
/// the first folder's first, of each name the one nearest the top, and of copies as deep the
/// newest file, as an update may leave the old copy next to the new one. Nothing is read from the
/// folders' names. Links to folders aren't followed.
fn tools_under(folders: &[String]) -> HashMap<String, PathBuf> {
    // Each tool with the folder it was found in (its place in `folders`), how deep, and when it changed.
    let mut found: HashMap<String, (usize, usize, Option<std::time::SystemTime>, PathBuf)> = HashMap::new();
    for (index, folder) in folders.iter().enumerate() {
        let (mut level, mut looked) = (vec![PathBuf::from(folder)], 0);
        for depth in 0..=FOLDER_DEPTH {
            let mut next = Vec::new();
            for dir in level {
                if looked == FOLDER_LIMIT {
                    break;
                }
                looked += 1;
                let Ok(entries) = fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    let Ok(kind) = entry.file_type() else { continue };
                    let name = entry.file_name().to_string_lossy().to_lowercase();
                    if kind.is_dir() {
                        // Hidden folders and the system's ($Recycle.Bin) hold no apps.
                        if depth < FOLDER_DEPTH && !name.starts_with('.') && !name.starts_with('$') {
                            next.push(entry.path());
                        }
                    } else if tool_name(&name) && entry.path().is_file() {
                        let changed = fs::metadata(entry.path()).and_then(|meta| meta.modified()).ok();
                        let newer = match found.get(&name) {
                            None => true,
                            Some((at, deep, when, _)) => *at == index && *deep == depth && changed > *when,
                        };
                        if newer {
                            found.insert(name, (index, depth, changed, entry.path()));
                        }
                    }
                }
            }
            level = next;
        }
    }
    found.into_iter().map(|(name, (_, _, _, path))| (name, path)).collect()
}

/// The app's tool among these, by the names it may have.
fn tool_among(app: &CatalogApp, tools: &HashMap<String, PathBuf>) -> Option<PathBuf> {
    cli_names(app).iter().find_map(|name| tools.get(&paths::exe_name(name).to_lowercase()).cloned())
}

/// The ids of the apps whose command-line tool is in these folders or the folders in them, looked
/// for now: to say what a folder holds when it is named.
pub fn apps_under(folders: &[String], apps: &[CatalogApp]) -> Vec<String> {
    let mut looked = sync::lock(&LOOKED);
    let tools = looked.look_through(folders, Instant::now());
    apps.iter().filter(|app| tool_among(app, tools).is_some()).map(|app| app.id.clone()).collect()
}

/// Forgets every tool found, so the next look sees the folders as they are now.
pub fn forget_all() {
    *sync::lock(&LOOKED) = Looked::default();
}

/// The folder the hub downloads the app's command-line tool into.
pub fn tool_dir(app: &CatalogApp) -> PathBuf {
    paths::tools_dir().join(&app.id)
}

/// Forgets what was found for the app, so the next look sees a tool that was just installed.
pub fn forget(id: &str) {
    sync::lock(&LOOKED).apps.remove(id);
}

/// The desktop app's bundle (`<Name>.app`) in /Applications or ~/Applications.
#[cfg(target_os = "macos")]
pub fn mac_bundle(app: &CatalogApp) -> Option<PathBuf> {
    let names = folder_names(app);
    crate::macapp::app_dirs()
        .iter()
        .flat_map(|base| names.iter().map(move |name| base.join(format!("{name}.app"))))
        .find(|bundle| bundle.join("Contents/Info.plist").is_file())
}

#[cfg(not(target_os = "macos"))]
pub fn mac_bundle(_app: &CatalogApp) -> Option<PathBuf> {
    None
}

/// How to start the desktop app that goes with a command-line tool: next to the tool, named like
/// it without `-cli` (`figcraft-cli.exe`, `figcraft.exe`); the app in its bundle on macOS; the
/// Flatpak itself for a tool that runs in one.
pub fn find_desktop(app: Option<&CatalogApp>, cli: &[String]) -> Option<Vec<String>> {
    if let [flatpak, run, command, id] = cli {
        if run == "run" && command.starts_with("--command=") {
            return Some(vec![flatpak.clone(), run.clone(), id.clone()]);
        }
    }
    if let Some(program) = app.and_then(mac_bundle).and_then(|bundle| bundle_program(&bundle)) {
        return Some(vec![program.to_string_lossy().into_owned()]);
    }
    let tool = Path::new(cli.first()?);
    let stem = tool.file_stem()?.to_string_lossy();
    let name = stem.strip_suffix("-cli")?;
    let desktop = tool.with_file_name(format!("{name}{}", tool.extension().map(|ext| format!(".{}", ext.to_string_lossy())).unwrap_or_default()));
    desktop.is_file().then(|| vec![desktop.to_string_lossy().into_owned()])
}

/// The program a macOS app bundle runs: the one its Info.plist names, else the only one there is.
fn bundle_program(bundle: &Path) -> Option<PathBuf> {
    let dir = bundle.join("Contents").join("MacOS");
    let plist = std::fs::read_to_string(bundle.join("Contents").join("Info.plist")).unwrap_or_default();
    let named =
        plist.split("<key>CFBundleExecutable</key>").nth(1).and_then(|rest| rest.split("<string>").nth(1)).and_then(|rest| rest.split("</string>").next());
    if let Some(program) = named.map(|name| dir.join(name.trim())).filter(|program| program.is_file()) {
        return Some(program);
    }
    let programs: Vec<PathBuf> = std::fs::read_dir(&dir).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect();
    match programs.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

/// Whether the desktop app is installed but its command-line tool isn't, and the hub can fetch it.
pub fn cli_fetchable(app: &CatalogApp) -> bool {
    !app.repo.is_empty() && mac_bundle(app).is_some()
}

/// The app's tool where apps are installed, where the hub puts the ones it fetches, and on PATH.
fn installed(app: &CatalogApp) -> Option<Vec<String>> {
    let names = cli_names(app);
    let fetched = tool_dir(app);
    for dir in install_dirs(app).into_iter().chain(std::iter::once(fetched)) {
        for name in &names {
            let file = dir.join(paths::exe_name(name));
            if file.is_file() {
                return Some(vec![file.to_string_lossy().into_owned()]);
            }
        }
    }
    for name in &names {
        if let Some(file) = paths::find_in_path(name) {
            return Some(vec![file.to_string_lossy().into_owned()]);
        }
    }
    flatpak(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    /// A made-up folder of portable apps, with a tool at each depth, in a hidden folder and in the
    /// system's, and a file that isn't a tool.
    fn portable_folder(name: &str) -> Folder {
        let dir = Folder::new(name);
        for (folder, tool) in [
            ("", "deckcraft-cli"),
            ("ArtCraft/PdfCraft", "pdfcraft-cli"),
            ("ArtCraft/GridCraft/bin", "gridcraft-cli"),
            ("a/b/c", "lightcraft-cli"),
            ("a/b/c/d", "wordcraft-cli"),
            (".hidden", "figcraft-cli"),
            ("$Recycle.Bin", "vectorcraft-cli"),
            ("ArtCraft/PhotoCraft", "photocraft"),
        ] {
            let folder = dir.join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(paths::exe_name(tool)), b"").unwrap();
        }
        dir
    }

    fn app(id: &str) -> CatalogApp {
        CatalogApp { id: id.into(), binary: id.into(), ..Default::default() }
    }

    /// The tools in a folder named for apps are found three folders down at most, not in hidden
    /// folders or the system's, and only files named like a tool count.
    #[test]
    fn a_folder_named_for_apps_is_looked_through_three_levels_down() {
        let dir = portable_folder("levels");
        let folders = vec![dir.to_string_lossy().into_owned()];
        let apps: Vec<CatalogApp> =
            ["deckcraft", "pdfcraft", "gridcraft", "lightcraft", "wordcraft", "figcraft", "vectorcraft", "photocraft"].map(app).to_vec();
        assert_eq!(apps_under(&folders, &apps), ["deckcraft", "pdfcraft", "gridcraft", "lightcraft"]);
        assert_eq!(tool_among(&app("gridcraft"), &tools_under(&folders)), Some(dir.join("ArtCraft/GridCraft/bin").join(paths::exe_name("gridcraft-cli"))));
    }

    /// The tool nearest the top wins, and of two folders the first one's.
    #[test]
    fn the_tool_nearest_the_top_of_the_first_folder_wins() {
        let (first, second) = (portable_folder("first"), portable_folder("second"));
        let tool = paths::exe_name("pdfcraft-cli");
        std::fs::write(second.join(&tool), b"").unwrap();
        let both = |a: &Path, b: &Path| vec![a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()];
        assert_eq!(tool_among(&app("pdfcraft"), &tools_under(&both(&second, &first))), Some(second.join(&tool)));
        assert_eq!(tool_among(&app("pdfcraft"), &tools_under(&both(&first, &second))), Some(first.join("ArtCraft/PdfCraft").join(&tool)));
    }

    /// Of several copies of a tool as deep in a folder, the newest file is used: the folders' names
    /// say nothing, so the newest wins whichever name comes first or last.
    #[test]
    fn of_copies_as_deep_the_newest_file_wins_whatever_the_folders_are_called() {
        let tool = paths::exe_name("designcraft-cli");
        let now = std::time::SystemTime::now();
        for newest in 0..3 {
            let dir = Folder::new("copies");
            let mut placed = Vec::new();
            for (index, name) in ["a", "m", "z"].iter().enumerate() {
                let folder = dir.join(name);
                std::fs::create_dir_all(&folder).unwrap();
                let file = std::fs::File::create(folder.join(&tool)).unwrap();
                let age = if index == newest { 60 } else { 3600 * (index as u64 + 1) };
                file.set_modified(now - std::time::Duration::from_secs(age)).unwrap();
                placed.push(folder.join(&tool));
            }
            let folders = vec![dir.to_string_lossy().into_owned()];
            assert_eq!(tool_among(&app("designcraft"), &tools_under(&folders)), Some(placed[newest].clone()), "the newest in {}", ["a", "m", "z"][newest]);
        }
    }

    /// What was found is kept for the same folders only: a folder named, or taken away, is seen at
    /// once.
    #[test]
    fn a_folder_named_or_taken_away_is_seen_at_once() {
        let dir = portable_folder("named");
        let made_up = app("zz-portable-only");
        std::fs::write(dir.join(paths::exe_name("zz-portable-only-cli")), b"").unwrap();
        let folders = vec![dir.to_string_lossy().into_owned()];
        assert_eq!(find_cli(&made_up, &[]), None);
        assert_eq!(find_cli(&made_up, &folders), Some(vec![dir.join(paths::exe_name("zz-portable-only-cli")).to_string_lossy().into_owned()]));
        assert_eq!(find_cli(&made_up, &[]), None);
    }

    /// The folders named are looked through once for every app and refresh of the panel, whatever is
    /// put there meanwhile, until the hub is told to look again or a tool found there is gone.
    #[test]
    fn named_folders_are_looked_through_again_only_for_a_reason() {
        let dir = Folder::new("looked-through");
        let folders = vec![dir.to_string_lossy().into_owned()];
        let place = |id: &str, folder: &str| {
            let file = dir.join(folder).join(paths::exe_name(&format!("{id}-cli")));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, b"").unwrap();
            Some(vec![file.to_string_lossy().into_owned()])
        };
        let (first, second) = (app("zz-first"), app("zz-second"));
        let (mut looked, start) = (Looked::default(), Instant::now());
        let at = place("zz-first", "a");
        assert_eq!(looked.cli(&first, &folders, start), at);
        let new = place("zz-second", "b");
        assert_eq!(looked.cli(&second, &folders, start + KEEP * 2), None, "not looked through for each app");
        // After a few minutes it is, and at once when a tool found there has gone.
        assert_eq!(looked.cli(&second, &folders, start + KEEP_FOLDERS), new);
        fs::rename(dir.join("a"), dir.join("moved")).unwrap();
        let moved = place("zz-first", "moved");
        assert_eq!(looked.cli(&first, &folders, start + KEEP_FOLDERS + KEEP), moved);
    }

    /// "Look again" sees an app put in a folder a moment ago.
    #[test]
    fn once_told_to_forget_the_next_look_sees_what_is_there_now() {
        let dir = Folder::new("forget");
        let (folders, late) = (vec![dir.to_string_lossy().into_owned()], app("zz-late"));
        assert_eq!(find_cli(&late, &folders), None);
        let file = dir.join(paths::exe_name("zz-late-cli"));
        fs::write(&file, b"").unwrap();
        forget_all();
        assert_eq!(find_cli(&late, &folders), Some(vec![file.to_string_lossy().into_owned()]));
    }

    #[test]
    fn tool_names_follow_the_catalog() {
        let app = CatalogApp { id: "pdfcraft".into(), binary: "pdfcraft".into(), former_ids: vec!["printcraft".into()], ..Default::default() };
        assert_eq!(cli_names(&app), ["pdfcraft-cli", "printcraft-cli"]);
        let nameless = CatalogApp { id: "newcraft".into(), ..Default::default() };
        assert_eq!(cli_names(&nameless), ["newcraft-cli"]);
    }

    #[test]
    fn the_desktop_app_is_next_to_its_tool() {
        let dir = Folder::new("desktop");
        let tool = dir.join(paths::exe_name("figcraft-cli"));
        let app = dir.join(paths::exe_name("figcraft"));
        std::fs::write(&tool, b"").unwrap();
        let cli = vec![tool.to_string_lossy().into_owned()];
        // Not installed with it: nothing to open.
        assert_eq!(find_desktop(None, &cli), None);
        std::fs::write(&app, b"").unwrap();
        assert_eq!(find_desktop(None, &cli), Some(vec![app.to_string_lossy().into_owned()]));
        // A tool that isn't called `<app>-cli` says nothing about its app.
        assert_eq!(find_desktop(None, &[app.to_string_lossy().into_owned()]), None);

        let flatpak: Vec<String> = ["/usr/bin/flatpak", "run", "--command=figcraft-cli", "com.example.FigCraft"].map(String::from).to_vec();
        assert_eq!(find_desktop(None, &flatpak).unwrap(), ["/usr/bin/flatpak", "run", "com.example.FigCraft"]);
    }
}
