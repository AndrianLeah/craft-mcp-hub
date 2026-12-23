//! The apps as the hub sees them, and what can be done with them: add, turn on and off, move to
//! another port, check.

use crate::catalog::{self, Catalog, CatalogApp};
use crate::clients::{self, Snapshot};
use crate::config::{self, AppConfig, Config, CustomClient, LiveConfig, LIVE_SUFFIX};
use crate::control::{self, CheckOk, Probe, Status};
use crate::profiles::{self, LiveProfile, Profile, Start};
use crate::{agent_link, discover, fetch, paths, proc, timefmt, VERSION};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

mod actions;
mod folders;
mod live;
mod state;
pub use actions::*;
pub use folders::*;
pub use live::*;
pub use state::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Official,
    Community,
    /// Added by the user: a fork or a build the catalog doesn't know.
    Custom,
}

#[derive(Debug, Clone)]
pub struct App {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub origin: Origin,
    pub color: [u8; 3],
    /// How to run the app's command-line tool; `None` when the app isn't installed.
    pub cli: Option<Vec<String>>,
    /// The desktop app is installed but its command-line tool isn't, and the hub can fetch it (macOS,
    /// where the ArtCraft launcher installs only the desktop app).
    pub fetchable: bool,
    pub profile: Profile,
    /// Whether the tool has the agent link, once asked (see [`App::agent_link`]).
    agent_link: OnceLock<bool>,
    /// The port of the app's server: the configured one, else the default it would get.
    pub port: u16,
    /// Whether the app has been added to the hub.
    pub configured: bool,
    /// How long its engine may sit with no session before the server stops it; `None` never.
    pub idle_stop: Option<Duration>,
    /// How long its engine may go without a request while sessions stay connected.
    pub quiet_stop: Option<Duration>,
    /// The folders chosen for the engine; `None` or an empty list for any file.
    roots: Option<Vec<String>>,
    /// For an engine that saves into one folder only: the one chosen, if any.
    save_root: Option<String>,
    /// For an app's live server (`<app>-live`): the desktop app it drives.
    pub live: Option<Live>,
}

/// The files an app's engine may use, as they were chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// The folders it is kept to, and everything in them; none for any file.
    pub folders: Vec<String>,
    /// For any file: the engine has no file access without folders, so it is given every drive
    /// of the computer instead, or one drive when it takes one folder only.
    pub every_drive: bool,
    /// That one drive: the home folder's.
    pub drive: Option<String>,
    /// For an engine that saves into one folder only: that folder.
    pub save: Option<String>,
}

impl Files {
    pub fn any(&self) -> bool {
        self.folders.is_empty()
    }

    /// In a few words: "any file you can open", "only D:\Photos".
    pub fn describe(&self) -> String {
        let what = match self.folders.as_slice() {
            [] if self.every_drive => match &self.drive {
                Some(drive) => format!("any file on {drive}"),
                None => "any file on this computer's drives".to_string(),
            },
            [] => "any file you can open".to_string(),
            folders => format!("only {}", folders.join(", ")),
        };
        match &self.save {
            Some(save) if self.folders.len() != 1 => format!("{what}; it saves only into {save}"),
            _ => what,
        }
    }
}

/// What an app's live server drives: the desktop app, open on the person's screen, which the hub
/// opens with a control port and the app's command-line tool attaches to.
#[derive(Debug, Clone)]
pub struct Live {
    /// The app this is the live server of.
    pub base: String,
    /// The port of the desktop app's control server.
    pub control: u16,
    /// How to start the desktop app; `None` when it wasn't found.
    pub desktop: Option<Vec<String>>,
    /// How the tool attaches to it.
    pub attach: LiveProfile,
    /// For a tool with the agent link: the folders the app may keep its settings in, where its
    /// window says that it accepts agents. The tool finds the window there by itself, so the app is
    /// opened plainly, with no control port. `None` for a tool that attaches to the control port.
    pub window: Option<Vec<PathBuf>>,
}

impl App {
    pub fn installed(&self) -> bool {
        self.cli.is_some()
    }

    /// Whether the app can be turned on: installed, or its tool can be fetched first.
    pub fn available(&self) -> bool {
        self.installed() || self.fetchable
    }

    /// Whether the engine can be told which folders it may read and write. For a live server: the
    /// desktop app, when the hub opens it; or the tool with the agent link that needs them.
    pub fn confinable(&self) -> bool {
        !self.profile.root_flags.is_empty()
            && self.live.as_ref().is_none_or(|live| if live.window.is_some() { self.profile.root_required } else { live.attach.roots })
    }

    /// [`App::can_go_live`] as far as it is known without running the app's tool; `None` when its
    /// help has to be read first (see [`read_tools`]).
    pub fn known_to_go_live(&self) -> Option<bool> {
        if self.live.is_some() || self.profile.live.is_some() || !self.installed() {
            return Some(self.live.is_none() && self.profile.live.is_some());
        }
        let known = self.agent_link.get().copied().or_else(|| profiles::known_agent_link(self.cli.as_deref()?))?;
        Some(*self.agent_link.get_or_init(|| known))
    }

    /// The app whose settings this server uses: the app itself, or the one this is the live server of.
    pub fn base_id(&self) -> &str {
        self.live.as_ref().map_or(&self.id, |live| &live.base)
    }

    /// Whether the app's tool can also drive its desktop app, through a live server.
    pub fn can_go_live(&self) -> bool {
        self.live.is_none() && self.drives_window()
    }

    /// Whether the tool has the agent link (see [`profiles::agent_link`]): its plain `mcp` works in
    /// the app's open window. Asked once for each app listed, and the first time for a version of
    /// the tool it runs it, which can take seconds: not for a window's drawing thread.
    pub fn agent_link(&self) -> bool {
        *self.agent_link.get_or_init(|| self.cli.as_deref().is_some_and(profiles::agent_link))
    }

