//! Taking the hub off this computer: what `crafthub uninstall` and the panel's "Uninstall…" do.
//!
//! 1. Every app is turned off: its server stops and it is taken out of every AI client.
//! 2. The macOS app, "Craft MCP Hub", is deleted from Applications, and on Linux its entry in the
//!    app menu and its icons.
//! 3. `crafthub` and `crafthub-panel` are deleted from the folder the install script put them in.
//!    On Windows, where a running program can't be deleted, they are left for the person to delete.
//! 4. The hub's folder (`~/.crafthub`) is emptied of what the hub keeps there, then deleted.
//!
//! The ArtCraft apps themselves are left alone. Only files the hub itself makes are deleted, by
//! name, so a `CRAFTHUB_HOME` pointing at a folder holding other things loses nothing else.
//!
//! What there is to do is one list of [`Step`]s, which the plan prints, the summary counts and the
//! run carries out.

use crate::clients::{self, Registration};
use crate::config::{Config, Unreadable};
use crate::hub::{self, ActionError, App, Hub};
use crate::{linuxapp, macapp, paths};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

const PROGRAMS: [&str; 2] = ["crafthub", "crafthub-panel"];

/// The folder the install script put the programs in: another than the usual one is noted by it.
fn install_dir() -> PathBuf {
    let noted = fs::read_to_string(paths::install_dir_file()).ok().map(|dir| PathBuf::from(dir.trim_start_matches('\u{feff}').trim()));
    let told = || std::env::var_os("CRAFTHUB_INSTALL_DIR").map(PathBuf::from);
    noted.filter(|dir| dir.is_absolute()).or_else(|| told().filter(|dir| !dir.as_os_str().is_empty())).unwrap_or_else(usual_dir)
}

fn usual_dir() -> PathBuf {
    if cfg!(windows) {
        paths::bin_dir()
    } else {
        paths::home_dir().join(".local/bin")
    }
}

/// The folders to look for the programs in. Also the usual one: an install goes there once the
/// folder of one's choice is gone, as each without one did up to version 1.2.2, and the note stays.
fn install_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![install_dir()];
    let usual = usual_dir();
    if !paths::same_path(&dirs[0].to_string_lossy(), &usual.to_string_lossy()) {
        dirs.push(usual);
    }
    dirs
}

/// The installed programs in this folder, as files or as links into the macOS app.
fn programs_in(dir: &Path) -> Vec<PathBuf> {
    let file = |name: &str| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    PROGRAMS.iter().map(|name| file(name)).filter(|file| fs::symlink_metadata(file).is_ok()).collect()
}

/// The Start menu shortcut the Windows install script makes.
fn start_menu_shortcut() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA").filter(|_| cfg!(windows))?;
    let shortcut = PathBuf::from(appdata).join("Microsoft/Windows/Start Menu/Programs/Craft MCP Hub.lnk");
    shortcut.is_file().then_some(shortcut)
}

/// Whether the hub's folder holds anything the hub put there.
fn hub_files_present(home: &Path) -> bool {
    paths::HUB_FILES.iter().any(|name| fs::symlink_metadata(home.join(name)).is_ok())
}

/// One thing uninstalling does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Stop an app's server and take the app out of every AI client.
    TurnOff {
        id: String,
        name: String,
        /// Whether it is set up. Settings that can't be read don't say.
        set_up: bool,
    },
    DeleteApp(PathBuf),
    /// The entry in Linux's app menu, and its icons.
    DeleteMenuEntry,
    DeleteShortcut(PathBuf),
    DeleteProgram(PathBuf),
    /// The programs in this folder stay: the one doing this may be among them, and Windows doesn't
    /// delete a running program.
    LeavePrograms(PathBuf),
    /// Everything the hub keeps in this folder, then the folder if nothing else is in it.
    DeleteHubFiles {
        home: PathBuf,
        /// The settings stay when they can't be read, for what they may say, with why they can't.
        keep_settings: Option<Unreadable>,
    },
}

