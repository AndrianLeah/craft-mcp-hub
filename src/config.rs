//! The hub's settings: which apps are set up, on which port, and how custom apps are started.

use crate::profiles::Start;
use crate::{files, paths};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How many minutes an engine may sit with no session before its server stops it, unless the
/// settings say otherwise. Also how long a server with nothing connected waits before it exits.
pub const IDLE_STOP_MINUTES: f64 = 10.0;

/// How many minutes an engine may go without a request while sessions stay connected before its
/// server stops it, unless the settings say otherwise.
pub const QUIET_STOP_MINUTES: f64 = 30.0;

/// What an app's live server is called, after the app's id: `figcraft-live`.
pub const LIVE_SUFFIX: &str = "-live";

/// Whose server it is, by the name it is registered under in the AI clients: an app's own
/// (`figcraft`), or its live server (`figcraft-live`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerId {
    pub app: String,
    pub live: bool,
}

impl ServerId {
    pub fn parse(name: &str) -> ServerId {
        match name.strip_suffix(LIVE_SUFFIX) {
            Some(app) => ServerId { app: app.to_string(), live: true },
            None => ServerId { app: name.to_string(), live: false },
        }
    }
}

impl fmt::Display for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{}", self.app, if self.live { LIVE_SUFFIX } else { "" })
    }
}

/// What the hub gives a port to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortOwner {
    Server(ServerId),
    /// The desktop app that this app's live server opens: its control server.
    Desktop(String),
}

impl fmt::Display for PortOwner {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            PortOwner::Server(server) => server.fmt(f),
            PortOwner::Desktop(app) => write!(f, "the desktop app of {app}{LIVE_SUFFIX} (its control port)"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Why the settings file couldn't be read, when it is there but isn't valid: the settings are
    /// then empty, and nothing is saved over the file (see [`update`]).
    #[serde(skip)]
    pub unreadable: Option<String>,
    /// The AI clients apps are registered with, by id. Not set: Claude Code, as before clients
    /// could be chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clients: Option<Vec<String>>,
    /// Minutes an engine may sit with no session before its server stops it to free its memory (it
    /// starts again on the next request), for every app that doesn't say otherwise; a fraction
    /// (`0.5`) is fine. Not set: [`IDLE_STOP_MINUTES`]. 0: engines keep running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_stop_minutes: Option<f64>,
    /// Minutes an engine may go without a request while sessions stay connected (an AI client
    /// keeps them open for as long as it runs) before its server stops it; the sessions' next tool
    /// call says so. Not set: [`QUIET_STOP_MINUTES`]. 0: engines with sessions keep running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_stop_minutes: Option<f64>,
    /// AI clients the hub doesn't know by itself, as the user (or their AI) described them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_clients: BTreeMap<String, CustomClient>,
    #[serde(default)]
    pub apps: BTreeMap<String, AppConfig>,
    /// Folders the hub also looks in for the apps' command-line tools, before the places apps are
    /// installed in: portable apps, or apps installed somewhere unusual. The folders inside each
    /// are looked through too, a few levels down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app_folders: Vec<String>,
    /// The control panel's language, by its code (`it`). Not set: the system's, if the panel has
    /// it, else English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The control panel's theme: `light` or `dark`. Not set: the system's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
}

/// Where an AI client keeps its MCP servers, for a client the hub has no built-in knowledge of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomClient {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The settings file.
    pub file: String,
    /// `json` (the default) or `toml`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub format: String,
    /// The object (JSON) or table (TOML) holding the servers. Default: `mcpServers`, `mcp_servers`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// JSON only: whether each server entry carries `"type": "stdio"`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub typed: bool,
    /// Whether the client reads its servers only when it starts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
}

/// One app that has been set up. Everything but the port is optional: an app from the catalog is
/// found on disk and started the way its built-in profile says.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub port: u16,
    /// Display name, for an app the catalog doesn't know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How to run the app's command-line tool, for a custom app (or to override the one found).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cli: Vec<String>,
    /// The app's settings folders, where its recent libraries are listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Vec<String>>,
    /// The folders the engine may read and write. Not set or empty: any file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roots: Option<Vec<String>>,
    /// One folder, as it was saved before an engine could have several. Read, never written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// For an engine that saves into one folder only: that folder. Not set: the first of the
    /// folders, or with any file, the drive of the home folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_root: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom: bool,
    /// Minutes this app's engine may sit with no session before it is stopped, instead of the
    /// hub-wide setting. 0: it keeps running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_stop_minutes: Option<f64>,
    /// Minutes this app's engine may go without a request while sessions stay connected, instead
    /// of the hub-wide setting. 0: it keeps running while they are connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_stop_minutes: Option<f64>,
    /// The desktop app's program, for an app whose desktop app isn't next to its command-line tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<String>,
    /// How to start the tool, worked out from its help or copied from a known app (`--like`), for
    /// an app the hub has no verified profile for.
    #[serde(flatten)]
    pub start: Start,
    /// The app's live server (`<app>-live`), once it has been set up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveConfig>,
}

