//! The apps as the hub sees them, and what can be done with them: add, turn on and off, move to
//! another port, check.

use crate::catalog::{self, Catalog, CatalogApp};
use crate::clients::{self, Snapshot};
use crate::config::{AppConfig, Config, CustomClient, LiveConfig, LIVE_SUFFIX};
use crate::control::{self, CheckOk, Probe, Status};
use crate::profiles::{self, LiveProfile, Profile};
use crate::{discover, fetch, paths, proc, timefmt, VERSION};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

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
    /// The port of the app's server: the configured one, else the default it would get.
    pub port: u16,
    /// Whether the app has been added to the hub.
    pub configured: bool,
    /// How long its engine may sit with no session before the server stops it; `None` never.
    pub idle_stop: Option<Duration>,
    /// The folders chosen for the engine; `None` when none were chosen, an empty list for "anywhere".
    roots: Option<Vec<String>>,
    /// For an app's live server (`<app>-live`): the desktop app it drives.
    pub live: Option<Live>,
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
}

/// The server name of an app's live server: `figcraft-live`.
pub fn live_id(base: &str) -> String {
    format!("{base}{LIVE_SUFFIX}")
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
    /// desktop app, when the hub opens it.
    pub fn confinable(&self) -> bool {
        !self.profile.root_flags.is_empty() && self.live.as_ref().is_none_or(|live| live.attach.roots)
    }

    /// The app whose settings this server uses: the app itself, or the one this is the live server of.
    pub fn base_id(&self) -> &str {
        self.live.as_ref().map_or(&self.id, |live| &live.base)
    }

    /// Whether the app's tool can also drive its desktop app, through a live server.
    pub fn can_go_live(&self) -> bool {
        self.live.is_none() && self.profile.live.is_some()
    }

    /// The folders the engine may read and write: `None` for an engine that can't be confined,
    /// an empty list for one that could be but was left free to use any file.
    ///
    /// Until folders are chosen it is the home folder: an AI client gets the person's own files,
    /// not the whole computer.
    pub fn roots(&self) -> Option<Vec<String>> {
        if !self.confinable() {
            return None;
        }
        let home = || vec![paths::home_dir().to_string_lossy().into_owned()];
        let mut roots = self.roots.clone().unwrap_or_else(home);
        if roots.is_empty() && self.profile.root_required {
            roots = home();
        }
        if !self.profile.multi_root {
            roots.truncate(1);
        }
        Some(roots)
    }

    /// The full command line of the app's windowless MCP engine; for a live server, the tool
    /// attached to the desktop app.
    pub fn engine_command(&self) -> Option<Vec<String>> {
        let mut command = self.cli.clone()?;
        if let Some(live) = &self.live {
            command.extend(live.attach.args_for(live.control));
            command.extend(self.token_args());
            return Some(command);
        }
        command.extend(self.profile.args.iter().cloned());
        // Always both directions: an engine given one kind of root has no access of the other kind.
        for flag in &self.profile.root_flags {
            for root in self.roots().unwrap_or_default() {
                command.push(flag.clone());
                command.push(root);
            }
        }
        Some(command)
    }

    /// For a live server: how the hub opens the desktop app, with its control server on the
    /// control port and, when it takes them, the app's folders. `None` when it wasn't found.
    pub fn desktop_command(&self) -> Option<Vec<String>> {
        let live = self.live.as_ref()?;
        let mut command = live.desktop.clone()?;
        command.extend(["--control".to_string(), live.control.to_string()]);
        if live.attach.roots {
            for flag in &self.profile.root_flags {
                for root in self.roots().unwrap_or_default() {
                    command.push(flag.clone());
                    command.push(root);
                }
            }
        }
        command.extend(self.token_args());
        Some(command)
    }

    /// The control token's file, given to both the desktop app and the tool, for apps whose
    /// control server wants one.
    fn token_args(&self) -> Vec<String> {
        match self.live.as_ref().and_then(|live| live.attach.token_file.as_ref()) {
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

/// Where a live server keeps the control token of its desktop app (the app makes it when missing).
pub fn live_token_file(base: &str) -> PathBuf {
    paths::live_dir().join(format!("{base}.token"))
}

/// Where a live server keeps what its engine answered last time, to list the tools while the
/// desktop app is closed.
pub fn live_cache_file(base: &str) -> PathBuf {
    paths::live_dir().join(format!("{base}.json"))
}

/// The ports an app's live server would prefer: its own, and its desktop app's control port.
fn preferred_live_ports(base_port: u16) -> (Option<u16>, Option<u16>) {
    let usable = |port: u16| (port >= 1024).then_some(port);
    (base_port.checked_add(100).and_then(usable), base_port.checked_sub(100).and_then(usable))
}

/// A stable colour for an app the catalog gives none.
fn color_for(id: &str) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 6] = [[195, 139, 255], [91, 209, 230], [245, 185, 53], [61, 214, 140], [255, 107, 74], [140, 155, 255]];
    PALETTE[id.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b as usize)) % PALETTE.len()]
}

pub struct Hub {
    pub config: Config,
    pub catalog: Catalog,
}

impl Hub {
    pub fn load() -> Hub {
        Hub { config: Config::load(), catalog: catalog::load() }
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
        let app = self.resolve_app(base)?;
        let attach = app.profile.live.clone()?;
        let saved = self.config.apps.get(base);
        let ports = saved.and_then(|saved| saved.live);
        let (port, control) = preferred_live_ports(app.port);
        let given = saved.and_then(|saved| saved.desktop.clone()).filter(|program| Path::new(program).is_file()).map(|program| vec![program]);
        let desktop = given.or_else(|| app.cli.as_deref().and_then(|cli| discover::find_desktop(self.catalog.get(base), cli)));
        Some(App {
            id: live_id(base),
            name: format!("{} Live", app.name),
            tagline: format!("Drives the {} window open on your screen", app.name),
            port: ports.map_or(port.unwrap_or(0), |ports| ports.port),
            configured: ports.is_some(),
            live: Some(Live { base: base.to_string(), control: ports.map_or(control.unwrap_or(0), |ports| ports.control), desktop, attach }),
            ..app
        })
    }