/// Everything uninstalling does, in order. `apps` are the hub's, as [`Hub::apps`] finds them.
pub fn steps(apps: &[App]) -> Vec<Step> {
    let unreadable = Config::load().unreadable;
    let turn_off = |app: &App| Step::TurnOff { id: app.id.clone(), name: app.name.clone(), set_up: app.configured };
    let mut steps: Vec<Step> = if unreadable.is_none() {
        apps.iter().filter(|app| app.configured).map(turn_off).collect()
    } else {
        // Settings that can't be read don't say which apps are on: every app the hub knows is taken
        // out of every client then, with its live server.
        let hub = Hub::load();
        apps.iter().flat_map(|app| [Some(turn_off(app)), hub.app(&hub::live_id(&app.id)).as_ref().map(turn_off)]).flatten().collect()
    };
    steps.extend(macapp::all_installed().into_iter().map(Step::DeleteApp));
    if !linuxapp::installed_files().is_empty() {
        steps.push(Step::DeleteMenuEntry);
    }
    for dir in install_dirs() {
        let programs = programs_in(&dir);
        if cfg!(not(windows)) {
            steps.extend(programs.into_iter().map(Step::DeleteProgram));
        } else if !programs.is_empty() {
            steps.push(Step::LeavePrograms(dir));
        }
    }
    steps.extend(start_menu_shortcut().map(Step::DeleteShortcut));
    let home = paths::hub_home();
    if hub_files_present(&home) {
        steps.push(Step::DeleteHubFiles { home, keep_settings: unreadable });
    }
    steps
}

/// The AI clients that have any of these apps from the hub.
fn clients_with(apps: &[&str]) -> Vec<&'static str> {
    let has_one = |client: &&clients::Client| {
        client.registered().is_some_and(|servers| apps.iter().any(|app| clients::registration(&servers, app) == Registration::Ours))
    };
    clients::all().into_iter().filter(has_one).map(|client| client.name).collect()
}

/// What uninstalling would do, one line each, for people to read before they agree. `apps` are the
/// hub's, as [`Hub::apps`] finds them.
pub fn plan(apps: &[App]) -> Vec<String> {
    said(&steps(apps), clients_with)
}

/// These steps as the plan has them: one line each, the apps in one.
fn said(steps: &[Step], clients_with: impl Fn(&[&str]) -> Vec<&'static str>) -> Vec<String> {
    let turned_off: Vec<_> =
        steps.iter().filter_map(|step| if let Step::TurnOff { id, name, set_up } = step { Some((id, name, set_up)) } else { None }).collect();
    let set_up: Vec<&str> = turned_off.iter().filter(|(_, _, set_up)| **set_up).map(|(_, name, _)| name.as_str()).collect();
    let mut lines = Vec::new();
    if !set_up.is_empty() {
        lines.push(format!("Turn off {} and take them out of every AI client", set_up.join(", ")));
    } else if !turned_off.is_empty() {
        let ids: Vec<&str> = turned_off.iter().map(|(id, _, _)| id.as_str()).collect();
        let clients = clients_with(&ids);
        let from = if clients.is_empty() { "every AI client".to_string() } else { clients.join(", ") };
        lines.push(format!("Turn off every app the hub knows, as its settings can't be read to tell which are on, and take them out of {from}"));
    }
    for step in steps {
        lines.push(match step {
            Step::TurnOff { .. } => continue,
            Step::DeleteApp(path) | Step::DeleteProgram(path) => format!("Delete {}", path.display()),
            Step::DeleteMenuEntry => format!("Delete the app menu entry ({}) and its icons ({})", linuxapp::desktop_file().display(), linuxapp::icon_files()),
            Step::DeleteShortcut(path) => format!("Delete the Start menu shortcut ({})", path.display()),
            Step::LeavePrograms(dir) => format!("Leave the programs in {} for you to delete: a program can't delete itself while it runs", dir.display()),
            Step::DeleteHubFiles { home, keep_settings: None } => {
                format!("Delete {} (settings, access token, logs, backups, downloaded tools)", home.display())
            }
            Step::DeleteHubFiles { home, keep_settings: Some(_) } => {
                format!("Delete {} (access token, logs, backups, downloaded tools), and keep config.toml, which can't be read", home.display())
            }
        });
    }
    lines
}

/// What uninstalling would do, in three parts, for the panel to say in a few words.
#[derive(Clone)]
pub struct Summary {
    /// The apps that are set up, which are turned off and taken out of the clients.
    pub apps: usize,
    /// The AI clients they are taken out of: the enabled ones.
    pub clients: Vec<&'static str>,
    /// Whether there are programs to delete: the app, the programs, a shortcut or menu entry.
    pub programs: bool,
    /// Whether there is a hub folder to delete, with its settings, logs and downloaded tools.
    pub data: bool,
}

pub fn summary(apps: &[App]) -> Summary {
    let steps = steps(apps);
    let ids: Vec<&str> = steps.iter().filter_map(|step| if let Step::TurnOff { id, .. } = step { Some(id.as_str()) } else { None }).collect();
    let config = Config::load();
    let clients = match &config.unreadable {
        None => clients::enabled(&config).iter().map(|client| client.name).collect(),
        Some(_) => clients_with(&ids),
    };
    let any = |stage| steps.iter().any(|step| step.stage() == stage);
    Summary { apps: ids.len(), clients, programs: any(Stage::Programs), data: any(Stage::Data) }
}