    /// Whether the app's tool can drive its open window: with the agent link, or the profile's way.
    pub fn drives_window(&self) -> bool {
        self.profile.live.is_some() || self.agent_link()
    }

    /// The files the engine may use: `None` for an engine that can't be confined.
    ///
    /// Until folders are chosen it is any file, as when the app's tool runs on its own.
    pub fn files(&self) -> Option<Files> {
        if !self.confinable() {
            return None;
        }
        let profile = &self.profile;
        let mut folders = self.roots.clone().unwrap_or_default();
        if !profile.multi_root {
            folders.truncate(1);
        }
        let every_drive = folders.is_empty() && profile.root_required;
        let drive = (every_drive && !profile.multi_root).then(paths::home_drive);
        // An engine left free to use any file has no folder to save into.
        let save = (profile.single_write_root && (!folders.is_empty() || every_drive)).then(|| match &self.save_root {
            Some(save) if folders.is_empty() || folders.contains(save) => save.clone(),
            _ => folders.first().cloned().unwrap_or_else(paths::home_drive),
        });
        Some(Files { folders, every_drive, drive, save })
    }

    /// The folders the engine is given, to read from and to write to: none for any file, unless
    /// it has no file access without folders.
    fn given_folders(&self) -> Option<(Vec<String>, Vec<String>)> {
        let files = self.files()?;
        let mut read = match files.folders {
            _ if files.every_drive => files.drive.map_or_else(paths::drives, |drive| vec![drive]),
            folders => folders,
        };
        let write = match &files.save {
            Some(save) => vec![save.clone()],
            None => read.clone(),
        };
        // What it saves, it may open again.
        for folder in &write {
            let covered = read.iter().any(|reading| Path::new(folder).starts_with(reading));
            if !covered && self.profile.multi_root {
                read.push(folder.clone());
            }
        }
        Some((read, write))
    }

    /// Every folder the engine is given, to read or to write; none for any file. They are its
    /// answer to `roots/list`.
    pub fn given_roots(&self) -> Vec<String> {
        let (mut folders, write) = self.given_folders().unwrap_or_default();
        for folder in write {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    /// The engine's folder options for the files it may use.
    fn root_args(&self) -> Vec<String> {
        let Some((read, write)) = self.given_folders() else { return Vec::new() };
        if read.is_empty() && write.is_empty() {
            // Any file: an engine that keeps to folders of its own is told not to.
            return self.profile.any_args.clone();
        }
        let given = |flag: &String, folders: Vec<String>| folders.into_iter().flat_map(|folder| [flag.clone(), folder]).collect::<Vec<_>>();
        match self.profile.root_flags.as_slice() {
            // One flag for both directions.
            [both] => given(both, self.given_roots()),
            // Always both directions: an engine given one kind of root has no access of the other kind.
            [reading, writing, ..] => [given(reading, read), given(writing, write)].concat(),
            [] => Vec::new(),
        }
    }

    /// The full command line of the app's windowless MCP engine; for a live server, the tool
    /// attached to the desktop app.
    pub fn engine_command(&self) -> Option<Vec<String>> {
        let cli = self.cli.as_ref()?;
        let mut command = cli.clone();
        if self.live.as_ref().is_some_and(|live| live.window.is_some()) {
            // The hub opens the app when no window accepts agents, so the tool neither opens it nor
            // works without it. Some tools want the folders, and check that the window's agent
            // folders lie inside them; others would work without a window if given them.
            command.extend(self.profile.args.iter().filter(|arg| *arg != profiles::HEADLESS).cloned());
            command.extend(["--when-closed", "error"].map(String::from));
            if self.profile.root_required {
                command.extend(self.root_args());
            }
            return Some(command);
        }
        if let Some(live) = &self.live {
            command.extend(live.attach.args_for(live.control));
            command.extend(self.token_args());
            return Some(command);
        }
        command.extend(self.profile.args.iter().cloned());
        // A tool with the agent link would send the calls to the app's open window, or open it,
        // once the person lets agents use the app: this server's engine is the windowless one.
        if self.agent_link() && !self.profile.args.iter().any(|arg| arg == profiles::HEADLESS) {
            command.push(profiles::HEADLESS.to_string());
        }
        command.extend(self.root_args());
        Some(command)
    }

    /// For a live server: how the hub opens the desktop app, with its control server on the
    /// control port and, when it takes them, the app's folders. `None` when it wasn't found.
    pub fn desktop_command(&self) -> Option<Vec<String>> {
        let live = self.live.as_ref()?;
        let mut command = live.desktop.clone()?;
        // A window started with a control port never accepts agents.
        if live.window.is_some() {
            return Some(command);
        }
        command.extend(["--control".to_string(), live.control.to_string()]);
        if live.attach.roots {
            command.extend(self.root_args());
        }
        command.extend(self.token_args());
        Some(command)
    }

    /// What the engine and the desktop app are given in their environment: for an app whose
    /// control server starts only with a token there, the token, made the first time.
    pub fn control_env(&self) -> Vec<(String, String)> {
        match self.live.as_ref().filter(|live| live.window.is_none()).and_then(|live| live.attach.token_env.as_ref()) {
            Some(name) => live_token(self.base_id()).map(|token| vec![(name.clone(), token)]).unwrap_or_default(),
            None => Vec::new(),
        }
    }

    /// The control token's file, given to both the desktop app and the tool, for apps whose
    /// control server wants one.
    fn token_args(&self) -> Vec<String> {
        match self.live.as_ref().filter(|live| live.window.is_none()).and_then(|live| live.attach.token_file.as_ref()) {
            Some(flag) => vec![flag.clone(), live_token_file(self.base_id()).to_string_lossy().into_owned()],
            None => Vec::new(),
        }
    }

    /// The app's settings files that list its recent libraries.
    pub fn recent_files(&self) -> Vec<PathBuf> {
        let base = paths::app_config_dir();
        self.profile.settings.iter().flat_map(|folder| ["ui.json", "recent-catalogs.json"].map(|file| base.join(folder).join(file))).collect()
    }
}

/// A stable colour for an app the catalog gives none.
fn color_for(id: &str) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 6] = [[195, 139, 255], [91, 209, 230], [245, 185, 53], [61, 214, 140], [255, 107, 74], [140, 155, 255]];
    PALETTE[id.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b as usize)) % PALETTE.len()]
}