    fn resolve_app(&self, id: &str) -> Option<App> {
        let listed = self.catalog.get(id);
        let saved = self.config.apps.get(id);
        if listed.is_none() && saved.is_none() {
            return None;
        }
        let mut profile = profiles::builtin(id).cloned().unwrap_or_default();
        if let Some(saved) = saved {
            if let Some(args) = &saved.args {
                profile.args = args.clone();
                profile.probe = false;
            }
            profile.library = saved.library.unwrap_or(profile.library);
            profile.settings = saved.settings.clone().unwrap_or(profile.settings);
            profile.root_flags = saved.root_flags.clone().unwrap_or(profile.root_flags);
            profile.multi_root = saved.multi_root.unwrap_or(profile.multi_root);
            profile.root_required = saved.root_required.unwrap_or(profile.root_required);
            profile.live = saved.attach.clone().or(profile.live);
        }
        let given = saved.map(|s| &s.cli).filter(|cli| !cli.is_empty());
        let cli = match given {
            Some(cli) => cli_exists(cli).then(|| cli.clone()),
            None => listed.and_then(discover::find_cli),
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
            configured: saved.is_some(),
            idle_stop: self.config.idle_stop(id),
            // `root` is how one folder was saved before an engine could have several.
            roots: saved.and_then(|s| s.roots.clone().or_else(|| s.root.clone().map(|root| vec![root]))),
            live: None,
        })
    }

    pub fn app(&self, id: &str) -> Option<App> {
        self.resolve(id)
    }

    /// Every app: the catalog's in its order, then the custom ones. An app's live server follows
    /// it once it has been set up.
    pub fn apps(&self) -> Vec<App> {
        let listed = self.catalog.apps.iter().map(|a| a.id.as_str());
        let custom = self.config.apps.keys().map(String::as_str).filter(|id| self.catalog.get(id).is_none());
        listed
            .chain(custom)
            .filter_map(|id| self.resolve_app(id))
            .flat_map(|app| {
                let set_up = self.config.apps.get(&app.id).is_some_and(|saved| saved.live.is_some());
                let live = if set_up { self.resolve_live(&app.id) } else { None };
                std::iter::once(app).chain(live)
            })
            .collect()
    }
}

fn cli_exists(cli: &[String]) -> bool {
    cli.first().is_some_and(|program| Path::new(program).is_file() || paths::find_in_path(program).is_some())
}

// ---------------------------------------------------------------- state

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    NotInstalled,
    /// Installed, not added to the hub yet.
    New,
    Off,
    /// Registered in the client by something other than this hub.
    Other,
    /// Registered; the server starts with the next client session.
    Ready,
    Starting,
    On,
    Error,
    PortBusy,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub kind: StateKind,
    pub label: String,
    pub detail: String,
    /// The long explanation, for a tooltip or the diagnosis.
    pub tip: String,
    pub library: Option<String>,
    pub status: Option<Status>,
    /// The running server was started with other settings or by another version.
    pub stale: bool,
    /// The app is on, but some enabled client doesn't have it: says which.
    pub partial: Option<String>,
    /// The names of those clients.
    pub missing_from: Vec<&'static str>,
}

impl AppState {
    fn new(kind: StateKind, label: &str, detail: impl Into<String>, tip: impl Into<String>) -> AppState {
        AppState {
            kind,
            label: label.to_string(),
            detail: detail.into(),
            tip: tip.into(),
            library: None,
            status: None,
            stale: false,
            partial: None,
            missing_from: Vec::new(),
        }
    }

    /// Whether the app is registered with a client by this hub.
    pub fn is_on(&self) -> bool {
        matches!(self.kind, StateKind::Ready | StateKind::Starting | StateKind::On | StateKind::Error | StateKind::PortBusy)
    }
}

pub fn short_error(error: &str) -> &'static str {
    if error.contains("already open") {
        "library open elsewhere"
    } else if error.contains("Could not start the engine") {
        "program not found"
    } else {
        "see Diagnose"
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    match n {
        0 => format!("no {many}"),
        1 => format!("1 {one}"),
        _ => format!("{n} {many}"),
    }
}

/// What an app is doing: its registration in the enabled clients plus what really answers on its port.
pub fn state(app: &App, registered: &Snapshot) -> AppState {
    if !app.installed() && app.fetchable {
        return AppState::new(
            StateKind::New,
            "New",
            "its command-line tool is fetched when it's turned on",
            "The ArtCraft launcher installs only the desktop app on macOS. Turning it on downloads the matching command-line tool \
             from the app's release, checked against the release's checksums and the app's signature.",
        );
    }
    if !app.installed() {
        let detail = if app.configured { "its command-line tool is gone" } else { "" };
        return AppState::new(StateKind::NotInstalled, "Not installed", detail, "");
    }
    let summary = registered.of(&app.id);
    let probe = if app.port == 0 { Probe::Down } else { control::status(app.port) };
    if summary.ours.is_empty() {
        return match summary.other.first() {
            Some((client, what)) => AppState::new(
                StateKind::Other,
                "Other setup",
                format!("registered by {what}"),
                format!(
                    "{} has this name registered by something other than this hub. Turning it on here replaces that (a copy is kept in the hub's backup folder).",
                    client.name
                ),
            ),
            None if !app.configured => AppState::new(StateKind::New, "New", "installed, not added yet", "Add it to give it a port and turn it on."),
            None => {
                let running = matches!(&probe, Probe::Up(s) if s.app == app.id);
                AppState::new(StateKind::Off, "Off", if running { "server still running" } else { "" }, "")
            }
        };
    }
    let absent: Vec<&str> = summary.missing.iter().map(|client| client.name).chain(summary.other.iter().map(|(client, _)| client.name)).collect();
    let mut state = running_state(app, probe);
    if !absent.is_empty() {
        state.partial = Some(format!("not in {}", absent.join(", ")));
        state.missing_from = absent;
    }
    state
}

