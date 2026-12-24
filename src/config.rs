//! The hub's settings: which apps are set up, on which port, and how custom apps are started.

use crate::files::WriteError;
use crate::lock;
use crate::profiles::Start;
use crate::{files, paths};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use toml_edit::{DocumentMut, Item, TableLike};

/// How many minutes an engine may sit with no session before its server stops it, unless the
/// settings say otherwise. Also how long a server with nothing connected waits before it exits.
pub const IDLE_STOP_MINUTES: f64 = 10.0;

/// How many minutes an engine may go without a request while sessions stay connected before its
/// server stops it, unless the settings say otherwise.
pub const QUIET_STOP_MINUTES: f64 = 30.0;

/// What an app's live server is called, after the app's id: `figcraft-live`.
pub const LIVE_SUFFIX: &str = "-live";

/// Whether `id` can be an app's id: lowercase letters, digits and dashes, not starting with a dash.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !id.starts_with('-')
}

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

/// The control panel's theme, when it isn't the system's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
}

impl Theme {
    /// The theme called this in the settings.
    pub fn named(name: &str) -> Option<Theme> {
        match name {
            "light" => Some(Theme::Light),
            "dark" => Some(Theme::Dark),
            _ => None,
        }
    }
}

/// A theme this hub doesn't know spoils no other setting: the panel is as the system is, and the
/// file keeps it.
fn known_theme<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Theme>, D::Error> {
    String::deserialize(value).map(|name| Theme::named(&name))
}

/// Why the settings file, which is there, can't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    pub file: PathBuf,
    /// In the words of the system, or of what reads TOML.
    pub why: String,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} can't be read: {}", self.file.display(), self.why)
    }
}

/// Why the settings couldn't be changed. As text it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    /// Saving over a file that can't be read would lose what it holds.
    Unreadable(Unreadable),
    /// Another program is at it: it holds this lock.
    Busy { lock: PathBuf },
    /// The lock couldn't be taken, for what the system says.
    NoLock { lock: PathBuf, why: String },
    /// The file couldn't be written.
    NotWritten { file: PathBuf, why: WriteError },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            SettingsError::Unreadable(why) => {
                write!(f, "{why}. Fix it, or move it away to start afresh: nothing was saved, so what it holds isn't lost.")
            }
            SettingsError::Busy { lock } => write!(f, "the hub's settings are being changed by another program (lock {}): try again", lock.display()),
            SettingsError::NoLock { lock, why } => write!(f, "cannot take the settings' lock {}: {why}", lock.display()),
            SettingsError::NotWritten { file, why } => write!(f, "cannot write {}: {why}", file.display()),
        }
    }
}