pub struct Hub {
    pub config: Config,
    pub catalog: Catalog,
    /// Whether the apps' tools may be run, to read what their help says they can do.
    runs_tools: bool,
}

impl Hub {
    pub fn load() -> Hub {
        Hub { config: Config::load(), catalog: catalog::load(), runs_tools: true }
    }

    /// The hub as these settings and catalog make it, running none of the apps' tools: for made-up
    /// apps, in the panel's scenes and in tests.
    pub fn made_up(config: Config, catalog: Catalog) -> Hub {
        Hub { config, catalog, runs_tools: false }
    }

    fn resolve(&self, id: &str) -> Option<App> {
        if let Some(live) = id.strip_suffix(LIVE_SUFFIX).and_then(|base| self.resolve_live(base)) {
            return Some(live);
        }
        self.resolve_app(id)
    }

    /// An app's live server: there is one for every app whose tool can attach to its desktop app;
    /// it is configured once its ports have been given.
    fn resolve_live(&self, base: &str) -> Option<App> {
        self.live_of(self.resolve_app(base)?)
    }

    /// The live server of this app.
    fn live_of(&self, app: App) -> Option<App> {
        let base = app.id.as_str();
        let saved = self.config.apps.get(base);
        let ports = saved.and_then(|saved| saved.live);
        // A tool with the agent link drives the app's window, whatever its profile says. One that
        // can't be asked now (the app is uninstalled, its help can't be read) had the link if its
        // live server was set up and the profile has no other way: it is still there to be used or
        // taken out.
        let linked = app.agent_link() || (ports.is_some() && app.profile.live.is_none());
        let window = linked.then(|| agent_link::settings_dirs(&app.name, base));
        let attach = match app.profile.live.clone() {
            Some(attach) => attach,
            None if linked => LiveProfile::default(),
            None => return None,
        };
        let (port, control) = preferred_live_ports(app.port);
        let given = saved.and_then(|saved| saved.desktop.clone()).filter(|program| Path::new(program).is_file()).map(|program| vec![program]);
        let desktop = given.or_else(|| app.cli.as_deref().and_then(|cli| discover::find_desktop(self.listed(base), cli)));
        Some(App {
            id: live_id(base),
            name: format!("{} Live", app.name),
            tagline: format!("Drives the {} window open on your screen", app.name),
            port: ports.map_or(port.unwrap_or(0), |ports| ports.port),
            configured: ports.is_some(),
            live: Some(Live { base: base.to_string(), control: ports.map_or(control.unwrap_or(0), |ports| ports.control), desktop, attach, window }),
            ..app
        })
    }

    /// The app of the catalog that this id is here. A former id is one only for the app that was
    /// added under it: it is free otherwise, also for a build of the person's own.
    pub(crate) fn listed(&self, id: &str) -> Option<&CatalogApp> {
        let added_under_it = || self.config.apps.get(id).is_some_and(|saved| !saved.custom);
        self.catalog.get(id).filter(|app| app.id == id || added_under_it())
    }

    /// The ids the settings have this app of the catalog under: its own, or the one it had when it
    /// was added, if ArtCraft has renamed it since. That one stays its id here: the AI clients and
    /// the chats under way start it by it.
    fn saved_ids<'a>(&'a self, listed: &'a CatalogApp) -> impl Iterator<Item = &'a str> {
        let its_own = |id: &&str| self.config.apps.contains_key(*id) && self.listed(id).is_some_and(|app| app.id == listed.id);
        std::iter::once(&listed.id).chain(&listed.former_ids).map(String::as_str).filter(its_own)
    }