/// The state of an app that is registered: what its server is doing.
fn running_state(app: &App, probe: Probe) -> AppState {
    match probe {
        Probe::Down => AppState::new(StateKind::Ready, "Ready", "starts with the next session", "No server is running: the next client session starts it."),
        Probe::Foreign(who) => {
            let tip = format!("Port {} is used by {who}. Choose another port.", app.port);
            AppState::new(StateKind::PortBusy, "Port in use", who, tip)
        }
        Probe::Up(status) if status.app != app.id => {
            let tip = format!("Port {} is used by the hub server of {}. Choose another port.", app.port, status.app);
            AppState::new(StateKind::PortBusy, "Port in use", format!("by {}", status.app), tip)
        }
        Probe::Up(status) => {
            let stale = stale(app, &status);
            let open = status.live.as_ref().is_some_and(|live| live.app_open);
            let mut state = match status.engine.state.as_str() {
                "ready" if app.live.is_some() && !open => AppState::new(
                    StateKind::On,
                    "On",
                    format!("{} · app closed: it opens on the next command", plural(status.sessions, "session", "sessions")),
                    "The app was closed. The next command that needs it opens it again.",
                ),
                "ready" if app.live.is_some() => {
                    let tip = format!("Server pid {} · attached to the app on port {}", status.pid, app.live.as_ref().map_or(0, |live| live.control));
                    AppState::new(StateKind::On, "On", format!("{} · app open", plural(status.sessions, "session", "sessions")), tip)
                }
                "idle" if app.live.is_some() => {
                    let (detail, tip) = if open {
                        ("app open: attaches on the next request", "The app is open; the server attaches to it on the next request.")
                    } else {
                        (
                            "opens the app when needed",
                            "The app is not open: the first command that needs it opens it. Until then, sessions list its tools from the last time.",
                        )
                    };
                    AppState::new(StateKind::Ready, "Ready", detail, tip)
                }
                "ready" => {
                    let tip = format!("Server pid {} · engine {} (pid {})", status.pid, status.engine.server, status.engine.pid);
                    AppState::new(StateKind::On, "On", plural(status.sessions, "session", "sessions"), tip)
                }
                // Waiting for a session, like a server that isn't running: the server is, with its
                // engine stopped to free its memory.
                "idle" => AppState::new(StateKind::Ready, "Ready", "idle: starts on the next request", idle_tip(&status)),
                "failed" => AppState::new(StateKind::Error, "Error", short_error(&status.last_error), status.last_error.clone()),
                _ => AppState::new(StateKind::Starting, "Starting", "the engine is getting ready", ""),
            };
            if stale {
                state.tip = format!("{} Restart it to apply the current settings.", state.tip).trim().to_string();
            }
            state.stale = stale;
            state.library = status.library.clone();
            state.status = Some(*status);
            state
        }
    }
}

/// Whether the app's running server was started with other settings or by another version.
pub fn stale(app: &App, status: &Status) -> bool {
    let expected = proc::display_command(&app.engine_command().unwrap_or_default());
    let idle_stop = app.idle_stop.map_or(0, |limit| limit.as_secs());
    // A live server also opens the desktop app the way it was told when it started.
    let opens = app.live.is_some().then(|| proc::display_command(&app.desktop_command().unwrap_or_default()));
    let opened = status.live.as_ref().map(|live| live.open.clone());
    status.version != VERSION || status.engine.command != expected || status.engine.idle_stop != idle_stop || opens != opened
}

/// What an idle engine is, in a sentence.
pub fn idle_tip(status: &Status) -> String {
    let after = timefmt::span(Duration::from_secs(status.engine.idle_stop));
    format!("The server is running; its engine was stopped after {after} with no session, to free its memory. The next request starts it again.")
}

// ---------------------------------------------------------------- actions

fn unknown(id: &str) -> String {
    format!("`{id}` is not an app the hub knows. `crafthub list` shows them; a custom build is added with `crafthub add {id} --cli <path>`.")
}

/// What each port the hub has given out is for: an app's server, a live server, or a desktop
/// app's control server (`figcraft-live control`).
fn port_owners(config: &Config) -> Vec<(String, u16)> {
    let mut owners = Vec::new();
    for (id, app) in &config.apps {
        owners.push((id.clone(), app.port));
        if let Some(live) = app.live {
            owners.push((live_id(id), live.port));
            owners.push((format!("{} control", live_id(id)), live.control));
        }
    }
    owners
}

/// Why this port can't be given to `owner` (a server, or a live server's `<id> control`), from the
/// ports the hub has already given out; `None` when it can.
fn port_taken(config: &Config, owner: &str, port: u16) -> Option<String> {
    if port < 1024 {
        return Some(format!("Port {port} is reserved by the system: use 1024 or higher."));
    }
    let (other, _) = port_owners(config).into_iter().find(|(other, given)| other != owner && *given == port)?;
    let what = match other.strip_suffix(" control") {
        Some(live) => format!("the desktop app of {live} (its control port)"),
        None => other,
    };
    Some(format!("Port {port} is already given to {what}."))
}