impl From<SettingsError> for String {
    fn from(error: SettingsError) -> String {
        error.to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Why the settings file couldn't be read, when it is there but isn't valid: the settings are
    /// then empty, and nothing is saved over the file (see [`update`]).
    #[serde(skip)]
    pub unreadable: Option<Unreadable>,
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
    #[serde(default, deserialize_with = "known_theme", skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    /// What this hub doesn't know: a mistyped name, or a setting of a newer hub. Kept, and named by
    /// [`Config::unknown`].
    #[serde(flatten)]
    pub other: toml::Table,
}

/// Where an AI client keeps its MCP servers, for a client the hub has no built-in knowledge of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomClient {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The settings file.
    pub file: String,
    /// `json` (the default), `jsonc` (JSON with comments, which are kept) or `toml`.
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
    /// What this hub doesn't know, as in [`Config`].
    #[serde(flatten)]
    pub other: toml::Table,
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
        let unreadable = |why: String| Config { unreadable: Some(Unreadable { file: file.to_path_buf(), why }), ..Config::default() };
        match fs::read_to_string(file) {
            Ok(text) => Config::parse(&text).unwrap_or_else(unreadable),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => unreadable(e.to_string()),
        }
    }

    fn parse(text: &str) -> Result<Config, String> {
        // Where it is comes first in what the error prints, then the line itself and the reason.
        let reason = |e: &toml::de::Error| e.message().lines().collect::<Vec<_>>().join(", ");
        toml::from_str(files::without_bom(text)).map_err(|e| format!("{}: {}", e.to_string().lines().next().unwrap_or(""), reason(&e)))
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
    pub fn writable(&self) -> Result<(), SettingsError> {
        self.unreadable.clone().map_or(Ok(()), |why| Err(SettingsError::Unreadable(why)))
    }

    /// The settings in the file that this hub doesn't know, and so doesn't use, as people read them:
    /// "`idle_stop_minute` in [apps.photocraft]". Of every app, or of this one.
    pub fn unknown(&self, app: Option<&str>) -> Vec<String> {
        let own = self.apps.iter().filter(|(id, _)| app.is_none_or(|app| app == id.as_str()));
        let in_apps = own.flat_map(|(id, saved)| saved.other.keys().map(move |name| format!("`{name}` in [apps.{id}]")));
        self.other.keys().map(|name| format!("`{name}`")).chain(in_apps).collect()
    }

    /// Writes what has changed since `before` into the file, whose other lines stay as they are, with
    /// the comments. A file that isn't there yet is written whole.
    fn save_to(&self, file: &Path, before: &Config) -> Result<(), SettingsError> {
        let not_written = |why: WriteError| SettingsError::NotWritten { file: file.to_path_buf(), why };
        let whole = toml::to_string_pretty(self).map_err(|e| not_written(WriteError::System(e.to_string())))?;
        let text = match fs::read_to_string(file) {
            Ok(text) if !text.trim().is_empty() => {
                let new = edited(files::without_bom(&text), before, self, &whole).unwrap_or(whole);
                // Written back with the line endings it had: the TOML library ends every line with \n.
                files::with_line_endings_of(&text, &new)
            }
            _ => whole,
        };
        files::write_atomic(file, text.as_bytes()).map_err(not_written)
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

/// This settings file with what has changed from `before` to `after` changed in it. `whole` is `after`
/// as it is written the first time: what is new is taken from there. `None` when the file doesn't
/// then read as `after`.
fn edited(text: &str, before: &Config, after: &Config, whole: &str) -> Option<String> {
    let mut file: DocumentMut = text.parse().ok()?;
    if file.is_empty() {
        // Only comments.
        return Some(format!("{}\n\n{whole}", text.trim_end()));
    }
    let new: DocumentMut = whole.parse().ok()?;
    let values = |config: &Config| toml::Table::try_from(config).ok();
    edit_table(file.as_table_mut(), &values(before)?, &values(after)?, new.as_table());
    let text = file.to_string();
    (Config::parse(&text).as_ref() == Ok(after)).then_some(text)
}

fn edit_table(file: &mut dyn TableLike, before: &toml::Table, after: &toml::Table, new: &dyn TableLike) {
    for name in before.keys().filter(|name| !after.contains_key(*name)) {
        file.remove(name);
    }
    for (name, value) in after.iter().filter(|(name, value)| before.get(*name) != Some(value)) {
        let Some(new) = new.get(name) else { continue };
        if let (Some(toml::Value::Table(before)), toml::Value::Table(after), Some(new)) = (before.get(name), value, new.as_table_like()) {
            if let Some(table) = file.get_mut(name).and_then(Item::as_table_like_mut) {
                edit_table(table, before, after, new);
                continue;
            }
        }
        let mut new = placed(new);
        let Some(there) = file.get_mut(name) else {
            file.insert(name, new);
            continue;
        };
        // The comment beside a value stays with it.
        if let (Some(old), Some(new)) = (there.as_value(), new.as_value_mut()) {
            *new.decor_mut() = old.decor().clone();
        }
        *there = new;
    }
}

/// A table of another document, to put after the tables that are there: it knows its place in its
/// own, which is no place here.
fn placed(item: &Item) -> Item {
    let Item::Table(from) = item else { return item.clone() };
    let mut table = toml_edit::Table::new();
    table.set_implicit(from.is_implicit());
    table.decor_mut().set_prefix("\n");
    for (name, item) in from {
        table.insert(name, placed(item));
    }
    Item::Table(table)
}

/// Changes the settings: the only way to. `change` gets them as they are now, and what it leaves is
/// written into the file; when it fails, or changes nothing, nothing is. The lock is held all along,
/// so that the panel and a command changing them at the same moment don't undo each other's change:
/// what takes long (a download, a tool's help) is done before, and `change` doesn't call this again.
pub fn update<T>(change: impl FnOnce(&mut Config) -> Result<T, SettingsError>) -> Result<T, SettingsError> {
    update_or(change)
}

/// [`update`], for a change that is refused with an error of its own.
pub fn update_or<T, E: From<SettingsError>>(change: impl FnOnce(&mut Config) -> Result<T, E>) -> Result<T, E> {
    update_in(&paths::config_file(), &paths::config_lock(), change)
}

fn update_in<T, E: From<SettingsError>>(file: &Path, lock: &Path, change: impl FnOnce(&mut Config) -> Result<T, E>) -> Result<T, E> {
    let _lock = lock::take(lock, Duration::from_secs(10))
        .map_err(|e| SettingsError::NoLock { lock: lock.to_path_buf(), why: e.to_string() })?
        .ok_or_else(|| SettingsError::Busy { lock: lock.to_path_buf() })?;
    let mut config = Config::load_from(file);
    config.writable()?;
    let before = config.clone();
    let changed = change(&mut config)?;
    if config != before {
        config.save_to(file, &before)?;
    }
    Ok(changed)
}

/// Whether [`update`] would be refused because the settings can't be read. What changes something
/// else too (a client's file, a running server) asks before it does.
pub fn ensure_writable() -> Result<(), SettingsError> {
    Config::load().writable()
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
    use crate::testing::Folder;

    #[test]
    fn app_ids_are_plain() {
        assert!(valid_id("chromaforge"));
        assert!(valid_id("craft-anything"));
        assert!(!valid_id("Chroma Forge"));
        assert!(!valid_id("-x"));
        assert!(!valid_id(""));
    }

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
            let refused = update_in(file, lock, |_| -> Result<(), SettingsError> { panic!("there is nothing to change") }).unwrap_err();
            let why = "TOML parse error at line 2, column 8: invalid value: integer `70000`, expected u16";
            let said =
                format!("{} can't be read: {why}. Fix it, or move it away to start afresh: nothing was saved, so what it holds isn't lost.", file.display());
            assert_eq!(refused.to_string(), said);
            assert_eq!(fs::read_to_string(file).unwrap(), text);
            // What changes something else too asks first, and hears the same.
            assert_eq!(Config::load_from(file).writable().unwrap_err(), refused);
        });
        assert!(Config::default().writable().is_ok());
        // A byte order mark, as Notepad writes, is no reason to refuse it.
        assert_eq!(Config::parse("\u{feff}[apps.photocraft]\nport = 7801\n").unwrap().apps["photocraft"].port, 7801);
    }

    /// Where it is and what is wrong there: a table without its port, as when a setting is written
    /// for an app that wasn't added.
    #[test]
    fn a_file_that_cant_be_read_says_what_is_wrong() {
        for (text, place, reason) in [
            ("[apps.photocraft]\nidle_stop_minutes = 0\n", "line 1, column 1", "missing field `port`"),
            ("theme = \"dark\"\n[apps.photocraft]\nport = 70000\n", "line 3, column 8", "invalid value: integer `70000`, expected u16"),
            (
                "[apps.photocraft]\nport = 7801\n[apps.photocraft]\nport = 7801\n",
                "line 3, column 1",
                "invalid table header, duplicate key `photocraft` in table `apps`",
            ),
        ] {
            assert_eq!(Config::parse(text).unwrap_err(), format!("TOML parse error at {place}: {reason}"));
        }
    }

    /// Runs a test on a settings file of its own, not made yet, and its lock.
    fn in_a_folder(name: &str, test: impl FnOnce(&Path, &Path)) {
        let dir = Folder::new(name);
        test(&dir.join("config.toml"), &dir.join("config.lock"));
    }

    #[test]
    fn a_change_that_fails_or_changes_nothing_writes_nothing() {
        in_a_folder("update", |file, lock| {
            assert_eq!(update_in(file, lock, |config| Ok::<_, String>(config.apps.len())), Ok(0));
            assert!(!file.exists(), "nothing to keep: no file");
            // Written by hand, with a comment.
            let text = "# mine\ntheme = \"dark\"\n";
            fs::write(file, text).unwrap();
            let failed = update_in(file, lock, |config| {
                config.theme = Some(Theme::Light);
                Err::<(), _>("no".to_string())
            });
            assert_eq!(failed, Err("no".to_string()));
            update_in(file, lock, |config| {
                config.theme = Some(Theme::Dark);
                Ok::<_, String>(())
            })
            .unwrap();
            assert_eq!(fs::read_to_string(file).unwrap(), text);
            assert!(lock::take(lock, Duration::ZERO).unwrap().is_some(), "let go of when done");

            update_in(file, lock, |config| {
                config.theme = Some(Theme::Light);
                Ok::<_, String>(())
            })
            .unwrap();
            assert_eq!(fs::read_to_string(file).unwrap(), "# mine\ntheme = \"light\"\n");
        });
    }

    /// People edit the file by hand, as TECHNICAL.md says: a change touches its own lines only.
    #[test]
    fn a_change_leaves_the_rest_of_the_file_as_it_is() {
        let text = "# My settings.
theme = \"dark\" # easier on the eyes
clients = [\"codex\"]

# The one I use most.
[apps.photocraft]
idle_stop_minute = 0
port = 7801   # not 7800
roots = [
    'D:\\Photos', # the disk
]
new_in_version_nine = { a = 1 }

[apps.figcraft] # and this
port = 7805
live = { port = 7905, control = 7705 }

[something.of.a.newer.hub]
kept = 2026-11-16
";
        in_a_folder("edited", |file, lock| {
            fs::write(file, text).unwrap();
            let change = |change: &dyn Fn(&mut Config)| {
                update_in(file, lock, |config| {
                    change(config);
                    Ok::<_, String>(())
                })
                .unwrap();
                fs::read_to_string(file).unwrap()
            };
            let said = Config::load_from(file).unknown(None);
            assert_eq!(said, ["`something`", "`idle_stop_minute` in [apps.photocraft]", "`new_in_version_nine` in [apps.photocraft]"]);
            assert_eq!(Config::load_from(file).unknown(Some("figcraft")), ["`something`"]);

            // A value of the hub's, one of an app's and one in an inline table: each in its place.
            let now = change(&|config| {
                config.theme = Some(Theme::Light);
                config.apps.get_mut("photocraft").unwrap().port = 7811;
                config.apps.get_mut("figcraft").unwrap().live = Some(LiveConfig { port: 7915, control: 7705 });
            });
            let expected = text.replace("\"dark\"", "\"light\"").replace("7801", "7811").replace("7905", "7915");
            assert_eq!(now, expected);

            // A new app, and the live server of one that was there, after the apps that are there; a
            // new setting of the hub's before the tables.
            let now = change(&|config| {
                config.language = Some("it".into());
                config.apps.insert("wordcraft".into(), AppConfig { port: 7806, ..AppConfig::default() });
                config.apps.get_mut("photocraft").unwrap().live = Some(LiveConfig { port: 7901, control: 7701 });
            });
            let expected = expected
                .replace("[\"codex\"]\n", "[\"codex\"]\nlanguage = \"it\"\n")
                .replace("{ a = 1 }\n", "{ a = 1 }\n\n[apps.photocraft.live]\nport = 7901\ncontrol = 7701\n")
                .replace("control = 7705 }\n", "control = 7705 }\n\n[apps.wordcraft]\nport = 7806\n");
            assert_eq!(now, expected);

            // Taken out: its lines go, and only those.
            let now = change(&|config| {
                config.apps.remove("wordcraft");
                config.apps.remove("photocraft");
                config.language = None;
            });
            let (before, after) = (text.find("# The one").unwrap(), text.find("[apps.figcraft]").unwrap());
            let expected = format!("{}{}", &text[..before], &text[after..]).replace("\"dark\"", "\"light\"").replace("7905", "7915");
            assert_eq!(now, expected);
        });
    }

    /// Saved by a program that ends its lines the way Windows does, it still has them all so.
    #[test]
    fn a_change_keeps_the_file_s_line_endings() {
        for text in ["# mine\r\ntheme = \"dark\"\r\n\r\n[apps.photocraft]\r\nport = 7801\r\n", "# mine\r\n"] {
            in_a_folder("endings", |file, lock| {
                fs::write(file, text).unwrap();
                update_in(file, lock, |config| {
                    config.apps.insert("wordcraft".into(), AppConfig { port: 7806, ..AppConfig::default() });
                    Ok::<_, String>(())
                })
                .unwrap();
                assert_eq!(fs::read_to_string(file).unwrap(), format!("{text}\r\n[apps.wordcraft]\r\nport = 7806\r\n"));
            });
        }
    }

    /// A theme of a newer hub, or a mistyped one, is the system's here: everything else is read, and
    /// it stays in the file until another is chosen.
    #[test]
    fn a_theme_the_hub_doesnt_know_spoils_nothing() {
        in_a_folder("theme", |file, lock| {
            fs::write(file, "theme = \"sepia\"\nlanguage = \"it\"\n").unwrap();
            let config = Config::load_from(file);
            assert_eq!((config.theme, config.language.as_deref(), config.unreadable), (None, Some("it"), None));
            let set = |change: fn(&mut Config)| {
                update_in(file, lock, |config| {
                    change(config);
                    Ok::<_, String>(())
                })
                .unwrap();
                fs::read_to_string(file).unwrap()
            };
            assert_eq!(set(|config| config.language = Some("en".into())), "theme = \"sepia\"\nlanguage = \"en\"\n");
            assert_eq!(set(|config| config.theme = Some(Theme::Dark)), "theme = \"dark\"\nlanguage = \"en\"\n");
            assert_eq!(set(|config| config.theme = None), "language = \"en\"\n");
        });
    }

    /// The first time, and whatever was in the file before, the settings that are read back are
    /// those that were saved.
    #[test]
    fn a_first_app_is_written_as_ever() {
        let photocraft = |config: &mut Config| -> Result<(), String> {
            config.apps.insert("photocraft".into(), AppConfig { port: 7801, roots: Some(vec!["/a".into(), "/b".into()]), ..AppConfig::default() });
            Ok(())
        };
        let app = "[apps.photocraft]\nport = 7801\nroots = [\n    \"/a\",\n    \"/b\",\n]\n";
        for (was, now) in [
            (None, app.to_string()),
            (Some("\n"), app.to_string()),
            (Some("theme = \"dark\"\n\n[apps]\n"), format!("theme = \"dark\"\n\n[apps]\n\n{app}")),
            (Some("# none yet\n"), format!("# none yet\n\n{app}")),
            (Some("apps = {}\n"), "apps = { photocraft = { port = 7801, roots = [\n    \"/a\",\n    \"/b\",\n] } }\n".to_string()),
        ] {
            in_a_folder("first", |file, lock| {
                if let Some(was) = was {
                    fs::write(file, was).unwrap();
                }
                update_in(file, lock, photocraft).unwrap();
                assert_eq!(fs::read_to_string(file).unwrap(), now, "{was:?}");
            });
        }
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