/// The part of uninstalling under way, for [`run`] to say. In the order they are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Turning the apps off and taking them out of the clients.
    Apps,
    /// Deleting the app, the programs, and their shortcut or menu entry.
    Programs,
    /// Deleting the hub's folder.
    Data,
}

/// Why a step of uninstalling couldn't be done. As text, it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undone {
    /// The app may still be in some AI client, or its server run.
    TurnOff(ActionError),
    /// This file or folder is still there, for what the system says.
    Delete { path: PathBuf, why: String },
    /// The settings are kept, as they can't be read: why.
    KeepSettings(Unreadable),
    /// The hub broke down half-way, with these words.
    Other(String),
}

impl fmt::Display for Undone {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Undone::TurnOff(error) => error.fmt(f),
            Undone::Delete { path, why } => write!(f, "could not delete {}: {why}", path.display()),
            Undone::KeepSettings(why) => write!(f, "{why}: it may name custom apps still in an AI client"),
            Undone::Other(why) => f.write_str(why),
        }
    }
}

/// What the person deletes by hand once the hub is gone. As text, it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOver {
    /// The folder the hub's programs are in, which goes with them when nothing else is in it.
    pub folder: PathBuf,
    /// The programs alone, in a folder that holds other things.
    pub programs: Option<Vec<PathBuf>>,
}

impl fmt::Display for LeftOver {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const PATH: &str = "(Settings → \"Edit environment variables for your account\")";
        let folder = self.folder.display();
        match &self.programs {
            None => write!(f, "Delete {folder} once this window is closed, and take it out of your PATH {PATH}."),
            Some(programs) => {
                let programs = programs.iter().map(|file| file.display().to_string()).collect::<Vec<_>>().join(" and ");
                write!(f, "Delete {programs} once this window is closed, and take {folder} out of your PATH if nothing else there needs it {PATH}.")
            }
        }
    }
}

/// Removes a file, a link or a folder, whichever `path` is. A missing one is fine.
fn remove(path: &Path) -> Result<(), Undone> {
    let Ok(meta) = fs::symlink_metadata(path) else { return Ok(()) };
    let result = if meta.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    result.map_err(|e| Undone::Delete { path: path.to_path_buf(), why: e.to_string() })
}

impl Step {
    fn stage(&self) -> Stage {
        match self {
            Step::TurnOff { .. } => Stage::Apps,
            Step::DeleteApp(_) | Step::DeleteMenuEntry | Step::DeleteShortcut(_) | Step::DeleteProgram(_) | Step::LeavePrograms(_) => Stage::Programs,
            Step::DeleteHubFiles { .. } => Stage::Data,
        }
    }

    /// Does it. Returns what was done and what could not be.
    fn run(&self) -> Vec<(String, Result<(), Undone>)> {
        match self {
            Step::TurnOff { id, name, set_up } => {
                let what = if *set_up { format!("{name} turned off") } else { format!("{name} taken out of the AI clients") };
                vec![(what, hub::turn_off(id).map_err(Undone::TurnOff))]
            }
            Step::DeleteApp(path) | Step::DeleteProgram(path) => vec![(format!("{} deleted", path.display()), remove(path))],
            Step::DeleteMenuEntry => {
                let deleted = linuxapp::uninstall().map_err(|(path, why)| Undone::Delete { path, why });
                vec![("App menu entry and its icons deleted".to_string(), deleted)]
            }
            Step::DeleteShortcut(path) => vec![("Start menu shortcut deleted".to_string(), remove(path))],
            Step::LeavePrograms(_) => Vec::new(),
            Step::DeleteHubFiles { home, keep_settings } => {
                let mut done = vec![delete_hub_files(home, keep_settings.is_some())];
                if let Some(why) = keep_settings {
                    done.push((format!("{} kept", paths::config_file().display()), Err(Undone::KeepSettings(why.clone()))));
                }
                done
            }
        }
    }

    /// What it leaves for the person to do by hand.
    fn left_over(&self) -> Option<LeftOver> {
        let Step::LeavePrograms(dir) = self else { return None };
        let hubs = |entry: fs::DirEntry| entry.file_name().to_string_lossy().starts_with("crafthub");
        let alone = fs::read_dir(dir).into_iter().flatten().flatten().all(hubs);
        Some(LeftOver { folder: dir.clone(), programs: (!alone).then(|| programs_in(dir)) })
    }
}