/// Why this app can't use the port, or `None` when it can.
pub fn port_conflict(config: &Config, id: &str, port: u16) -> Option<String> {
    if let Some(taken) = port_taken(config, id, port) {
        return Some(taken);
    }
    match control::status(port) {
        Probe::Down => None,
        Probe::Up(status) if status.app == id => None,
        Probe::Up(status) => Some(format!("Port {port} is already used by the hub server of {}.", status.app)),
        Probe::Foreign(who) => Some(format!("Port {port} is already used by {who}.")),
    }
}

/// A port for an app: the one it would prefer if no other app has it, else the first one from
/// 7830 that no app has, no known app uses by default and nothing is listening on.
pub fn free_port(config: &Config, preferred: Option<u16>) -> u16 {
    let given = config.ports();
    let taken = |port: u16| given.contains(&port);
    if let Some(port) = preferred.filter(|p| !taken(*p)) {
        return port;
    }
    let reserved = profiles::reserved_ports();
    (profiles::FIRST_FREE_PORT..u16::MAX).find(|p| !taken(*p) && !reserved.contains(p) && !control::port_in_use(*p)).unwrap_or(profiles::FIRST_FREE_PORT)
}

#[derive(Debug, Default, Clone)]
pub struct AddOptions {
    /// The command-line tool of a custom app (or of a catalog app installed somewhere unusual).
    pub cli: Option<String>,
    /// The desktop app, for one that isn't next to its command-line tool.
    pub desktop: Option<String>,
    pub name: Option<String>,
    /// Start it like this known app instead of working it out from its help.
    pub like: Option<String>,
    pub port: Option<u16>,
    /// The app's settings folders, where its recent libraries are listed.
    pub settings: Vec<String>,
}

/// Whether `id` can be an app's id: lowercase letters, digits and dashes, not starting with a dash.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !id.starts_with('-')
}

/// Adds an app to the hub: gives it a port and works out how to start it. It is not turned on.
pub fn add(id: &str, options: AddOptions) -> Result<App, String> {
    if !valid_id(id) {
        return Err(format!("`{id}` can't be an app id: use lowercase letters, digits and dashes."));
    }
    if id.ends_with(LIVE_SUFFIX) {
        return Err(format!("`{id}` can't be an app id: names ending in {LIVE_SUFFIX} are for the apps' live servers (`crafthub on <app>{LIVE_SUFFIX}`)."));
    }
    let mut hub = Hub::load();
    let listed = hub.catalog.get(id).cloned();
    let mut saved = hub.config.apps.get(id).cloned().unwrap_or_default();
    let mut profile = profiles::builtin(id).cloned().unwrap_or_default();

    let cli = match &options.cli {
        Some(path) => {
            if !Path::new(path).is_file() {
                return Err(format!("There is no file at {path}."));
            }
            saved.cli = vec![path.clone()];
            // A catalog app installed somewhere unusual keeps its own profile.
            saved.custom = listed.is_none();
            saved.cli.clone()
        }
        None if !saved.cli.is_empty() => saved.cli.clone(),
        None => match &listed {
            Some(listed) => ensure_cli(listed)?,
            None => return Err(unknown(id)),
        },
    };
    if let Some(name) = options.name {
        saved.name = Some(name);
    }
    if let Some(desktop) = options.desktop {
        if !Path::new(&desktop).is_file() {
            return Err(format!("There is no file at {desktop}."));
        }
        saved.desktop = Some(desktop);
    }

    // A custom app, or one whose profile isn't verified, is started the way a known app is
    // (--like) or the way its own help suggests.
    if let Some(like) = &options.like {
        let model = profiles::builtin(like).filter(|p| !p.probe).ok_or_else(|| format!("`{like}` has no verified profile to copy."))?;
        profile = model.clone();
        profile.settings.clear();
    } else if saved.custom || profile.probe {
        let default_port = profile.port;
        profile = profiles::probe(&cli);
        profile.port = default_port;
    }
    if saved.custom || options.like.is_some() || profiles::builtin(id).is_none_or(|p| p.probe) {
        saved.args = Some(profile.args.clone());
        saved.library = Some(profile.library);
        saved.root_flags = Some(profile.root_flags.clone());
        saved.multi_root = Some(profile.multi_root);
        saved.root_required = Some(profile.root_required);
        saved.attach = profile.live.clone();
        if profile.library {
            let name = saved.name.clone().or_else(|| listed.as_ref().map(|l| l.name.clone())).unwrap_or_else(|| id.to_string());
            let folders = if options.settings.is_empty() { saved.settings.clone().unwrap_or_else(|| vec![name]) } else { options.settings.clone() };
            saved.settings = Some(folders);
        }
    }

    let wanted = options.port.or((saved.port != 0).then_some(saved.port));
    saved.port = match wanted {
        Some(port) => {
            if let Some(conflict) = port_conflict(&hub.config, id, port) {
                return Err(conflict);
            }
            port
        }
        None => free_port(&hub.config, if saved.custom { None } else { profile.port }),
    };
    hub.config.apps.insert(id.to_string(), saved);
    hub.config.save()?;
    Hub::load().app(id).ok_or_else(|| unknown(id))
}

/// The app's command-line tool: the one installed, else (macOS) the one the hub fetches for it.
fn ensure_cli(listed: &CatalogApp) -> Result<Vec<String>, String> {
    if let Some(cli) = discover::find_cli(listed) {
        return Ok(cli);
    }
    if discover::cli_fetchable(listed) {
        return fetch::fetch_cli(listed).map(|program| vec![program.to_string_lossy().into_owned()]);
    }
    Err(format!("{} is not installed (its command-line tool was not found). If it is somewhere unusual, pass --cli <path>.", listed.name))
}

