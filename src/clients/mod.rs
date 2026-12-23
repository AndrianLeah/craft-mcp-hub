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
use crate::{files, paths, sync, timefmt};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

mod backup;
mod claude_code;
mod formats;
mod locations;
mod snapshot;
mod table;
pub use claude_code::{claude_found, NO_CLAUDE};
pub use formats::Format;
use formats::{command_and_args, Bridge, Servers, Shape};
pub use snapshot::{Snapshot, Summary};
use table::BUILT_IN;
pub use table::CLAUDE_CODE;

/// What a client's settings say about one of our app names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Registration {
    Missing,
    /// Registered to launch this hub's bridge.
    Ours,
    /// Registered by something else; the text describes it.
    Other(String),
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

/// The client a session comes from, by the name it gave as it connected (MCP's `clientInfo`, as
/// in "claude-code 2.1.4" or "claude-ai 0.1.0"): the id of a client the hub knows, or `None`.
/// The names are the clients' own; words that could be another's are tried after it.
pub fn identify(client_info: &str) -> Option<&'static str> {
    const NAMES: &[(&str, &str)] = &[
        ("claude-code", CLAUDE_CODE),
        ("claude code", CLAUDE_CODE),
        // The Claude desktop app's agent sessions: "local-agent-mode-<server>".
        ("local-agent-mode", "claude-desktop"),
        // Cursor calls itself "cursor-vscode": before VS Code.
        ("cursor", "cursor"),
        // Claude Desktop is "claude-ai".
        ("claude", "claude-desktop"),
        ("codex", "codex"),
        ("visual studio code", "vscode"),
        ("vscode", "vscode"),
        ("copilot", "copilot-cli"),
        ("gemini", "gemini-cli"),
        ("windsurf", "devin"),
        ("devin", "devin"),
        ("antigravity", "antigravity"),
        ("kiro", "kiro"),
        ("lm studio", "lm-studio"),
        ("lm-studio", "lm-studio"),
        ("lmstudio", "lm-studio"),
        ("zed", "zed"),
    ];
    let name = client_info.to_lowercase();
    NAMES.iter().find(|(word, _)| name.contains(word)).map(|(_, id)| *id)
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

/// An entry of a hub that has since moved (reinstalled elsewhere, or a copy that is gone): its
/// program is called `crafthub` and it connects to the app.
fn hub_entry_elsewhere(server: &Value, app: &str) -> bool {
    let (command, args) = command_and_args(server);
    // The program's name, after the last separator of either kind: a path is split the same way
    // whatever system reads it (a backslash is no separator to `Path` on macOS and Linux).
    let name = command.rsplit(['/', '\\']).next().unwrap_or(command).to_ascii_lowercase();
    matches!(name.as_str(), "crafthub" | "crafthub.exe") && args == ["connect", app]
}