    /// The hub's own profile for this app, which it keeps when ArtCraft renames it: the profile may
    /// have any of the app's names.
    fn builtin(&self, id: &str) -> Option<&'static Profile> {
        let names = self.listed(id).into_iter().flat_map(|app| std::iter::once(&app.id).chain(&app.former_ids));
        std::iter::once(id).chain(names.map(String::as_str)).find_map(profiles::builtin)
    }

    /// The id this app has here, or would be added under: `id`, unless ArtCraft has given it that
    /// one since it was added.
    fn own_id<'a>(&'a self, id: &'a str) -> &'a str {
        self.listed(id).filter(|app| app.id == id).and_then(|app| self.saved_ids(app).next()).unwrap_or(id)
    }

    fn resolve_app(&self, id: &str) -> Option<App> {
        let id = self.own_id(id);
        let listed = self.listed(id);
        let saved = self.config.apps.get(id);
        if listed.is_none() && saved.is_none() {
            return None;
        }
        let builtin = self.builtin(id);
        let mut profile = builtin.cloned().unwrap_or_default();
        if let Some(saved) = saved {
            profile.settings = saved.settings.clone().unwrap_or(profile.settings);
            if started_as_saved(builtin, saved) {
                saved.start.clone().apply(&mut profile);
            }
        }
        let given = saved.map(|s| &s.cli).filter(|cli| !cli.is_empty());
        let cli = match given {
            // A catalog app's tool given by hand that has since moved: found again where it is now.
            Some(cli) if !cli_exists(cli) && !saved.is_some_and(|s| s.custom) => listed.and_then(|listed| discover::find_cli(listed, &self.config.app_folders)),
            Some(cli) => cli_exists(cli).then(|| cli.clone()),
            None => listed.and_then(|listed| discover::find_cli(listed, &self.config.app_folders)),
        };
        let custom = listed.is_none() || saved.is_some_and(|s| s.custom);
        let fetchable = cli.is_none() && given.is_none() && listed.is_some_and(discover::cli_fetchable);
        Some(App {
            id: id.to_string(),
            name: saved.and_then(|s| s.name.clone()).or_else(|| listed.map(|l| l.name.clone())).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string()),
            tagline: listed.map(|l| l.tagline.clone()).unwrap_or_default(),
            origin: match listed {
                _ if custom => Origin::Custom,
                Some(CatalogApp { kind, .. }) if kind == "community" => Origin::Community,
                _ => Origin::Official,
            },
            color: listed.and_then(|l| l.color).unwrap_or_else(|| color_for(id)),
            cli,
            fetchable,
            port: saved.map(|s| s.port).or(profile.port).unwrap_or(0),
            profile,
            agent_link: if self.runs_tools { OnceLock::new() } else { OnceLock::from(false) },
            configured: saved.is_some(),
            idle_stop: self.config.idle_stop(id),
            quiet_stop: self.config.quiet_stop(id),
            // `root` is how one folder was saved before an engine could have several.
            roots: saved.and_then(|s| s.roots.clone().or_else(|| s.root.clone().map(|root| vec![root]))),
            save_root: saved.and_then(|s| s.save_root.clone()),
            live: None,
        })
    }

    pub fn app(&self, id: &str) -> Option<App> {
        self.resolve(id)
    }

    /// Every app: the catalog's in its order, then the custom ones. An app's live server follows
    /// it once it has been set up.
    pub fn apps(&self) -> Vec<App> {
        let listed = self.catalog.apps.iter().flat_map(|app| {
            let saved: Vec<&str> = self.saved_ids(app).collect();
            if saved.is_empty() {
                vec![app.id.as_str()]
            } else {
                saved
            }
        });
        let custom = self.config.apps.keys().map(String::as_str).filter(|id| self.listed(id).is_none());
        listed
            .chain(custom)
            .filter_map(|id| self.resolve_app(id))
            .flat_map(|app| {
                let set_up = self.config.apps.get(&app.id).is_some_and(|saved| saved.live.is_some());
                let live = if set_up { self.live_of(app.clone()) } else { None };
                std::iter::once(app).chain(live)
            })
            .collect()
    }
}

/// Whether the app is started as its settings say, rather than by the hub's own profile. How to
/// start it was saved when it was worked out from its tool's help: once the hub has a verified
/// profile for the app, that one knows it better.
fn started_as_saved(builtin: Option<&Profile>, saved: &AppConfig) -> bool {
    saved.custom || builtin.is_none_or(|builtin| builtin.probe)
}

/// Asks these apps' tools for the agent link, side by side: the ones whose help hasn't been read
/// yet are run for it. Asking an app after this is free.
pub fn read_tools(apps: &[App]) {
    thread::scope(|scope| {
        for app in apps.iter().filter(|app| app.agent_link.get().is_none()) {
            scope.spawn(|| app.agent_link());
        }
    });
}

/// What each of these apps is doing (see [`state`]), in their order. They are asked side by side: a
/// program that isn't the hub's and has an app's port can take seconds not to answer.
pub fn states(apps: &[App], registered: &Snapshot) -> Vec<AppState> {
    thread::scope(|scope| {
        let asked: Vec<_> = apps.iter().map(|app| scope.spawn(|| state(app, registered))).collect();
        asked.into_iter().map(|state| state.join().expect("an app's state is asked without panicking")).collect()
    })
}