/// Fetches the tool again when the launcher has updated the desktop app since it was fetched, and
/// stops the server running the old one. A failure keeps the tool there is.
fn refresh_fetched(app: &App) {
    let hub = Hub::load();
    let Some(listed) = hub.catalog.get(&app.id) else { return };
    if fetch::outdated(listed) && fetch::fetch_cli(listed).is_ok() && app.port != 0 {
        if let Probe::Up(running) = control::status(app.port) {
            if running.app == app.id {
                control::shutdown(app.port, &app.id);
            }
        }
    }
}

/// An app's name and what happened when its tool was fetched.
pub type Fetched = (String, Result<String, String>);

/// Fetches the command-line tool of every app whose desktop app is installed without one, and
/// updates the ones fetched for an older version. Returns each app's outcome.
pub fn fetch_tools(only: Option<&str>) -> Result<Vec<Fetched>, String> {
    let hub = Hub::load();
    let apps: Vec<&CatalogApp> = match only {
        Some(id) => vec![hub.catalog.get(id).ok_or_else(|| unknown(id))?],
        None => hub.catalog.apps.iter().filter(|a| discover::mac_bundle(a).is_some()).collect(),
    };
    Ok(apps
        .into_iter()
        .filter_map(|listed| {
            let found = discover::find_cli(listed);
            let fetched_here = found.as_ref().and_then(|cli| cli.first()).is_some_and(|p| Path::new(p).starts_with(paths::tools_dir()));
            let outcome = if found.is_some() && !(fetched_here && fetch::outdated(listed)) {
                only?;
                Ok(format!("already installed ({})", found.unwrap_or_default().join(" ")))
            } else {
                fetch::fetch_cli(listed).map(|program| format!("fetched {} ({})", fetch::fetched_version(listed).unwrap_or_default(), program.display()))
            };
            Some((listed.name.clone(), outcome))
        })
        .collect())
}

/// Brings the command-line tool the hub fetched for the app up to the desktop app's version, or
/// fetches it when it has gone missing. `Ok(true)` when a new tool was put in place, `Ok(false)` when
/// there was nothing to do (including an app whose tool the hub didn't fetch).
pub fn update_tool(id: &str) -> Result<bool, String> {
    let hub = Hub::load();
    let Some(listed) = hub.catalog.get(id) else { return Ok(false) };
    // A tool the user chose by path is theirs to update.
    if hub.config.apps.get(id).is_some_and(|saved| !saved.cli.is_empty()) {
        return Ok(false);
    }
    let found = discover::find_cli(listed);
    let fetched_here = found.as_ref().and_then(|cli| cli.first()).is_some_and(|p| Path::new(p).starts_with(paths::tools_dir()));
    let needed = match &found {
        None => discover::cli_fetchable(listed),
        Some(_) => fetched_here && fetch::outdated(listed),
    };
    if !needed {
        return Ok(false);
    }
    fetch::fetch_cli(listed).map(|_| true)
}

/// Starts the app's server (restarting one that runs with other settings) and waits for its engine.
pub fn start_server(app: &App) -> Result<(), String> {
    if app.engine_command().is_none() {
        return Err(format!("{} is not installed.", app.name));
    }
    if let Probe::Up(running) = control::status(app.port) {
        if running.app == app.id && stale(app, &running) {
            control::shutdown(app.port, &app.id);
        }
    }
    let mut status = control::ensure_server(&app.id, app.port, Duration::from_secs(25))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while status.engine.state == "starting" && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(250));
        match control::status(app.port) {
            Probe::Up(now) => status = *now,
            _ => break,
        }
    }
    if status.engine.state == "failed" {
        return Err(format!("The server is up, but the {} engine does not start: {}", app.name, status.last_error));
    }
    Ok(())
}

/// Turns an app on: adds it if needed, registers it with the client, starts its server. For an
/// app's live server the app is added too (not turned on), and the live server given its ports.
pub fn turn_on(id: &str) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    let app = match &app.live {
        Some(live) => {
            let base = live.base.clone();
            set_up(&base)?;
            set_up_live(&base, None, None)?
        }
        None => set_up(id)?,
    };
    let config = Config::load();
    if let Some(conflict) = port_conflict(&config, id, app.port) {
        return Err(conflict);
    }
    let enabled = clients::enabled(&config);
    if enabled.is_empty() {
        return Err(no_client_hint());
    }
    let failures: Vec<String> = enabled.iter().filter_map(|client| client.register(id).err().map(|why| format!("{}: {why}", client.name))).collect();
    if failures.len() == enabled.len() {
        return Err(failures.join("\n"));
    }
    start_server(&app)?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("{} is on, but could not be registered everywhere.\n{}", app.name, failures.join("\n")))
    }
}

/// Makes sure an app can be started: its tool is there (fetched first, where the hub fetches it)
/// and it has been added. Returns it.
fn set_up(id: &str) -> Result<App, String> {
    let mut app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if !app.installed() && app.fetchable {
        let hub = Hub::load();
        ensure_cli(hub.catalog.get(id).ok_or_else(|| unknown(id))?)?;
        app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    } else if app.installed() {
        refresh_fetched(&app);
    }
    if !app.installed() {
        return Err(format!("{} is not installed.", app.name));
    }
    if !app.configured {
        app = add(id, AddOptions::default())?;
    }
    Ok(app)
}