/// The ports of an app's live server, which drives the desktop app open on the person's screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveConfig {
    /// The port of the hub's `<app>-live` server.
    pub port: u16,
    /// The port of the desktop app's control server: the hub opens the app with `--control` and
    /// this port, and someone who opens it by hand gives it the same.
    pub control: u16,
}

impl Config {
    /// The saved settings; empty when there are none yet, and also when the file can't be read,
    /// which `unreadable` then says.
    pub fn load() -> Config {
        Config::load_from(&paths::config_file())
    }

    fn load_from(file: &Path) -> Config {
        match fs::read_to_string(file) {
            Ok(text) => {
                Config::parse(&text).unwrap_or_else(|why| Config { unreadable: Some(format!("{} can't be read: {why}", file.display())), ..Config::default() })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => Config { unreadable: Some(format!("{} can't be read: {e}", file.display())), ..Config::default() },
        }
    }

    fn parse(text: &str) -> Result<Config, String> {
        toml::from_str(files::without_bom(text)).map_err(|e| e.to_string().lines().next().unwrap_or("").to_string())
    }

    /// The server registered under this name. (An app may have been added under a name like a live
    /// server's, by hand or before there were any: it is that app's.)
    pub fn server(&self, name: &str) -> ServerId {
        if self.apps.contains_key(name) {
            ServerId { app: name.to_string(), live: false }
        } else {
            ServerId::parse(name)
        }
    }

    /// The port of a server, by the name it is registered under: an app's, or its live server's.
    pub fn port_of(&self, name: &str) -> Option<u16> {
        let server = self.server(name);
        let saved = self.apps.get(&server.app)?;
        if server.live {
            Some(saved.live?.port)
        } else {
            Some(saved.port)
        }
    }

    /// Every port the hub has given out, and what to: the apps' servers, their live servers and
    /// the control servers of their desktop apps.
    pub fn port_owners(&self) -> Vec<(PortOwner, u16)> {
        let mut owners = Vec::new();
        for (id, app) in &self.apps {
            let server = |live: bool| PortOwner::Server(ServerId { app: id.clone(), live });
            owners.push((server(false), app.port));
            if let Some(live) = app.live {
                owners.push((server(true), live.port));
                owners.push((PortOwner::Desktop(id.clone()), live.control));
            }
        }
        owners
    }

    /// Whether these settings may be written back: not when the file was there but couldn't be
    /// read, as writing these (empty) settings over it would lose every app, port, folder and
    /// client it holds.
    fn writable(&self) -> Result<(), String> {
        match &self.unreadable {
            Some(why) => Err(format!("{why}. Fix it, or move it away to start afresh: nothing was saved, so what it holds isn't lost.")),
            None => Ok(()),
        }
    }

    fn save_to(&self, file: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        files::write_atomic(file, text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", file.display()))
    }

    /// How long the app's engine may sit with no session before its server stops it: the app's own
    /// setting, else the hub-wide one, else [`IDLE_STOP_MINUTES`]. `None` when it keeps running.
    pub fn idle_stop(&self, app: &str) -> Option<Duration> {
        let own = self.apps.get(app).and_then(|saved| saved.idle_stop_minutes);
        minutes(own.or(self.idle_stop_minutes).unwrap_or(IDLE_STOP_MINUTES))
    }

    /// How long the app's engine may go without a request while sessions stay connected: the app's
    /// own setting, else the hub-wide one, else [`QUIET_STOP_MINUTES`]. `None` when it keeps
    /// running.
    pub fn quiet_stop(&self, app: &str) -> Option<Duration> {
        let own = self.apps.get(app).and_then(|saved| saved.quiet_stop_minutes);
        minutes(own.or(self.quiet_stop_minutes).unwrap_or(QUIET_STOP_MINUTES))
    }
}

/// Changes the settings: the only way to. `change` gets them as they are now, and what it leaves is
/// written; when it fails, or changes nothing, nothing is. The lock is held all along, so that the
/// panel and a command changing them at the same moment don't undo each other's change: what takes
/// long (a download, a tool's help) is done before, and `change` doesn't call this again.
pub fn update<T>(change: impl FnOnce(&mut Config) -> Result<T, String>) -> Result<T, String> {
    update_in(&paths::config_file(), &paths::config_lock(), change)
}

fn update_in<T>(file: &Path, lock: &Path, change: impl FnOnce(&mut Config) -> Result<T, String>) -> Result<T, String> {
    let _lock = lock_file(lock)?;
    let mut config = Config::load_from(file);
    config.writable()?;
    let before = config.clone();
    let changed = change(&mut config)?;
    if config != before {
        config.save_to(file)?;
    }
    Ok(changed)
}

/// Whether [`update`] would be refused because the settings can't be read. What changes something
/// else too (a client's file, a running server) asks before it does.
pub fn ensure_writable() -> Result<(), String> {
    Config::load().writable()
}

/// Held while the settings are read, changed and written back.
struct Lock(PathBuf);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Takes the settings' lock, waiting up to 10 seconds for whoever holds it. A lock older than 30
/// seconds was left by a program that ended without letting it go, and is taken over.
fn lock_file(file: &Path) -> Result<Lock, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match fs::OpenOptions::new().write(true).create_new(true).open(file) {
            Ok(_) => return Ok(Lock(file.to_path_buf())),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let age = fs::metadata(file).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
                if age.is_some_and(|age| age > Duration::from_secs(30)) {
                    let _ = fs::remove_file(file);
                    continue;
                }
                if std::time::Instant::now() >= deadline {
                    return Err(format!("the hub's settings are being changed by another program (lock {}): try again", file.display()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let dir = file.parent().ok_or_else(|| format!("no folder for {}", file.display()))?;
                fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
            }
            // Windows answers so for an instant while another program is deleting the lock.
            Err(e) if cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied && std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("cannot take the settings' lock {}: {e}", file.display())),
        }
    }
}

/// A wait in minutes, as a duration. 0 (or anything that isn't a positive number) is never, and so
/// is a wait too long to count.
fn minutes(minutes: f64) -> Option<Duration> {
    if minutes.is_nan() || minutes <= 0.0 {
        return None;
    }
    Duration::try_from_secs_f64(minutes * 60.0).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_stop_is_the_apps_own_then_the_hubs_then_ten_minutes() {
        let mut config: Config = toml::from_str("[apps.photocraft]\nport = 7801\n").unwrap();
        assert_eq!(config.idle_stop("photocraft"), Some(Duration::from_secs(10 * 60)));
        assert_eq!(config.idle_stop("unknown"), Some(Duration::from_secs(10 * 60)));

        config = toml::from_str("idle_stop_minutes = 30\n[apps.photocraft]\nport = 7801\n[apps.figcraft]\nport = 7802\nidle_stop_minutes = 2\n").unwrap();
        assert_eq!(config.idle_stop("photocraft"), Some(Duration::from_secs(30 * 60)));
        assert_eq!(config.idle_stop("figcraft"), Some(Duration::from_secs(2 * 60)));

        // 0 keeps engines running: everywhere, or for one app.
        config.idle_stop_minutes = Some(0.0);
        assert_eq!(config.idle_stop("photocraft"), None);
        assert_eq!(config.idle_stop("figcraft"), Some(Duration::from_secs(2 * 60)));
        config.apps.get_mut("figcraft").unwrap().idle_stop_minutes = Some(0.0);
        config.idle_stop_minutes = None;
        assert_eq!(config.idle_stop("figcraft"), None);
        assert_eq!(config.idle_stop("photocraft"), Some(Duration::from_secs(10 * 60)));
    }

    /// How an app is started sits beside its other settings, under the names it has always had.
    #[test]
    fn how_an_app_is_started_is_kept_as_older_hubs_wrote_it() {
        let text = "[apps.fork]
port = 7830
cli = [\"fork-cli\"]
args = [\"mcp\", \"--headless\"]
library = false
root_flags = [\"--read\", \"--write\"]
multi_root = true
root_required = false
custom = true

[apps.fork.attach]
args = [\"mcp\", \"--attach\", \"{port}\"]

[apps.fork.live]
port = 7930
control = 7730
";
        let config = Config::parse(text).unwrap();
        let fork = &config.apps["fork"];
        assert_eq!(fork.start.args.as_deref(), Some(&["mcp".to_string(), "--headless".to_string()][..]));
        assert_eq!((fork.start.multi_root, fork.start.single_write_root), (Some(true), None));
        assert_eq!(fork.start.attach.as_ref().unwrap().args_for(7730), ["mcp", "--attach", "7730"]);
        assert_eq!(fork.live, Some(LiveConfig { port: 7930, control: 7730 }));
        let written: toml::Table = toml::from_str(&toml::to_string_pretty(&config).unwrap()).unwrap();
        assert_eq!(written["apps"], toml::from_str::<toml::Table>(text).unwrap()["apps"]);
    }

    #[test]
    fn a_file_that_cant_be_read_is_never_saved_over() {
        // One bad value spoils the whole file: the settings are empty, and say why.
        let bad = Config::parse("[apps.photocraft]\nport = 70000\n");
        assert!(bad.is_err());
        in_a_folder("unreadable", |file, lock| {
            let text = "[apps.photocraft]\nport = 70000\n";
            fs::write(file, text).unwrap();
            let refused = update_in(file, lock, |_| -> Result<(), String> { panic!("there is nothing to change") }).unwrap_err();
            assert!(refused.contains("nothing was saved"), "{refused}");
            assert_eq!(fs::read_to_string(file).unwrap(), text);
            // What changes something else too asks first, and hears the same.
            assert_eq!(Config::load_from(file).writable().unwrap_err(), refused);
        });
        assert!(Config::default().writable().is_ok());
        // A byte order mark, as Notepad writes, is no reason to refuse it.
        assert_eq!(Config::parse("\u{feff}[apps.photocraft]\nport = 7801\n").unwrap().apps["photocraft"].port, 7801);
    }

    /// Runs a test on a settings file of its own, not made yet, and its lock.
    fn in_a_folder(name: &str, test: impl FnOnce(&Path, &Path)) {
        let dir = std::env::temp_dir().join(format!("crafthub-config-{name}-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        test(&dir.join("config.toml"), &dir.join("config.toml.lock"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_change_that_fails_or_changes_nothing_writes_nothing() {
        in_a_folder("update", |file, lock| {
            assert_eq!(update_in(file, lock, |config| Ok(config.apps.len())), Ok(0));
            assert!(!file.exists(), "nothing to keep: no file");
            // Written by hand, with a comment the hub doesn't keep when it writes.
            let text = "# mine\ntheme = \"dark\"\n";
            fs::write(file, text).unwrap();
            let failed = update_in(file, lock, |config| {
                config.theme = Some("light".into());
                Err::<(), _>("no".to_string())
            });
            assert_eq!(failed, Err("no".to_string()));
            update_in(file, lock, |config| {
                config.theme = Some("dark".into());
                Ok(())
            })
            .unwrap();
            assert_eq!(fs::read_to_string(file).unwrap(), text);
            assert!(!lock.exists(), "let go of when done");

            update_in(file, lock, |config| {
                config.theme = Some("light".into());
                Ok(())
            })
            .unwrap();
            assert_eq!(Config::load_from(file).theme.as_deref(), Some("light"));
        });
    }

    #[test]
    fn a_lock_left_by_a_program_that_ended_is_taken_over() {
        let dir = std::env::temp_dir().join(format!("crafthub-stale-lock-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml.lock");
        let stale = fs::File::create(&file).unwrap();
        stale.set_modified(std::time::SystemTime::now() - Duration::from_secs(60)).unwrap();
        drop(stale);
        let began = std::time::Instant::now();
        let lock = lock_file(&file).unwrap();
        assert!(began.elapsed() < Duration::from_secs(2), "taken over at once, not after the wait");
        drop(lock);
        assert!(!file.exists(), "let go of when done");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_lock_is_held_by_one_at_a_time() {
        let dir = std::env::temp_dir().join(format!("crafthub-lock-test-{}", std::process::id()));
        let file = dir.join("config.toml.lock");
        let first = lock_file(&file).unwrap();
        let waiting = {
            let file = file.clone();
            std::thread::spawn(move || {
                let began = std::time::Instant::now();
                let _second = lock_file(&file).unwrap();
                began.elapsed()
            })
        };
        std::thread::sleep(Duration::from_millis(300));
        drop(first);
        assert!(waiting.join().unwrap() >= Duration::from_millis(250));
        assert!(!file.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Each finds the lock at every moment of another's letting it go.
    #[test]
    fn a_lock_being_let_go_is_waited_for() {
        in_a_folder("contended-lock", |_, lock| {
            std::thread::scope(|scope| {
                for _ in 0..6 {
                    scope.spawn(|| (0..40).for_each(|_| drop(lock_file(lock).unwrap())));
                }
            });
        });
    }

    #[test]
    fn quiet_stop_is_the_apps_own_then_the_hubs_then_thirty_minutes() {
        let mut config: Config = toml::from_str("[apps.photocraft]\nport = 7801\n").unwrap();
        assert_eq!(config.quiet_stop("photocraft"), Some(Duration::from_secs(30 * 60)));
        config = toml::from_str("quiet_stop_minutes = 60\n[apps.photocraft]\nport = 7801\n[apps.figcraft]\nport = 7802\nquiet_stop_minutes = 0\n").unwrap();
        assert_eq!(config.quiet_stop("photocraft"), Some(Duration::from_secs(60 * 60)));
        assert_eq!(config.quiet_stop("figcraft"), None);
        // Apart from the stop with no session.
        assert_eq!(config.idle_stop("figcraft"), Some(Duration::from_secs(10 * 60)));
    }

    #[test]
    fn idle_stop_takes_fractions_and_ignores_nonsense() {
        let config: Config = toml::from_str("idle_stop_minutes = 0.5\n").unwrap();
        assert_eq!(config.idle_stop("any"), Some(Duration::from_secs(30)));
        for nonsense in [-1.0, f64::NAN, f64::INFINITY, 1e300] {
            let config = Config { idle_stop_minutes: Some(nonsense), ..Config::default() };
            assert_eq!(config.idle_stop("any"), None, "{nonsense}");
        }
    }

    #[test]
    fn live_servers_keep_their_ports() {
        let text = "[apps.figcraft]
port = 7805

[apps.figcraft.live]
port = 7905
control = 7705

[apps.wordcraft]
port = 7806
";
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.port_of("figcraft"), Some(7805));
        assert_eq!(config.port_of("figcraft-live"), Some(7905));
        // Set up for the app alone: no live server yet.
        assert_eq!(config.port_of("wordcraft-live"), None);
        assert_eq!(config.port_of("nothing-live"), None);
        let owners: Vec<(String, u16)> = config.port_owners().into_iter().map(|(owner, port)| (owner.to_string(), port)).collect();
        let owners: Vec<(&str, u16)> = owners.iter().map(|(owner, port)| (owner.as_str(), *port)).collect();
        assert_eq!(owners, [("figcraft", 7805), ("figcraft-live", 7905), ("the desktop app of figcraft-live (its control port)", 7705), ("wordcraft", 7806)]);
        // Written back as it was read.
        let back: Config = toml::from_str(&toml::to_string_pretty(&config).unwrap()).unwrap();
        assert_eq!(back.apps["figcraft"].live, Some(LiveConfig { port: 7905, control: 7705 }));
        assert!(!toml::to_string_pretty(&back).unwrap().contains("[apps.wordcraft.live]"));
    }

    #[test]
    fn a_server_is_told_by_its_name() {
        for (name, app, live) in [("figcraft", "figcraft", false), ("figcraft-live", "figcraft", true), ("live", "live", false)] {
            let server = ServerId::parse(name);
            assert_eq!((server.app.as_str(), server.live), (app, live), "{name}");
            assert_eq!(server.to_string(), name);
        }
        // An app that was given such a name is an app: its port is its own.
        let config: Config = toml::from_str("[apps.my-live]\nport = 7830\n").unwrap();
        assert_eq!(config.server("my-live"), ServerId { app: "my-live".into(), live: false });
        assert_eq!(config.port_of("my-live"), Some(7830));
    }

    #[test]
    fn idle_stop_survives_saving() {
        let mut config = Config { clients: Some(vec!["claude-code".into()]), idle_stop_minutes: Some(25.0), ..Config::default() };
        config.apps.insert("photocraft".into(), AppConfig { port: 7801, idle_stop_minutes: Some(0.0), ..AppConfig::default() });
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.idle_stop_minutes, Some(25.0));
        assert_eq!(back.apps["photocraft"].idle_stop_minutes, Some(0.0));
        // Not set: not written, so a file saved before the setting existed stays as it was.
        let plain = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!plain.contains("idle_stop"));
    }
}