fn cli_exists(cli: &[String]) -> bool {
    cli.first().is_some_and(|program| Path::new(program).is_file() || paths::find_in_path(program).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn app_ids_are_plain() {
        assert!(valid_id("chromaforge"));
        assert!(valid_id("craft-anything"));
        assert!(!valid_id("Chroma Forge"));
        assert!(!valid_id("-x"));
        assert!(!valid_id(""));
    }

    /// An app uninstalled after it was added waits with the apps not installed; one some AI client
    /// still has says which, and how to take it out, as their chats can't start it.
    #[test]
    fn an_app_uninstalled_while_on_says_which_clients_still_have_it() {
        let mut app = app_with("wordcraft", None);
        app.cli = None;
        let ours = json!({ "command": paths::hub_exe().to_string_lossy(), "args": ["connect", "wordcraft"] });
        let with = |servers: Value| servers.as_object().cloned().unwrap();
        let (desktop, codex) = (clients::get("claude-desktop").unwrap(), clients::get("codex").unwrap());

        let nowhere = Snapshot::of_servers(vec![(desktop, with(json!({}))), (codex, with(json!({ "photocraft": ours.clone() })))]);
        let gone = state(&app, &nowhere);
        assert_eq!((gone.kind, gone.detail.as_str()), (StateKind::NotInstalled, "its command-line tool is gone"));
        assert!(gone.left_in.is_empty() && !gone.is_on());

        let left = Snapshot::of_servers(vec![(desktop, with(json!({ "wordcraft": ours.clone() }))), (codex, with(json!({ "photocraft": ours })))]);
        let left_in = state(&app, &left);
        assert_eq!(left_in.kind, StateKind::NotInstalled);
        assert_eq!(left_in.left_in, ["Claude Desktop"]);
        assert_eq!(left_in.detail, "its command-line tool is gone, but it is still in Claude Desktop: `crafthub off wordcraft` takes it out");

        // Never added: nothing to say, wherever its name is.
        app.configured = false;
        let never = state(&app, &left);
        assert!(never.detail.is_empty() && never.left_in.is_empty());
    }

    #[test]
    fn programs_that_never_answer_on_the_apps_ports_are_waited_for_together() {
        let silent: Vec<_> = (0..4).map(|_| std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap()).collect();
        let apps: Vec<App> = silent.iter().map(|port| App { port: port.local_addr().unwrap().port(), ..app_with("wordcraft", None) }).collect();
        let began = Instant::now();
        let on = json!({ "wordcraft": { "command": paths::hub_exe().to_string_lossy(), "args": ["connect", "wordcraft"] } });
        let states = states(&apps, &Snapshot::of_servers(vec![(clients::get("codex").unwrap(), on.as_object().cloned().unwrap())]));
        assert!(began.elapsed() < Duration::from_secs(9), "one after the other they take 12 s: {:?}", began.elapsed());
        assert!(states.len() == 4 && states.iter().all(|state| state.kind == StateKind::PortBusy), "each is said to be taken");
    }

    /// An app with its built-in profile, kept to these folders (`None`: none chosen).
    fn app_with(id: &str, roots: Option<Vec<String>>) -> App {
        App {
            id: id.into(),
            name: id.into(),
            tagline: String::new(),
            origin: Origin::Official,
            color: [0, 0, 0],
            cli: Some(vec![format!("{id}-cli")]),
            fetchable: false,
            profile: profiles::builtin(id).unwrap().clone(),
            agent_link: OnceLock::from(false),
            port: 7801,
            configured: true,
            idle_stop: None,
            quiet_stop: None,
            roots,
            save_root: None,
            live: None,
        }
    }

    fn two_folders() -> Option<Vec<String>> {
        Some(vec!["/photos".into(), "/more".into()])
    }

    /// Each folder after its flag.
    fn given(flag: &str, folders: &[String]) -> Vec<String> {
        folders.iter().flat_map(|folder| [flag.to_string(), folder.clone()]).collect()
    }

    #[test]
    fn engine_command_adds_profile_arguments_and_roots() {
        // An engine that takes several folders gets each of them, for reading and for writing.
        let mut vectorcraft = app_with("vectorcraft", two_folders());
        assert_eq!(
            vectorcraft.engine_command().unwrap(),
            [
                "vectorcraft-cli",
                "mcp",
                "--headless",
                "--automation-read-root",
                "/photos",
                "--automation-read-root",
                "/more",
                "--automation-write-root",
                "/photos",
                "--automation-write-root",
                "/more"
            ]
        );
        assert_eq!(vectorcraft.given_roots(), ["/photos", "/more"]);
        // Any file, chosen or not yet: no folder options, as when its tool runs on its own.
        for roots in [None, Some(Vec::new())] {
            vectorcraft.roots = roots;
            assert_eq!(vectorcraft.engine_command().unwrap(), ["vectorcraft-cli", "mcp", "--headless"]);
            assert!(vectorcraft.files().unwrap().any());
            assert_eq!(vectorcraft.files().unwrap().describe(), "any file you can open");
            assert!(vectorcraft.given_roots().is_empty());
        }
        // An engine that takes one folder gets the first.
        let mut wordcraft = app_with("wordcraft", two_folders());
        assert_eq!(wordcraft.engine_command().unwrap(), ["wordcraft-cli", "mcp", "--automation-read-root", "/photos", "--automation-write-root", "/photos"]);
        // A tool with the agent link is told to stay out of the app's window, once.
        (wordcraft.agent_link, vectorcraft.agent_link) = (OnceLock::from(true), OnceLock::from(true));
        assert_eq!(wordcraft.engine_command().unwrap()[..3], ["wordcraft-cli", "mcp", "--headless"]);
        assert_eq!(vectorcraft.engine_command().unwrap(), ["vectorcraft-cli", "mcp", "--headless"]);
        assert_eq!(wordcraft.files().unwrap().describe(), "only /photos");
        // An engine with no such option is left alone.
        let gridcraft = app_with("gridcraft", two_folders());
        assert_eq!(gridcraft.files(), None);
        assert_eq!(gridcraft.engine_command().unwrap(), ["gridcraft-cli", "mcp"]);
    }

    /// The panel draws an app it hasn't asked yet without running its tool.
    #[test]
    fn an_app_not_asked_yet_doesnt_say_whether_it_can_go_live() {
        let mut gridcraft = app_with("gridcraft", None);
        gridcraft.agent_link = OnceLock::new();
        assert_eq!(gridcraft.known_to_go_live(), None);
        gridcraft.agent_link = OnceLock::from(true);
        assert_eq!((gridcraft.known_to_go_live(), gridcraft.can_go_live()), (Some(true), true));
        // What the profile says needs no asking, nor does an app that isn't installed.
        let mut figcraft = app_with("figcraft", None);
        figcraft.agent_link = OnceLock::new();
        assert_eq!(figcraft.known_to_go_live(), Some(true));
        gridcraft.cli = None;
        assert_eq!(gridcraft.known_to_go_live(), Some(false));
    }

    #[test]
    fn an_engine_that_needs_folders_gets_every_drive_for_any_file() {
        let drives = paths::drives();
        let figcraft = app_with("figcraft", None);
        assert!(figcraft.files().unwrap().every_drive);
        assert_eq!(figcraft.files().unwrap().describe(), "any file on this computer's drives");
        assert_eq!(figcraft.engine_command().unwrap()[2..], [given("--automation-read-root", &drives), given("--automation-write-root", &drives)].concat());

        // PhotoCraft reads from every drive and saves into one folder: the home folder's drive,
        // until another one is chosen.
        let mut photocraft = app_with("photocraft", None);
        let home = paths::home_drive();
        assert_eq!(photocraft.files().unwrap().save, Some(home.clone()));
        assert_eq!(
            photocraft.engine_command().unwrap()[2..],
            [given("--automation-read-root", &drives), given("--automation-write-root", std::slice::from_ref(&home))].concat()
        );
        photocraft.save_root = Some("/saved".into());
        assert_eq!(photocraft.engine_command().unwrap().last().map(String::as_str), Some("/saved"));
        assert!(photocraft.files().unwrap().describe().ends_with("it saves only into /saved"));

        // WordCraft takes one folder only: the home folder's drive.
        let wordcraft = app_with("wordcraft", None);
        assert_eq!(wordcraft.files().unwrap().describe(), format!("any file on {home}"));
        assert_eq!(wordcraft.engine_command().unwrap()[2..], ["--automation-read-root", &home, "--automation-write-root", &home]);
        assert_eq!(wordcraft.given_roots(), [home]);
    }

    /// ArtCraft renames an app that was added under its old name: it keeps its port, its folders and
    /// its live server, and there is one of it, under the id the AI clients have.
    #[test]
    fn an_app_renamed_since_it_was_added_is_the_same_app() {
        let settings = "[apps.photocraft]\nport = 7123\nroots = [\"D:/Art\"]\n[apps.photocraft.live]\nport = 7223\ncontrol = 7023\n";
        let imagecraft = CatalogApp { id: "imagecraft".into(), name: "ImageCraft".into(), former_ids: vec!["photocraft".into()], ..Default::default() };
        let other = CatalogApp { id: "wordcraft".into(), name: "WordCraft".into(), former_ids: vec!["penncraft".into()], ..Default::default() };
        let catalog = || Catalog { apps: vec![imagecraft.clone(), other.clone()], source: String::new(), signed: false, skipped: Vec::new() };
        let hub = Hub::made_up(toml::from_str(settings).unwrap(), catalog());
        let ids: Vec<String> = hub.apps().into_iter().map(|app| app.id).collect();
        assert_eq!(ids, ["photocraft", "photocraft-live", "wordcraft"]);
        for id in ["photocraft", "imagecraft"] {
            let app = hub.app(id).unwrap();
            assert_eq!((app.id.as_str(), app.name.as_str(), app.port, app.configured), ("photocraft", "ImageCraft", 7123, true), "{id}");
            assert_eq!((app.origin, app.roots.as_deref()), (Origin::Official, Some(&["D:/Art".to_string()][..])));
            assert_eq!(&app.profile, profiles::builtin("photocraft").unwrap());
        }
        assert!(hub.app("penncraft").is_none(), "nothing was added under it");

        // A build of the person's own under a former id is an app beside the renamed one.
        let own = Hub::made_up(toml::from_str("[apps.photocraft]\nport = 7123\ncustom = true\ncli = [\"my-build\"]\n").unwrap(), catalog());
        let apps: Vec<(String, Origin, bool)> = own.apps().into_iter().map(|app| (app.id, app.origin, app.configured)).collect();
        let expected = [("imagecraft", Origin::Official, false), ("wordcraft", Origin::Official, false), ("photocraft", Origin::Custom, true)];
        assert_eq!(apps, expected.map(|(id, origin, added)| (id.to_string(), origin, added)));
        assert_eq!(own.app("imagecraft").unwrap().id, "imagecraft");

        // Added anew under the new name too, both are there to be used or taken out.
        let both = Hub::made_up(toml::from_str(&format!("{settings}[apps.imagecraft]\nport = 7124\n")).unwrap(), catalog());
        assert_eq!((both.app("photocraft").unwrap().port, both.app("imagecraft").unwrap().port), (7123, 7124));
        assert_eq!(both.apps().iter().filter(|app| app.name == "ImageCraft").count(), 2);
        // Never added: it is started as it was under its old name.
        let fresh = Hub::made_up(Config::default(), catalog());
        let app = fresh.app("imagecraft").unwrap();
        assert_eq!((app.id.as_str(), app.configured), ("imagecraft", false));
        assert_eq!(&app.profile, profiles::builtin("photocraft").unwrap());
        // So it is added as it is shown: on its usual port, by the hub's profile, not its help.
        let tool = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let given = AddOptions { cli: Some(tool), ..Default::default() };
        let Prepared { saved, usual_port } = prepare(&fresh, "imagecraft", &given).unwrap();
        assert_eq!((usual_port, saved.custom, saved.start), (Some(app.port), false, Start::default()));
        let refused = prepare(&fresh, "imagecraft", &AddOptions { like: Some("vectorcraft".into()), ..given.clone() }).err().unwrap();
        assert!(refused.contains("The hub knows how to start imagecraft"), "{refused}");
        // And another is started like it, by either name.
        for like in ["imagecraft", "photocraft"] {
            let Prepared { saved, .. } = prepare(&fresh, "my-imagecraft", &AddOptions { like: Some(like.into()), ..given.clone() }).unwrap();
            assert_eq!(saved.start, Start::of(&app.profile), "{like}");
        }
    }

    #[test]
    fn a_verified_profile_wins_over_what_was_worked_out_from_the_help() {
        // TextureCraft was added before its profile was verified: how to start it came from its help.
        let config = toml::from_str(
            "[apps.texturecraft]
port = 7817
args = [\"mcp\", \"--old\"]
root_flags = []
root_required = false
             attach = { args = [\"mcp\", \"--old\", \"{port}\"] }
",
        )
        .unwrap();
        let empty = || Catalog { apps: Vec::new(), source: String::new(), signed: false, skipped: Vec::new() };
        let hub = Hub::made_up(config, empty());
        let texturecraft = hub.resolve_app("texturecraft").unwrap();
        assert_eq!(&texturecraft.profile, profiles::builtin("texturecraft").unwrap());
        // A custom app keeps what was saved.
        let mut config: Config = toml::from_str(
            "[apps.texturecraft]
port = 7817
args = [\"mcp\", \"--old\"]
custom = true
",
        )
        .unwrap();
        config.apps.get_mut("texturecraft").unwrap().cli = vec!["texturecraft-cli".into()];
        let hub = Hub::made_up(config, empty());
        assert_eq!(hub.resolve_app("texturecraft").unwrap().profile.args, ["mcp", "--old"]);
    }

    #[test]
    fn an_engine_that_saves_into_one_folder_reads_from_all_of_them() {
        let mut photocraft = app_with("photocraft", two_folders());
        // Not one of the folders: the first one.
        photocraft.save_root = Some("/saved".into());
        assert_eq!(photocraft.files().unwrap().save.as_deref(), Some("/photos"));
        assert_eq!(
            photocraft.engine_command().unwrap()[2..],
            ["--automation-read-root", "/photos", "--automation-read-root", "/more", "--automation-write-root", "/photos"]
        );
        photocraft.save_root = Some("/more".into());
        assert_eq!(photocraft.engine_command().unwrap()[6..], ["--automation-write-root", "/more"]);
        assert_eq!(photocraft.files().unwrap().describe(), "only /photos, /more; it saves only into /more");
        // With one folder, saving there goes without saying.
        photocraft.roots = Some(vec!["/photos".into()]);
        assert_eq!(photocraft.files().unwrap().describe(), "only /photos");
    }

    #[test]
    fn an_engine_with_one_folder_flag_gets_it_once_per_folder() {
        let mut solidcraft = app_with("solidcraft", Some(vec!["/designs".into(), "/parts".into()]));
        assert_eq!(solidcraft.engine_command().unwrap(), ["solidcraft-cli", "mcp", "--headless", "--allow-path", "/designs", "--allow-path", "/parts"]);
        // Any file: it is told to leave the folders it keeps to without any.
        solidcraft.roots = None;
        assert_eq!(solidcraft.engine_command().unwrap(), ["solidcraft-cli", "mcp", "--headless", "--allow-any-path"]);
        assert!(solidcraft.given_roots().is_empty());
    }

    /// FigCraft's live server, as the hub resolves it, with its desktop app at `/apps/figcraft`.
    fn figcraft_live(roots: Option<Vec<String>>) -> App {
        let base = app_with("figcraft", roots);
        App {
            id: "figcraft-live".into(),
            name: "FigCraft Live".into(),
            port: 7905,
            live: Some(Live {
                base: "figcraft".into(),
                control: 7705,
                desktop: Some(vec!["/apps/figcraft".into()]),
                attach: base.profile.live.clone().unwrap(),
                window: None,
            }),
            ..base
        }
    }

    #[test]
    fn a_live_server_with_the_agent_link_works_in_the_window() {
        let mut live = figcraft_live(Some(vec!["/design".into()]));
        live.live.as_mut().unwrap().window = Some(vec!["/settings/FigCraft".into()]);
        // The tool finds the window itself, and neither opens the app nor works without it. FigCraft
        // wants the folders, and checks the window's agent folders against them.
        assert_eq!(
            live.engine_command().unwrap(),
            ["figcraft-cli", "mcp", "--when-closed", "error", "--automation-read-root", "/design", "--automation-write-root", "/design"]
        );
        // A window started with a control port never accepts agents: the app is opened plainly.
        assert_eq!(live.desktop_command().unwrap(), ["/apps/figcraft"]);
        assert!(live.confinable());

        // Nor the control token, which the window keeps for itself.
        let mut photocraft = live.clone();
        photocraft.profile = profiles::builtin("photocraft").unwrap().clone();
        photocraft.live.as_mut().unwrap().attach = photocraft.profile.live.clone().unwrap();
        assert_eq!(photocraft.desktop_command().unwrap(), ["/apps/figcraft"]);
        assert!(photocraft.control_env().is_empty());
        assert!(!photocraft.engine_command().unwrap().iter().any(|arg| arg.contains("token")));

        // A tool whose folders mean working without a window isn't given any, nor `--headless`.
        let mut vectorcraft = live.clone();
        vectorcraft.profile = profiles::builtin("vectorcraft").unwrap().clone();
        assert_eq!(vectorcraft.engine_command().unwrap(), ["figcraft-cli", "mcp", "--when-closed", "error"]);
        assert!(!vectorcraft.confinable());
    }

    #[test]
    fn a_live_server_attaches_to_the_app_it_opens_with_the_folders() {
        let live = figcraft_live(Some(vec!["/design".into()]));
        assert_eq!(live.base_id(), "figcraft");
        assert!(!live.can_go_live());
        // The tool attaches on the control port, and is not given the folders: it would refuse them.
        assert_eq!(live.engine_command().unwrap(), ["figcraft-cli", "mcp", "--attach", "7705"]);
        // The desktop app is, as it enforces them in this mode.
        assert_eq!(
            live.desktop_command().unwrap(),
            ["/apps/figcraft", "--control", "7705", "--automation-read-root", "/design", "--automation-write-root", "/design"]
        );
        // Any file: FigCraft takes no file at all without folders, so it is opened with every drive.
        let drives = paths::drives();
        assert_eq!(
            figcraft_live(Some(Vec::new())).desktop_command().unwrap()[3..],
            [given("--automation-read-root", &drives), given("--automation-write-root", &drives)].concat()
        );

        // A desktop app with no folder option can't be confined: the files column says so.
        let mut wordcraft = figcraft_live(Some(vec!["/docs".into()]));
        wordcraft.profile = profiles::builtin("wordcraft").unwrap().clone();
        wordcraft.live.as_mut().unwrap().attach = wordcraft.profile.live.clone().unwrap();
        assert!(!wordcraft.confinable());
        assert_eq!(wordcraft.files(), None);
        assert_eq!(wordcraft.desktop_command().unwrap(), ["/apps/figcraft", "--control", "7705"]);

        // No desktop app found: the server can't open it, but attaches to one opened by hand.
        let mut missing = figcraft_live(None);
        missing.live.as_mut().unwrap().desktop = None;
        assert_eq!(missing.desktop_command(), None);
        assert!(missing.engine_command().is_some());
    }

    #[test]
    fn a_live_server_shares_the_control_token_with_its_app() {
        let mut photocraft = figcraft_live(Some(vec!["/photos".into()]));
        photocraft.profile = profiles::builtin("photocraft").unwrap().clone();
        let live = photocraft.live.as_mut().unwrap();
        live.base = "photocraft".into();
        live.attach = photocraft.profile.live.clone().unwrap();
        let token = live_token_file("photocraft").to_string_lossy().into_owned();
        let engine = photocraft.engine_command().unwrap();
        assert_eq!(engine[1..], ["mcp", "--bridge", "127.0.0.1:7705", "--control-token-file", token.as_str()]);
        let desktop = photocraft.desktop_command().unwrap();
        assert!(desktop.ends_with(&["--control-token-file".to_string(), token.clone()]), "{desktop:?}");
    }

    #[test]
    fn live_ports_are_given_out_once() {
        let config: Config =
            toml::from_str("[apps.figcraft]\nport = 7805\n\n[apps.figcraft.live]\nport = 7905\ncontrol = 7705\n\n[apps.wordcraft]\nport = 7806\n").unwrap();
        assert_eq!(preferred_live_ports(7806), (Some(7906), Some(7706)));
        assert_eq!(preferred_live_ports(1100), (Some(1200), None));
        assert!(port_taken(&config, "wordcraft-live", 7905).is_some_and(|why| why.contains("figcraft-live")));
        let why = port_taken(&config, "wordcraft-live control", 7705).unwrap();
        assert!(why.contains("desktop app of figcraft-live"), "{why}");
        // Its own ports are its own.
        assert_eq!(port_taken(&config, "figcraft-live", 7905), None);
        assert_eq!(port_taken(&config, "figcraft-live control", 7705), None);
        assert_eq!(port_taken(&config, "wordcraft-live", 7906), None);
        // A new app doesn't get them either.
        assert_eq!(free_port(&config, Some(7905)), free_port(&config, None));
        // Nor one another program listens on.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = listener.local_addr().unwrap().port();
        assert_ne!(free_port(&config, Some(busy)), busy);
    }

    #[test]
    fn an_idle_engine_is_ready_for_the_next_session() {
        let app = App {
            name: "GridCraft".into(),
            port: 7803,
            idle_stop: Some(Duration::from_secs(600)),
            quiet_stop: Some(Duration::from_secs(1800)),
            ..app_with("gridcraft", None)
        };
        let engine = control::EngineStatus {
            state: "idle".into(),
            command: proc::display_command(&app.engine_command().unwrap()),
            idle_stop: 600,
            quiet_stop: 1800,
            ..Default::default()
        };
        let status = Status { app: app.id.clone(), version: VERSION.into(), engine, ..Default::default() };

        let state = running_state(&app, Probe::Up(Box::new(status.clone())));
        assert_eq!(state.kind, StateKind::Ready);
        assert_eq!(state.label, "Ready");
        assert_eq!(state.detail, "idle: starts on the next request");
        assert!(state.tip.contains("10 minutes"), "{}", state.tip);
        assert!(!state.stale);
        assert!(state.is_on());

        // A server started before the setting changed is told to restart, like for other settings.
        let changed = App { idle_stop: Some(Duration::from_secs(1800)), ..app.clone() };
        assert!(stale(&changed, &status));
        let never = App { idle_stop: None, ..app };
        assert!(stale(&never, &status));
    }

    #[test]
    fn the_drives_given_for_any_file_dont_count_as_a_change() {
        let before = r#""C:\Program Files\FigCraft\figcraft-cli.exe" mcp --allow C:\ --allow F:\"#;
        let with_usb = r#""C:\Program Files\FigCraft\figcraft-cli.exe" mcp --allow C:\ --allow E:\ --allow F:\"#;
        assert_eq!(without_drives(before, "--allow"), without_drives(with_usb, "--allow"));
        // A folder isn't a drive, and another flag isn't the one for reading.
        let folder = r#""C:\Program Files\FigCraft\figcraft-cli.exe" mcp --allow C:\Work"#;
        assert_ne!(without_drives(before, "--allow"), without_drives(folder, "--allow"));
        assert_eq!(without_drives("x --save F:\\", "--allow"), "x --save F:\\");
    }

    #[test]
    fn an_app_whose_sessions_work_on_private_engines_says_so() {
        let app = App {
            name: "VectorCraft".into(),
            port: 7802,
            idle_stop: Some(Duration::from_secs(600)),
            quiet_stop: Some(Duration::from_secs(1800)),
            ..app_with("vectorcraft", None)
        };
        let command = proc::display_command(&app.engine_command().unwrap());
        let private = |name: &str, pid: u32| control::WorkspaceStatus { name: name.into(), state: "ready".into(), pid, sessions: 1, ..Default::default() };
        let status = |state: &str, sessions: usize, workspaces: Vec<control::WorkspaceStatus>| Status {
            app: app.id.clone(),
            version: VERSION.into(),
            engine: control::EngineStatus { state: state.into(), command: command.clone(), idle_stop: 600, quiet_stop: 1800, ..Default::default() },
            sessions,
            workspaces,
            ..Default::default()
        };

        let ready = running_state(&app, Probe::Up(Box::new(status("ready", 3, vec![private("w1", 4120)]))));
        assert_eq!((ready.kind, ready.detail.as_str()), (StateKind::On, "3 sessions · 1 private engine"));
        assert!(ready.tip.ends_with(" · private engines: w1 (pid 4120)"), "{}", ready.tip);

        // The shared engine stopped for being idle: the app is still on, for the private ones.
        let idle = running_state(&app, Probe::Up(Box::new(status("idle", 2, vec![private("w1", 4120), private("w2", 4388)]))));
        assert_eq!((idle.kind, idle.detail.as_str()), (StateKind::On, "2 sessions · 2 private engines"));
        assert_eq!(idle.tip, "The shared engine is stopped while idle; the private engines run: w1 (pid 4120), w2 (pid 4388).");

        let alone = running_state(&app, Probe::Up(Box::new(status("ready", 1, Vec::new()))));
        assert_eq!(alone.detail, "1 session");
    }
}