/// Gives an app's live server its ports, keeping the ones it has unless others are asked for. The
/// app must have been added. Returns the live server.
fn set_up_live(base: &str, port: Option<u16>, control: Option<u16>) -> Result<App, String> {
    let hub = Hub::load();
    let app = hub.app(base).ok_or_else(|| unknown(base))?;
    if app.profile.live.is_none() {
        return Err(cannot_go_live(&app));
    }
    let id = live_id(base);
    let mut config = hub.config;
    let saved = config.apps.get(base).ok_or_else(|| format!("{base} has not been added yet: `crafthub add {base}`."))?;
    let had = saved.live;
    let (preferred_port, preferred_control) = preferred_live_ports(saved.port);
    let port = match port.or(had.map(|live| live.port)) {
        Some(port) => port,
        None => free_port(&config, preferred_port.filter(|port| !control::port_in_use(*port))),
    };
    if let Some(conflict) = port_taken(&config, &id, port) {
        return Err(conflict);
    }
    // Given out before the control port is chosen, so that the two can't be the same.
    let keep = |config: &mut Config, live: LiveConfig| {
        if let Some(saved) = config.apps.get_mut(base) {
            saved.live = Some(live);
        }
    };
    keep(&mut config, LiveConfig { port, control: had.map_or(0, |live| live.control) });
    let control = match control.or(had.map(|live| live.control)) {
        Some(control) => control,
        // The desktop app may already be open on that port: being in use doesn't rule it out.
        None => free_port(&config, preferred_control),
    };
    if let Some(conflict) = port_taken(&config, &format!("{id} control"), control) {
        return Err(conflict);
    }
    let live = LiveConfig { port, control };
    keep(&mut config, live);
    if had != Some(live) {
        config.save()?;
    }
    Hub::load().app(&id).ok_or_else(|| unknown(&id))
}

/// Why an app has no live server.
fn cannot_go_live(app: &App) -> String {
    format!(
        "{}'s command-line tool can't drive the open app: its `mcp` command has no option to attach to it. Its windowless engine (`{}`) is all there is.",
        app.name, app.id
    )
}

/// What to tell someone who turns an app on while no AI client is enabled.
pub fn no_client_hint() -> String {
    let found: Vec<&str> = clients::all().iter().filter(|client| client.detected()).map(|client| client.id).collect();
    let found = if found.is_empty() {
        "none of the clients the hub knows was found on this computer".to_string()
    } else {
        format!("found on this computer: {}", found.join(", "))
    };
    format!("No AI client is enabled, so there is nowhere to register the app. Enable one with `crafthub clients on <client>` ({found}).")
}