/// Whether a client had these servers before the hub was in it: none is the hub's.
fn from_before(servers: &Servers) -> bool {
    !servers.iter().any(|(app, server)| hub_entry_elsewhere(server, app))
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
    let what = if command.is_empty() { server.get("url").and_then(Value::as_str).unwrap_or("another server") } else { command };
    let name = Path::new(what).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| what.to_string());
    Registration::Other(name)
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
    /// names: one change to its settings, whatever the number of apps.
    pub fn register(&self, apps: &[&str]) -> Result<(), String> {
        let servers = self.registered().unwrap_or_default();
        let missing: Vec<&str> = apps.iter().copied().filter(|app| registration(&servers, app) != Registration::Ours).collect();
        if missing.is_empty() {
            return Ok(());
        }
        let command = paths::hub_exe().to_string_lossy().into_owned();
        match &self.kind {
            Kind::ClaudeCode => one_by_one(&missing, |app| claude_code::register(self, &Bridge { app, command: &command })),
            Kind::File { format, key, shape } => self.edit(&missing, |text, app| format.set(text, key, &Bridge { app, command: &command }, *shape)),
            Kind::Unknown(_) => Err(self.problem().unwrap_or_default()),
        }
    }

    /// Removes the apps from the client, those this hub registered there, in one change to its
    /// settings. Someone else's server under the same name is left alone.
    pub fn unregister(&self, apps: &[&str]) -> Result<(), String> {
        let Some(servers) = self.registered() else {
            let entries = if let [app] = apps { format!("the {app} entry") } else { "the hub's entries".to_string() };
            return Err(format!("could not read {}: {entries} may still be in it", self.settings_file().display()));
        };
        // The hub's own entry, also when it names the hub where it was before it moved.
        let ours = |app: &str| registration(&servers, app) == Registration::Ours || servers.get(app).is_some_and(|server| hub_entry_elsewhere(server, app));
        let ours: Vec<&str> = apps.iter().copied().filter(|app| ours(app)).collect();
        if ours.is_empty() {
            return Ok(());
        }
        match &self.kind {
            Kind::ClaudeCode => one_by_one(&ours, claude_code::remove),
            Kind::File { format, key, .. } => self.edit(&ours, |text, app| format.remove(text, key, app)),
            Kind::Unknown(_) => Ok(()),
        }
    }

    /// Changes the client's settings file, once for all the apps: reads it, makes `change` to its
    /// text for each app, keeps a copy of the old file, writes the new one.
    fn edit(&self, apps: &[&str], change: impl Fn(&str, &str) -> Result<String, String>) -> Result<(), String> {
        let file = self.settings_file();
        let existing = match fs::read_to_string(&file) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("could not read {}: {e}", file.display())),
        };
        let text = existing.clone().unwrap_or_default();
        let changed = apps
            .iter()
            .try_fold(text, |text, app| change(&text, app))
            .map_err(|why| format!("{} {why}, so it was left as it is. `crafthub snippet <app>` prints the server to add by hand.", file.display()))?;
        if existing.as_deref() == Some(changed.as_str()) {
            return Ok(());
        }
        if let Some(text) = &existing {
            self.back_up(&file, text)
                .map_err(|e| format!("could not keep a copy of {} in {} ({e}), so it was left as it is.", file.display(), paths::backup_dir().display()))?;
        }
        files::write_atomic(&file, changed.as_bytes()).map_err(|e| format!("could not write {}: {e}", file.display()))
    }

    /// Keeps a copy of the settings as they are, before they are changed.
    fn back_up(&self, file: &Path, text: &str) -> std::io::Result<()> {
        let dir = paths::backup_dir();
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        backup::keep(&dir, self.id, &timefmt::file_stamp(), &name, text)?;
        let servers_in = |copy: &str| self.written().and_then(|(format, key)| format.read(copy, key));
        backup::prune(&dir, self.id, &name, |copy| servers_in(copy).is_some_and(|servers| from_before(&servers)));
        Ok(())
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

/// Whether this hub has the app registered in any client it knows, enabled or not.
pub fn registered_anywhere(app: &str) -> bool {
    all().into_iter().any(|client| client.registration(app) == Some(Registration::Ours))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use serde_json::json;

    #[test]
    fn a_session_s_client_is_known_by_the_name_it_gives() {
        assert_eq!(identify("claude-code 2.1.4"), Some(CLAUDE_CODE));
        assert_eq!(identify("claude-ai 0.1.0"), Some("claude-desktop"));
        assert_eq!(identify("local-agent-mode-figcraft 1.0.0"), Some("claude-desktop"));
        assert_eq!(identify("codex-mcp-client 0.46.0"), Some("codex"));
        assert_eq!(identify("Visual Studio Code 1.105.0"), Some("vscode"));
        assert_eq!(identify("cursor-vscode 1.0.0"), Some("cursor"));
        assert_eq!(identify("gemini-cli-mcp-client 0.9"), Some("gemini-cli"));
        assert_eq!(identify("Zed 0.200"), Some("zed"));
        assert_eq!(identify("crafthub-check 1.0"), None);
        // Every id it gives is a client the hub knows.
        for name in ["claude-code", "claude-ai", "codex", "vscode", "cursor", "copilot", "gemini", "windsurf", "antigravity", "kiro", "lm studio", "zed"] {
            let id = identify(name).expect("known");
            assert!(get(id).is_some(), "{id}");
        }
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
    fn an_entry_of_the_hub_from_where_it_was_before_is_still_ours_to_remove() {
        let moved = json!({ "command": "C:\\Old place\\crafthub.exe", "args": ["connect", "figcraft"] });
        assert!(hub_entry_elsewhere(&moved, "figcraft"));
        assert!(hub_entry_elsewhere(&json!({ "command": "/opt/old/crafthub", "args": ["connect", "figcraft"] }), "figcraft"));
        // Not for another app, another program, or other arguments.
        assert!(!hub_entry_elsewhere(&moved, "vectorcraft"));
        assert!(!hub_entry_elsewhere(&json!({ "command": "/usr/local/bin/figcraft-cli", "args": ["connect", "figcraft"] }), "figcraft"));
        assert!(!hub_entry_elsewhere(&json!({ "command": "/opt/old/crafthub", "args": ["serve", "figcraft"] }), "figcraft"));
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