/// Deletes what the hub keeps in its folder, and the folder when nothing else is in it.
fn delete_hub_files(home: &Path, keep_settings: bool) -> (String, Result<(), Undone>) {
    let mut outcome = Ok(());
    for name in paths::HUB_FILES.into_iter().filter(|name| !(keep_settings && *name == "config.toml")) {
        if let Err(why) = remove(&home.join(name)) {
            outcome = Err(why);
        }
    }
    // Languages the person added are theirs, and so is what is left in `bin`; empty folders aren't.
    let _ = fs::remove_dir(paths::lang_dir());
    let _ = fs::remove_dir(paths::bin_dir());
    // Half-written files a crash left behind.
    for entry in fs::read_dir(home).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().contains(".crafthub-tmp-") {
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(home);
    let what = if home.exists() && outcome.is_ok() {
        format!("The hub's files deleted from {} (other files in it were kept)", home.display())
    } else {
        format!("{} deleted", home.display())
    };
    (what, outcome)
}

/// What uninstalling did.
pub struct Uninstalled {
    /// Each thing done, with its part, or why it could not be.
    pub done: Vec<(Stage, String, Result<(), Undone>)>,
    /// What is left to do by hand, in each folder.
    pub left_over: Vec<LeftOver>,
}

/// Uninstalls the hub, telling `progress` as each part begins. It carries on past a step that
/// fails, so as much as possible is gone.
pub fn run(mut progress: impl FnMut(Stage)) -> Uninstalled {
    let steps = steps(&Hub::load().apps());
    // Worked out before the note of where the programs are is deleted with the rest.
    let left_over = steps.iter().filter_map(Step::left_over).collect();
    let mut done = Vec::new();
    for stage in [Stage::Apps, Stage::Programs, Stage::Data] {
        progress(stage);
        for step in steps.iter().filter(|step| step.stage() == stage) {
            done.extend(step.run().into_iter().map(|(what, outcome)| (stage, what, outcome)));
        }
    }
    Uninstalled { done, left_over }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn_off(id: &str, set_up: bool) -> Step {
        Step::TurnOff { id: id.to_string(), name: id.to_uppercase(), set_up }
    }

    /// The plan is what the person agrees to: it has a line for every step, and no other.
    #[test]
    fn the_plan_says_every_step() {
        let home = || PathBuf::from("hub");
        let files = |keep_settings| Step::DeleteHubFiles { home: home(), keep_settings };
        let clients = |_: &[&str]| vec!["Cursor", "Codex"];
        let steps = [turn_off("a", true), turn_off("b", true), Step::DeleteProgram("p".into()), Step::LeavePrograms("bin".into()), files(None)];
        assert_eq!(
            said(&steps, clients),
            [
                "Turn off A, B and take them out of every AI client",
                "Delete p",
                "Leave the programs in bin for you to delete: a program can't delete itself while it runs",
                "Delete hub (settings, access token, logs, backups, downloaded tools)",
            ]
        );
        let no = || Unreadable { file: "config.toml".into(), why: "no".to_string() };
        let steps = [turn_off("a", false), turn_off("a-live", false), files(Some(no()))];
        assert_eq!(
            said(&steps, clients),
            [
                "Turn off every app the hub knows, as its settings can't be read to tell which are on, and take them out of Cursor, Codex",
                "Delete hub (access token, logs, backups, downloaded tools), and keep config.toml, which can't be read",
            ]
        );
        assert!(said(&[], clients).is_empty());
    }

    /// The programs to delete by hand: with their folder, or alone when other things are in it.
    #[test]
    fn what_is_left_is_said_with_where_it_is() {
        let left = |programs: Option<Vec<PathBuf>>| LeftOver { folder: "bin".into(), programs }.to_string();
        let path = "(Settings → \"Edit environment variables for your account\")";
        assert_eq!(left(None), format!("Delete bin once this window is closed, and take it out of your PATH {path}."));
        assert_eq!(
            left(Some(vec!["a".into(), "b".into()])),
            format!("Delete a and b once this window is closed, and take bin out of your PATH if nothing else there needs it {path}.")
        );
        let undone = Undone::Delete { path: "bin".into(), why: "in use".to_string() };
        assert_eq!(undone.to_string(), "could not delete bin: in use");
        let settings = Undone::KeepSettings(Unreadable { file: "config.toml".into(), why: "no".to_string() });
        assert_eq!(settings.to_string(), "config.toml can't be read: no: it may name custom apps still in an AI client");
    }
}