/// Turns an app off: removes it from every client and stops its server.
pub fn turn_off(id: &str) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    // Every client the hub knows, not only the enabled ones: nothing of ours is left behind.
    let failures: Vec<String> = clients::all().iter().filter_map(|client| client.unregister(id).err().map(|why| format!("{}: {why}", client.name))).collect();
    if app.port != 0 {
        control::shutdown(app.port, id);
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// Starts registering apps with a client, beginning with the ones that are on. Returns their ids.
pub fn enable_client(id: &str) -> Result<Vec<String>, String> {
    let client = clients::get(id).ok_or_else(|| unknown_client(id))?;
    let hub = Hub::load();
    let on: Vec<String> = hub.apps().into_iter().filter(|app| clients::registered_anywhere(&app.id)).map(|app| app.id).collect();
    let mut config = hub.config;
    let mut ids: Vec<String> = clients::enabled(&config).iter().map(|c| c.id.to_string()).collect();
    if !ids.iter().any(|enabled| enabled == id) {
        ids.push(id.to_string());
    }
    config.clients = Some(ids);
    config.save()?;
    let failures: Vec<String> = on.iter().filter_map(|app| client.register(app).err().map(|why| format!("{app}: {why}"))).collect();
    if failures.is_empty() {
        Ok(on)
    } else {
        Err(failures.join("\n"))
    }
}

/// Stops registering apps with a client and takes ours out of it. Servers of apps that are then
/// registered nowhere are stopped.
pub fn disable_client(id: &str) -> Result<(), String> {
    let client = clients::get(id).ok_or_else(|| unknown_client(id))?;
    let hub = Hub::load();
    let apps = hub.apps();
    let failures: Vec<String> = apps.iter().filter_map(|app| client.unregister(&app.id).err().map(|why| format!("{}: {why}", app.id))).collect();
    let mut config = hub.config;
    config.clients = Some(clients::enabled(&config).iter().map(|c| c.id.to_string()).filter(|enabled| enabled != id).collect());
    config.save()?;
    for app in apps.iter().filter(|app| app.port != 0 && !clients::registered_anywhere(&app.id)) {
        control::shutdown(app.port, &app.id);
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// How an AI client the hub doesn't know keeps its MCP servers.
#[derive(Debug, Default, Clone)]
pub struct ClientOptions {
    pub name: Option<String>,
    /// The client's settings file, as a full path (`~/` is the home folder).
    pub file: String,
    /// `json` (the default) or `toml`.
    pub format: Option<String>,
    /// The object or table holding the servers.
    pub key: Option<String>,
    pub typed: bool,
    pub restart: bool,
}

/// Describes an AI client to the hub, so it can register apps with it like the built-in ones.
/// The client is not enabled yet.
pub fn add_client(id: &str, options: ClientOptions) -> Result<(), String> {
    if !valid_id(id) {
        return Err(format!("`{id}` can't be a client id: use lowercase letters, digits and dashes."));
    }
    if clients::is_built_in(id) {
        return Err(format!("The hub already knows `{id}`: enable it with `crafthub clients on {id}`."));
    }
    let format = options.format.unwrap_or_else(|| "json".to_string()).to_lowercase();
    if !matches!(format.as_str(), "json" | "toml") {
        return Err(format!("`{format}` is not a format the hub can edit: use json or toml, or add the servers by hand from `crafthub snippet`."));
    }
    let file = match options.file.strip_prefix("~/").or_else(|| options.file.strip_prefix("~\\")) {
        Some(rest) => paths::home_dir().join(rest),
        None => PathBuf::from(&options.file),
    };
    if !file.is_absolute() {
        return Err(format!("Give the settings file as a full path, not `{}`.", options.file));
    }
    if !file.parent().is_some_and(Path::is_dir) {
        return Err(format!("The folder of {} does not exist. Check where the client really keeps its MCP settings.", file.display()));
    }
    let described = CustomClient {
        name: options.name.unwrap_or_default(),
        file: file.to_string_lossy().into_owned(),
        format: format.clone(),
        key: options.key.unwrap_or_default(),
        typed: options.typed,
        restart: options.restart,
    };
    let mut config = Config::load();
    config.custom_clients.insert(id.to_string(), described);
    // It must be a file the hub can read, or registering the first app would fail later.
    let readable = clients::all_in(&config).into_iter().find(|client| client.id == id).is_some_and(|client| client.registered().is_some());
    if !readable {
        return Err(format!(
            "{} could not be read as {format}, so the hub can't edit it. Add the servers by hand instead: `crafthub snippet` prints them.",
            file.display()
        ));
    }
    config.save()
}

/// Forgets a client that was described to the hub, taking the hub's servers out of it first.
pub fn remove_client(id: &str) -> Result<(), String> {
    if clients::is_built_in(id) {
        return Err(format!("`{id}` is built in and can't be removed: `crafthub clients off {id}` disables it."));
    }
    if !Config::load().custom_clients.contains_key(id) {
        return Err(unknown_client(id));
    }
    disable_client(id)?;
    let mut config = Config::load();
    config.custom_clients.remove(id);
    config.save()
}

fn unknown_client(id: &str) -> String {
    let known: Vec<&str> = clients::all().iter().map(|client| client.id).collect();
    format!(
        "`{id}` is not an AI client the hub knows. It knows: {}. Another one is described with `crafthub clients add` (see `crafthub guide`).",
        known.join(", ")
    )
}

/// Restarts the app's server, which also closes any library it has open.
pub fn restart(id: &str) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    control::shutdown(app.port, id);
    start_server(&app)
}

fn was_running(app: &App) -> bool {
    matches!(control::status(app.port), Probe::Up(status) if status.app == app.id)
}

fn edit(id: &str, change: impl FnOnce(&mut AppConfig)) -> Result<(), String> {
    let mut config = Config::load();
    let saved = config.apps.get_mut(id).ok_or_else(|| format!("{id} has not been added yet: `crafthub add {id}`."))?;
    change(saved);
    config.save()
}

/// Moves an app's server to another port. Client sessions follow: they look the port up each time.
pub fn set_port(id: &str, port: u16) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if app.port == port && app.configured {
        return Ok(());
    }
    if let Some(conflict) = port_conflict(&Config::load(), id, port) {
        return Err(conflict);
    }
    let running = was_running(&app);
    if let Some(live) = &app.live {
        if running {
            control::shutdown(app.port, id);
        }
        set_up(&live.base)?;
        let moved = set_up_live(&live.base, Some(port), None)?;
        return if running { start_server(&moved) } else { Ok(()) };
    }
    if !app.configured {
        add(id, AddOptions { port: Some(port), ..Default::default() })?;
    } else {
        if running {
            control::shutdown(app.port, id);
        }
        edit(id, |saved| saved.port = port)?;
    }
    match Hub::load().app(id) {
        Some(moved) if running => start_server(&moved),
        _ => Ok(()),
    }
}

/// Sets the folders an app's engine may read and write. An empty list lifts the restriction, for
/// an engine that works without one.
pub fn set_roots(id: &str, dirs: &[String]) -> Result<(), String> {
    // A live server opens the desktop app with its app's folders.
    if let Some(base) = live_base(id) {
        return set_roots(&base, dirs);
    }
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if !app.confinable() {
        return Err(format!("The {} engine can't be restricted to a folder: its command-line tool has no option for it.", app.name));
    }
    if dirs.is_empty() && app.profile.root_required {
        return Err(format!("The {} engine has no file access at all without a folder: give it one.", app.name));
    }
    if dirs.len() > 1 && !app.profile.multi_root {
        return Err(format!("The {} engine takes one folder only. Give it a folder that holds everything it should reach.", app.name));
    }
    if let Some(missing) = dirs.iter().find(|dir| !Path::new(dir).is_dir()) {
        return Err(format!("There is no folder at {missing}."));
    }
    if !app.configured {
        add(id, AddOptions::default())?;
    }
    edit(id, |saved| {
        saved.roots = Some(dirs.to_vec());
        saved.root = None;
    })?;
    let hub = Hub::load();
    // The live server opens the desktop app with the new folders from now on. An app that is
    // already open keeps the ones it was opened with.
    if let Some(live) = hub.app(&live_id(id)).filter(|live| live.configured && was_running(live)) {
        start_server(&live)?;
    }
    match hub.app(id) {
        Some(changed) if was_running(&changed) => start_server(&changed),
        _ => Ok(()),
    }
}

/// What sessions of an app's windowless server are told about its live server, once it is set up.
pub fn live_note(id: &str, name: &str) -> Option<String> {
    Config::load().apps.get(id)?.live?;
    Some(format!(
        "The user can also have this work in {name} open on their screen, to watch it and correct it by hand: \
         save it to a file, then open that file with the tools of the `{live}` server, which drives the app.",
        live = live_id(id)
    ))
}

/// The app a live server belongs to, for the name of one (`figcraft-live`: `figcraft`).
pub fn live_base(id: &str) -> Option<String> {
    Hub::load().app(id)?.live.map(|live| live.base)
}

/// Sets the port of the desktop app's control server, which the live server opens it with and
/// attaches to. `id` is the app or its live server. The live server is set up if it wasn't, but
/// not turned on.
pub fn set_control(id: &str, port: u16) -> Result<(), String> {
    let base = live_base(id).unwrap_or_else(|| id.to_string());
    let app = Hub::load().app(&base).ok_or_else(|| unknown(&base))?;
    if app.profile.live.is_none() {
        return Err(cannot_go_live(&app));
    }
    set_up(&base)?;
    let changed = set_up_live(&base, None, Some(port))?;
    if was_running(&changed) {
        start_server(&changed)?;
    }
    Ok(())
}

/// Forgets an app: turns it and its live server off and drops its settings. For a live server,
/// only the live server is turned off and forgotten.
pub fn remove(id: &str) -> Result<(), String> {
    if let Some(base) = live_base(id) {
        turn_off(id)?;
        return edit(&base, |saved| saved.live = None);
    }
    if Hub::load().app(&live_id(id)).is_some_and(|live| live.configured) {
        turn_off(&live_id(id))?;
    }
    turn_off(id)?;
    let mut config = Config::load();
    config.apps.remove(id);
    config.save()
}

/// A full MCP round trip through the app's server. A registered app whose server is waiting for
/// a session is started first, so the check says whether it really comes up.
pub fn check(id: &str) -> Result<CheckOk, String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if matches!(control::status(app.port), Probe::Down) && app.installed() && app.configured {
        start_server(&app)?;
    }
    control::check(app.port)
}

