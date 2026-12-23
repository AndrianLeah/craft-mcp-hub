//! Registering an app's bridge with AI clients.
//!
//! Every client is told the same thing: a stdio MCP server that runs `crafthub connect <app>`.
//! What differs is where each one keeps its servers:
//!
//! - Claude Code: its user settings, changed through its own `claude mcp` command, because
//!   running sessions rewrite that file all the time;
//! - most others: a JSON file with an object of servers, under a key of the client's own;
//! - Zed: the same, in a settings file that may have comments, which are kept;
//! - Codex: `[mcp_servers.<name>]` tables in a TOML file.
//!
//! The files belong to the clients and may hold other servers' secrets. So they are edited in
//! place (the rest of the file, its key order, indentation and comments are kept), written in one
//! step without loosening who may read them, copied to the hub's backup folder first, and left
//! untouched when they can't be parsed.

use crate::config::{Config, CustomClient};
use crate::{paths, sync, timefmt};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

mod backup;
mod claude_code;
mod edit;
mod formats;
mod locations;
mod snapshot;
mod table;
pub use claude_code::{claude_found, NO_CLAUDE};
pub use formats::Format;
use formats::{command_and_args, is_bridge, Bridge, Servers, Shape};
pub use snapshot::{Snapshot, Summary};
use table::BUILT_IN;
pub use table::CLAUDE_CODE;

/// What a client's settings say about one of our app names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Registration {
    Missing,
    /// Registered to launch this hub's bridge.
    Ours,
    /// Registered to launch the bridge of a hub elsewhere, this program: this hub was there before it
    /// was reinstalled, or it is another copy of it. It is the hub's own entry all the same.
    OursElsewhere(String),
    /// Registered by something else; the text describes it.
    Other(String),
}

impl Registration {
    /// Whether the hub registered it, also from another place.
    pub fn is_ours(&self) -> bool {
        matches!(self, Registration::Ours | Registration::OursElsewhere(_))
    }
}

enum Kind {
    /// Claude Code, whose own program changes its settings.
    ClaudeCode,
    /// A file with the servers under `key`, each an entry of this shape.
    File { format: Format, key: &'static str, shape: Shape },
    /// A client described in a format the hub doesn't know: why its file can't be used.
    Unknown(String),
}

/// Where a client's settings file is.
enum Location {
    /// A built-in client's file, which depends on the system and on what is installed.
    Known(fn() -> PathBuf),
    At(PathBuf),
}

/// What says a client is on this computer.
#[derive(Clone, Copy)]
enum Found {
    /// The folder its settings file is in: the client makes it when it first runs.
    Folder,
    /// The settings file itself, for a client whose folder another program may make too.
    File,
}

pub struct Client {
    pub id: &'static str,
    pub name: &'static str,
    kind: Kind,
    file: Location,
    found: Found,
    /// Whether the client reads its servers only when it starts.
    pub needs_restart: bool,
    /// What the client calls itself when it connects (see [`identify`]), in small letters.
    says: &'static [&'static str],
    /// See [`color`].
    color: [u8; 3],
}

pub fn is_built_in(id: &str) -> bool {
    BUILT_IN.iter().any(|client| client.id == id)
}

/// A client the user (or their AI) described to the hub: where it keeps its servers and how.
///
/// The hub hands clients around as `&'static`, so a described one is created once and kept for
/// the life of the process; the same description always gives the same client.
fn custom(id: &str, described: &CustomClient) -> &'static Client {
    static KNOWN: Mutex<Vec<(String, CustomClient, &'static Client)>> = Mutex::new(Vec::new());
    let mut known = sync::lock(&KNOWN);
    if let Some((_, _, client)) = known.iter().find(|(known_id, known_as, _)| known_id == id && known_as == described) {
        return client;
    }
    let keep = |text: &str| -> &'static str { Box::leak(text.to_string().into_boxed_str()) };
    // The settings may have been written by hand.
    let format = if described.format.is_empty() { Ok(Format::Json) } else { described.format.parse::<Format>() };
    let kind = match format {
        Ok(format) => {
            let key = keep(if described.key.is_empty() { format.usual_key() } else { &described.key });
            Kind::File { format, key, shape: if described.typed { Shape::Typed } else { Shape::Plain } }
        }
        Err(why) => Kind::Unknown(why),
    };
    let client: &'static Client = Box::leak(Box::new(Client {
        id: keep(id),
        name: keep(if described.name.is_empty() { id } else { &described.name }),
        kind,
        file: Location::At(PathBuf::from(&described.file)),
        found: Found::Folder,
        needs_restart: described.restart,
        says: &[],
        color: UNKNOWN_COLOR,
    }));
    known.push((id.to_string(), described.clone(), client));
    client
}

/// Every client the hub can register apps with: the built-in ones, then the described ones.
pub fn all_in(config: &Config) -> Vec<&'static Client> {
    let described = config.custom_clients.iter().filter(|(id, _)| !is_built_in(id)).map(|(id, described)| custom(id, described));
    BUILT_IN.iter().chain(described).collect()
}

pub fn all() -> Vec<&'static Client> {
    all_in(&Config::load())
}

/// The client a session comes from, by the name it gave as it connected (MCP's `clientInfo`, as in
/// "claude-code 2.1.4" or "claude-ai 0.1.0"): the id of a client the hub knows, or `None`. A client is
/// known by its words ([`Client::says`]), whole and one after another: the longest ones, then the first
/// ones, as "cursor-vscode" is Cursor. A described client is known by its id or its name.
pub fn identify(client_info: &str) -> Option<&'static str> {
    identify_among(all, client_info)
}

fn identify_among(all: impl FnOnce() -> Vec<&'static Client>, client_info: &str) -> Option<&'static str> {
    let info = words(client_info);
    let place = |phrase: &str| -> Option<(Reverse<usize>, usize)> {
        let phrase = words(phrase);
        let at = info.windows(phrase.len().max(1)).position(|part| part == phrase)?;
        Some((Reverse(phrase.len()), at))
    };
    let known = BUILT_IN.iter().flat_map(|client| client.says.iter().filter_map(move |phrase| Some((place(phrase)?, client.id))));
    if let Some((_, id)) = known.min() {
        return Some(id);
    }
    all().into_iter().filter(|client| !is_built_in(client.id)).find(|client| place(client.id).or_else(|| place(client.name)).is_some()).map(|client| client.id)
}

/// The words of a name, in small letters.
fn words(name: &str) -> Vec<String> {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// The colour of a client the hub has no colour for.
pub const UNKNOWN_COLOR: [u8; 3] = [0x80, 0x7B, 0x72];

/// The colour the panel draws a client in (red, green, blue), by its id.
pub fn color(id: Option<&str>) -> [u8; 3] {
    BUILT_IN.iter().find(|client| Some(client.id) == id).map_or(UNKNOWN_COLOR, |client| client.color)
}

pub fn get(id: &str) -> Option<&'static Client> {
    all().into_iter().find(|client| client.id == id)
}

/// The clients the hub registers apps with.
pub fn enabled(config: &Config) -> Vec<&'static Client> {
    let all = all_in(config);
    match &config.clients {
        Some(ids) => ids.iter().filter_map(|id| all.iter().copied().find(|client| client.id == id)).collect(),
        // Before clients could be chosen, the hub set up Claude Code.
        None => all.into_iter().filter(|client| client.id == CLAUDE_CODE && client.detected()).collect(),
    }
}

// ---------------------------------------------------------------- one client

/// Whether a client had these servers before the hub was in it: none is the hub's.
fn from_before(servers: &Servers) -> bool {
    !servers.iter().any(|(app, server)| is_bridge(server, app))
}

pub fn registration(servers: &Servers, app: &str) -> Registration {
    registration_for(servers, app, &paths::hub_exe())
}

fn registration_for(servers: &Servers, app: &str, hub: &Path) -> Registration {
    let Some(server) = servers.get(app) else { return Registration::Missing };
    let (command, args) = command_and_args(server);
    // Also the same program by another path: a link to it, as in a folder on PATH pointing into the app.
    if paths::same_place(command, &hub.to_string_lossy()) && args == ["connect", app] {
        return Registration::Ours;
    }
    if is_bridge(server, app) {
        return Registration::OursElsewhere(command.to_string());
    }
    let what = if command.is_empty() { server.get("url").and_then(Value::as_str).unwrap_or("another server") } else { command };
    Registration::Other(paths::file_name(Path::new(what)))
}

impl Client {
    /// The file the client keeps its servers in.
    pub fn settings_file(&self) -> PathBuf {
        match &self.file {
            Location::Known(find) => find(),
            Location::At(file) => file.clone(),
        }
    }

    /// Whether the client looks installed on this computer.
    pub fn detected(&self) -> bool {
        match (&self.kind, self.found) {
            (Kind::ClaudeCode, _) => self.settings_file().exists() || claude_found(),
            (_, Found::File) => self.settings_file().is_file(),
            (_, Found::Folder) => self.settings_file().parent().is_some_and(Path::is_dir),
        }
    }