pub fn close_library(id: &str) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    control::close_library(app.port)
}

/// Adds and turns on every installed app that isn't in the hub yet.
pub fn setup() -> Vec<(App, Result<(), String>)> {
    let new: Vec<App> = Hub::load().apps().into_iter().filter(|app| app.available() && !app.configured).collect();
    new.into_iter()
        .map(|app| {
            let outcome = turn_on(&app.id);
            (app, outcome)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_ids_are_plain() {
        assert!(valid_id("chromaforge"));
        assert!(valid_id("craft-anything"));
        assert!(!valid_id("Chroma Forge"));
        assert!(!valid_id("-x"));
        assert!(!valid_id(""));
    }

    #[test]
    fn engine_command_adds_profile_arguments_and_roots() {
        let app = App {
            id: "photocraft".into(),
            name: "PhotoCraft".into(),
            tagline: String::new(),
            origin: Origin::Official,
            color: [0, 0, 0],
            cli: Some(vec!["photocraft-cli".into()]),
            fetchable: false,
            profile: profiles::builtin("photocraft").unwrap().clone(),
            port: 7801,
            configured: true,
            idle_stop: None,
            roots: Some(vec!["/photos".into(), "/more".into()]),
            live: None,
        };
        // PhotoCraft takes one folder: only the first is passed.
        assert_eq!(app.engine_command().unwrap(), ["photocraft-cli", "mcp", "--automation-read-root", "/photos", "--automation-write-root", "/photos"]);

        // An engine that takes several gets each of them, for reading and for writing.
        let mut figcraft =
            App { id: "figcraft".into(), cli: Some(vec!["figcraft-cli".into()]), profile: profiles::builtin("figcraft").unwrap().clone(), ..app.clone() };
        assert_eq!(
            figcraft.engine_command().unwrap(),
            [
                "figcraft-cli",
                "mcp",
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
        // Left free on purpose: no restriction is passed.
        figcraft.roots = Some(Vec::new());
        assert_eq!(figcraft.engine_command().unwrap(), ["figcraft-cli", "mcp"]);
        // Nothing chosen yet: the home folder, not the whole computer.
        figcraft.roots = None;
        assert_eq!(figcraft.roots().unwrap(), [paths::home_dir().to_string_lossy()]);
        // PhotoCraft has no file access without a folder, so "anywhere" falls back to the home folder.
        let photocraft = App { roots: Some(Vec::new()), ..app.clone() };
        assert_eq!(photocraft.roots().unwrap().len(), 1);
        // An engine with no such option is left alone.
        let gridcraft = App { profile: profiles::builtin("gridcraft").unwrap().clone(), ..app };
        assert_eq!(gridcraft.roots(), None);
    }

    /// FigCraft's live server, as the hub resolves it, with its desktop app at `/apps/figcraft`.
    fn figcraft_live(roots: Option<Vec<String>>) -> App {
        let profile = profiles::builtin("figcraft").unwrap().clone();
        App {
            id: "figcraft-live".into(),
            name: "FigCraft Live".into(),
            tagline: String::new(),
            origin: Origin::Official,
            color: [0, 0, 0],
            cli: Some(vec!["figcraft-cli".into()]),
            fetchable: false,
            port: 7905,
            configured: true,
            idle_stop: None,
            roots,
            live: Some(Live { base: "figcraft".into(), control: 7705, desktop: Some(vec!["/apps/figcraft".into()]), attach: profile.live.clone().unwrap() }),
            profile,
        }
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
        // Left free on purpose: opened without any.
        assert_eq!(figcraft_live(Some(Vec::new())).desktop_command().unwrap(), ["/apps/figcraft", "--control", "7705"]);

        // A desktop app with no folder option can't be confined: the files column says so.
        let mut wordcraft = figcraft_live(Some(vec!["/docs".into()]));
        wordcraft.profile = profiles::builtin("wordcraft").unwrap().clone();
        wordcraft.live.as_mut().unwrap().attach = wordcraft.profile.live.clone().unwrap();
        assert!(!wordcraft.confinable());
        assert_eq!(wordcraft.roots(), None);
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
    }

    #[test]
    fn an_idle_engine_is_ready_for_the_next_session() {
        let app = App {
            id: "gridcraft".into(),
            name: "GridCraft".into(),
            tagline: String::new(),
            origin: Origin::Official,
            color: [0, 0, 0],
            cli: Some(vec!["gridcraft-cli".into()]),
            fetchable: false,
            profile: profiles::builtin("gridcraft").unwrap().clone(),
            port: 7803,
            configured: true,
            idle_stop: Some(Duration::from_secs(600)),
            roots: None,
            live: None,
        };
        let engine = control::EngineStatus {
            state: "idle".into(),
            command: proc::display_command(&app.engine_command().unwrap()),
            idle_stop: 600,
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
}