    /// Why the hub can't use the client as it is described in the settings, when it can't.
    pub fn problem(&self) -> Option<String> {
        match &self.kind {
            Kind::Unknown(why) => Some(format!("{why}: describe {} again with `crafthub clients add`.", self.id)),
            Kind::ClaudeCode | Kind::File { .. } => None,
        }
    }

    /// The servers registered in the client, by name, each with its `command` and `args`.
    /// `None` when the settings can't be read right now; an empty map when there are none.
    pub fn registered(&self) -> Option<Servers> {
        // The panel asks every couple of seconds: a file is parsed again only when it has changed.
        // Two clients may be described on one file, each with a key of its own.
        type Cached = HashMap<(PathBuf, Format, &'static str), (paths::FileStamp, Servers)>;
        static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

        let file = self.settings_file();
        let Some(stamp) = paths::file_stamp(&file) else { return (!file.exists()).then(Servers::new) };
        let (format, key) = self.written()?;
        let place = (file, format, key);
        let mut cache = sync::lock(&CACHE);
        let cache = cache.get_or_insert_with(HashMap::new);
        if let Some((cached_stamp, servers)) = cache.get(&place) {
            if *cached_stamp == stamp {
                return Some(servers.clone());
            }
        }
        let servers = format.read(&fs::read_to_string(&place.0).ok()?, key)?;
        cache.insert(place, (stamp, servers.clone()));
        Some(servers)
    }

    /// How the settings file is written, and what its servers are under.
    fn written(&self) -> Option<(Format, &'static str)> {
        match self.kind {
            Kind::ClaudeCode => Some((Format::Json, Format::Json.usual_key())),
            Kind::File { format, key, .. } => Some((format, key)),
            Kind::Unknown(_) => None,
        }
    }

    fn registration(&self, app: &str) -> Option<Registration> {
        self.registered().map(|servers| registration(&servers, app))
    }

    /// Registers the apps' bridges in the client, replacing whatever was registered under their
    /// names (a bridge from elsewhere is updated, see [`formats::updated`]): one change to its
    /// settings, whatever the number of apps.
    pub fn register(&self, apps: &[&str]) -> Result<(), String> {
        let servers = self.registered().unwrap_or_default();
        let missing: Vec<&str> = apps.iter().copied().filter(|app| registration(&servers, app) != Registration::Ours).collect();
        if missing.is_empty() {
            return Ok(());
        }
        let command = paths::hub_exe().to_string_lossy().into_owned();
        match &self.kind {
            Kind::ClaudeCode => one_by_one(&missing, |app| claude_code::register(self, &Bridge { app, command: &command })),
            Kind::File { format, key, shape } => self.edit(|text| {
                let add = |text: String, app: &&str| format.set(&text, key, &Bridge { app, command: &command }, *shape);
                missing.iter().try_fold(text.to_string(), add).map(Some)
            }),
            Kind::Unknown(_) => Err(self.problem().unwrap_or_default()),
        }
    }

    /// Removes the apps from the client, those this hub registered there, in one change to its
    /// settings. Someone else's server under the same name is left alone.
    pub fn unregister(&self, apps: &[&str]) -> Result<(), String> {
        let Some(servers) = self.registered() else {
            if self.cannot_have(apps) {
                return Ok(());
            }
            let entries = if let [app] = apps { format!("the {app} entry") } else { "the hub's entries".to_string() };
            return Err(format!("could not read {}: {entries} may still be in it", self.settings_file().display()));
        };
        let ours: Vec<&str> = apps.iter().copied().filter(|app| registration(&servers, app).is_ours()).collect();
        if ours.is_empty() {
            return Ok(());
        }
        match &self.kind {
            Kind::ClaudeCode => one_by_one(&ours, claude_code::remove),
            Kind::File { format, key, .. } => self.edit(|text| {
                let left = ours.iter().try_fold(text.to_string(), |text, app| format.remove(&text, key, app))?;
                Ok(self.as_it_was(*format, key, left))
            }),
            Kind::Unknown(_) => Ok(()),
        }
    }

    /// Whether its settings file, which can't be read as what it should be, names neither the hub nor any
    /// of these apps: none of the hub's entries is in it then.
    fn cannot_have(&self, apps: &[&str]) -> bool {
        fs::read(self.settings_file()).is_ok_and(|bytes| {
            // Without the zeros that are every other byte of a file in UTF-16, as Windows PowerShell writes.
            let text = String::from_utf8_lossy(&bytes).replace('\0', "").to_lowercase();
            !text.contains("crafthub") && !apps.iter().any(|app| text.contains(app))
        })
    }

    /// Its settings without what the hub had made to put servers in, once none is left: the servers'
    /// key, when the file had none, and the file itself (`None`), when there was none and nothing else
    /// has come into it.
    fn as_it_was(&self, format: Format, key: &str, text: String) -> Option<String> {
        if format.read(&text, key).is_none_or(|servers| !servers.is_empty()) {
            return Some(text);
        }
        let (dir, name) = self.copies();
        let without = format.without(&text, key);
        match backup::before_the_hub(&dir, self.id, &name, |copy| self.is_from_before(copy)) {
            Some(before) if format.has(&before, key) => Some(text),
            Some(_) => without.or(Some(text)),
            None => (!without.is_some_and(|rest| format.is_blank(&rest))).then_some(text),
        }
    }

    /// Changes the client's settings file, keeping a copy of it as it was.
    fn edit(&self, change: impl Fn(&str) -> Result<Option<String>, String>) -> Result<(), String> {
        let file = self.settings_file();
        let keep = |text: &str| {
            let left = |e| format!("could not keep a copy of {} in {} ({e}), so it was left as it is.", file.display(), paths::backup_dir().display());
            self.back_up(text).map_err(left)
        };
        // Its folder says that a client is here (see [`Found::Folder`]). A described client's was there before.
        let folder_too = matches!(self.file, Location::Known(_));
        edit::edit(&file, &paths::clients_lock(), folder_too, keep, change)
    }

    /// Keeps a copy of the settings as they are, before they are changed.
    fn back_up(&self, text: &str) -> std::io::Result<()> {
        let (dir, name) = self.copies();
        backup::keep(&dir, self.id, &timefmt::file_stamp(), &name, text)?;
        backup::prune(&dir, self.id, &name, |copy| self.is_from_before(copy));
        Ok(())
    }

    /// Where the copies of its settings file are, and the file's name, which theirs end with.
    fn copies(&self) -> (PathBuf, String) {
        (paths::backup_dir(), self.settings_file().file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
    }

    /// Whether a copy of its settings is from before the hub was in it.
    fn is_from_before(&self, copy: &str) -> bool {
        self.written().and_then(|(format, key)| format.read(copy, key)).is_some_and(|servers| from_before(&servers))
    }
}

/// Makes the same change for each app, and says which ones failed.
fn one_by_one(apps: &[&str], change: impl Fn(&str) -> Result<(), String>) -> Result<(), String> {
    let failures: Vec<String> =
        apps.iter().filter_map(|app| change(app).err().map(|why| if apps.len() == 1 { why } else { format!("{app}: {why}") })).collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// The servers for these apps as text to paste into a client's settings by hand: an `mcpServers`
/// object, or `[mcp_servers.<app>]` tables.
pub fn snippet(apps: &[String], format: Format) -> Result<String, String> {
    let command = paths::hub_exe().to_string_lossy().into_owned();
    let add = |text: String, app: &String| format.set(&text, format.usual_key(), &Bridge { app, command: &command }, Shape::Typed);
    apps.iter().try_fold(String::new(), add)
}

/// Whether the hub has the app registered in any client it knows, enabled or not.
pub fn registered_anywhere(app: &str) -> bool {
    all().into_iter().any(|client| client.registration(app).is_some_and(|registration| registration.is_ours()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use serde_json::json;

    #[test]
    fn a_session_s_client_is_known_by_the_name_it_gives() {
        let described = CustomClient { name: "My Agent".to_string(), file: "/x".to_string(), ..Default::default() };
        let config = Config { custom_clients: [("cline".to_string(), described)].into(), ..Default::default() };
        let identify = |info| identify_among(|| all_in(&config), info);
        assert_eq!(identify("claude-code 2.1.4"), Some(CLAUDE_CODE));
        assert_eq!(identify("claude-ai 0.1.0"), Some("claude-desktop"));
        assert_eq!(identify("local-agent-mode-figcraft 1.0.0"), Some("claude-desktop"));
        assert_eq!(identify("codex-mcp-client 0.46.0"), Some("codex"));
        assert_eq!(identify("Visual Studio Code 1.105.0"), Some("vscode"));
        assert_eq!(identify("cursor-vscode 1.0.0"), Some("cursor"));
        assert_eq!(identify("gemini-cli-mcp-client 0.9"), Some("gemini-cli"));
        assert_eq!(identify("Zed 0.200"), Some("zed"));
        assert_eq!(identify("codex_vscode 0.5"), Some("codex"));
        assert_eq!(identify("lmstudio-mcp-bridge 1.0"), Some("lm-studio"));
        assert_eq!(identify("GitHub Copilot in Visual Studio Code"), Some("vscode"));
        assert_eq!(identify("crafthub-check 1.0"), None);
        // Whole words only: "zed" is in many.
        assert_eq!(identify("customized-agent 1.0"), None);
        assert_eq!(identify(""), None);
        // One that was described to the hub, by its id or its name.
        assert_eq!(identify("cline 3.1"), Some("cline"));
        assert_eq!(identify("my-agent/2.0"), Some("cline"));
        assert_eq!(identify("my other agent"), None);
    }

    const HUB: &str = "/opt/crafthub/crafthub";

    #[test]
    fn tells_our_server_from_someone_elses() {
        let servers = Format::Json
            .read(
                // A path with forward slashes: it splits the same way on every system.
                r#"{"mcpServers":{"figcraft":{"command":"/usr/local/bin/figcraft-cli","args":["mcp"]},"web":{"url":"https://example.com/mcp"}}}"#,
                "mcpServers",
            )
            .unwrap();
        assert_eq!(registration_for(&servers, "figcraft", Path::new(HUB)), Registration::Other("figcraft-cli".to_string()));
        assert_eq!(registration_for(&servers, "lightcraft", Path::new(HUB)), Registration::Missing);
        assert!(matches!(registration_for(&servers, "web", Path::new(HUB)), Registration::Other(_)));
    }

    #[test]
    fn an_entry_of_the_hub_from_where_it_was_before_is_still_ours() {
        let moved = json!({ "command": "C:\\Old place\\crafthub.exe", "args": ["connect", "figcraft"] });
        let servers = Servers::from_iter([("figcraft".to_string(), moved.clone())]);
        let elsewhere = registration_for(&servers, "figcraft", Path::new(HUB));
        assert_eq!(elsewhere, Registration::OursElsewhere("C:\\Old place\\crafthub.exe".to_string()));
        assert!(elsewhere.is_ours() && !from_before(&servers));
        assert!(is_bridge(&json!({ "command": "/opt/old/crafthub", "args": ["connect", "figcraft"] }), "figcraft"));
        // Not for another app, another program, or other arguments.
        assert!(!is_bridge(&moved, "vectorcraft"));
        assert!(!is_bridge(&json!({ "command": "/usr/local/bin/figcraft-cli", "args": ["connect", "figcraft"] }), "figcraft"));
        assert!(!is_bridge(&json!({ "command": "/opt/old/crafthub", "args": ["serve", "figcraft"] }), "figcraft"));
    }

    #[test]
    fn a_client_is_found_by_its_folder_or_by_its_file() {
        let dir = Folder::new("found");
        let file = dir.join("settings.json");
        let client = |found| Client {
            id: "test",
            name: "Test",
            kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Plain },
            file: Location::At(file.clone()),
            found,
            needs_restart: false,
            says: &[],
            color: UNKNOWN_COLOR,
        };
        assert!(client(Found::Folder).detected());
        assert!(!client(Found::File).detected());
        fs::write(&file, "{}").unwrap();
        assert!(client(Found::File).detected());
    }

    /// Two clients described on one file, or one described again, each have the servers under their
    /// own key, also while the file doesn't change.
    #[test]
    fn two_clients_on_one_file_see_their_own_servers() {
        let dir = Folder::new("one-file");
        let file = dir.join("settings.json");
        fs::write(&file, r#"{ "servers": { "one": {} }, "agents": { "two": {} } }"#).unwrap();
        for (key, server) in [("servers", "one"), ("agents", "two"), ("servers", "one")] {
            let described = CustomClient { file: file.to_string_lossy().into_owned(), key: key.to_string(), ..Default::default() };
            let servers = custom("one-file", &described).registered().unwrap();
            assert_eq!(servers.keys().collect::<Vec<_>>(), [server], "{key}");
        }
    }

    /// A format written by hand in the settings that the hub doesn't know isn't taken for JSON.
    #[test]
    fn a_client_in_an_unknown_format_is_left_alone() {
        let dir = Folder::new("unknown-format");
        let file = dir.join("settings.yaml");
        fs::write(&file, "{}").unwrap();
        let described = |format: &str| CustomClient { file: file.to_string_lossy().into_owned(), format: format.to_string(), ..Default::default() };
        let client = custom("mine", &described("yaml"));
        let why = "`yaml` is not a format the hub knows (json, jsonc or toml): describe mine again with `crafthub clients add`.";
        assert_eq!((client.registered(), client.problem().as_deref(), client.register(&["figcraft"])), (None, Some(why), Err(why.to_string())));
        assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
        assert!(custom("mine", &described("JSON")).registered().is_some_and(|servers| servers.is_empty()));
    }
}
