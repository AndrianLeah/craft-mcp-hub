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
use crate::{files, paths, proc, sync, timefmt};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

mod backup;
mod formats;
mod locations;
use formats::*;
use locations::*;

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
    ClaudeCode,
    /// A JSON file with the servers in the object under `key`, each written as `entry` says.
    /// `comments`: the client reads comments and trailing commas in it (JSONC), so a file that has
    /// them is edited too, keeping them; otherwise such a file is left alone.
    Json {
        key: &'static str,
        entry: Entry,
        comments: bool,
    },
    /// A TOML file with one `[<key>.<name>]` table per server.
    Toml {
        key: &'static str,
    },
}

/// What a JSON client's entry for an app holds besides `command` and `args`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// Nothing else: the client tells a local server by its `command`.
    Plain,
    /// `"type": "stdio"`.
    Typed,
    /// `"type": "local"` and `"tools": ["*"]`, as GitHub Copilot CLI writes its own.
    Copilot,
}

impl Entry {
    fn server(self, command: &str, app: &str) -> Value {
        match self {
            Entry::Plain => json!({ "command": command, "args": ["connect", app] }),
            Entry::Typed => json!({ "type": "stdio", "command": command, "args": ["connect", app] }),
            Entry::Copilot => json!({ "type": "local", "command": command, "args": ["connect", app], "tools": ["*"] }),
        }
    }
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

pub const CLAUDE_CODE: &str = "claude-code";

/// The clients the hub knows by itself. Each one's settings file, the key of its servers, the
/// shape of an entry and whether it needs a restart come from the page cited next to it.
static BUILT_IN: [Client; 12] = [
    Client {
        id: CLAUDE_CODE,
        name: "Claude Code",
        kind: Kind::ClaudeCode,
        file: Location::Known(claude_config_file),
        found: Found::Folder,
        needs_restart: false,
    },
    Client {
        id: "claude-desktop",
        name: "Claude Desktop",
        kind: Kind::Json { key: "mcpServers", entry: Entry::Plain, comments: false },
        file: Location::Known(claude_desktop_file),
        found: Found::Folder,
        needs_restart: true,
    },
    Client {
        id: "cursor",
        name: "Cursor",
        kind: Kind::Json { key: "mcpServers", entry: Entry::Typed, comments: false },
        file: Location::Known(cursor_file),
        found: Found::Folder,
        needs_restart: false,
    },
    Client {
        id: "vscode",
        name: "VS Code",
        // VS Code reads mcp.json as JSON with comments (extensions/configuration-editing).
        kind: Kind::Json { key: "servers", entry: Entry::Typed, comments: true },
        file: Location::Known(vscode_file),
        found: Found::Folder,
        needs_restart: false,
    },
    Client {
        id: "codex",
        name: "Codex",
        kind: Kind::Toml { key: "mcp_servers" },
        file: Location::Known(codex_file),
        found: Found::Folder,
        needs_restart: true,
    },
    // Devin Desktop is the new name of Windsurf (https://docs.devin.ai/desktop/devin-desktop-faq),
    // and it reads the same user file as Devin CLI: https://docs.devin.ai/desktop/cascade/mcp and
    // https://docs.devin.ai/cli/extensibility/mcp/configuration.md (the Windows path). Neither says
    // whether a running app picks up a new server, so it is told to restart.
    Client {
        id: "devin",
        name: "Devin (Windsurf)",
        kind: Kind::Json { key: "mcpServers", entry: Entry::Plain, comments: false },
        file: Location::Known(devin_file),
        found: Found::Folder,
        needs_restart: true,
    },
    // https://geminicli.com/docs/reference/configuration and
    // https://github.com/google-gemini/gemini-cli/blob/main/docs/tools/mcp-server.md: servers are
    // found when the CLI starts. Antigravity uses ~/.gemini too, so only the file says Gemini CLI.
    Client {
        id: "gemini-cli",
        name: "Gemini CLI",
        // Gemini CLI strips comments from settings.json (packages/cli/src/config/settings.ts).
        kind: Kind::Json { key: "mcpServers", entry: Entry::Plain, comments: true },
        file: Location::Known(gemini_file),
        found: Found::File,
        needs_restart: false,
    },
    // https://antigravity.google/docs/mcp: one file for the IDE and the CLI, whose `/mcp` has to
    // reload it.
    Client {
        id: "antigravity",
        name: "Antigravity",
        kind: Kind::Json { key: "mcpServers", entry: Entry::Plain, comments: false },
        file: Location::Known(antigravity_file),
        found: Found::Folder,
        needs_restart: true,
    },
    // https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers, and
    // COPILOT_HOME from https://docs.github.com/en/copilot/how-tos/use-copilot-agents/use-copilot-cli
    Client {
        id: "copilot-cli",
        name: "GitHub Copilot CLI",
        kind: Kind::Json { key: "mcpServers", entry: Entry::Copilot, comments: false },
        file: Location::Known(copilot_file),
        found: Found::Folder,
        needs_restart: false,
    },
    // https://kiro.dev/docs/mcp/configuration: "Changes to MCP configuration apply automatically
    // when you save the file."
    Client {
        id: "kiro",
        name: "Kiro",
        kind: Kind::Json { key: "mcpServers", entry: Entry::Plain, comments: false },
        file: Location::Known(kiro_file),
        found: Found::Folder,
        needs_restart: false,
    },
    // https://lmstudio.ai/docs/app/mcp ("follows Cursor's mcp.json notation"); where the file is
    // and that it is loaded when saved: https://lmstudio.ai/blog/lmstudio-v0.3.17
    Client {
        id: "lm-studio",
        name: "LM Studio",
        kind: Kind::Json { key: "mcpServers", entry: Entry::Plain, comments: false },
        file: Location::Known(lm_studio_file),
        found: Found::Folder,
        needs_restart: false,
    },
    // https://zed.dev/docs/ai/mcp: `context_servers` in the settings file, which Zed starts with
    // comments (assets/settings/initial_user_settings.json in its repository).
    Client {
        id: "zed",
        name: "Zed",
        kind: Kind::Json { key: "context_servers", entry: Entry::Plain, comments: true },
        file: Location::Known(zed_file),
        found: Found::Folder,
        needs_restart: false,
    },
];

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
    let key = |default: &str| keep(if described.key.is_empty() { default } else { &described.key });
    let kind = if described.format == "toml" {
        Kind::Toml { key: key("mcp_servers") }
    } else {
        Kind::Json { key: key("mcpServers"), entry: if described.typed { Entry::Typed } else { Entry::Plain }, comments: false }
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

/// What a client must be given to reach the app, in the common `mcpServers` shape.
pub fn entry(app: &str) -> Value {
    json!({ "type": "stdio", "command": paths::hub_exe().to_string_lossy(), "args": ["connect", app], "env": {} })
}

/// An entry's program and its arguments; empty when it has none.
fn command_and_args(server: &Value) -> (&str, Vec<&str>) {
    let command = server.get("command").and_then(Value::as_str).unwrap_or("");
    let args = server.get("args").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    (command, args)
}

/// An entry of a hub that has since moved (reinstalled elsewhere, or a copy that is gone): its
/// program is called `crafthub` and it connects to the app.
fn hub_entry_elsewhere(server: &Value, app: &str) -> bool {
    let (command, args) = command_and_args(server);
    // The program's name, after the last separator of either kind: a path is split the same way
    // whatever system reads it (a backslash is no separator to `Path` on macOS and Linux).
    let name = command.rsplit(['/', '\\']).next().unwrap_or(command).to_ascii_lowercase();
    matches!(name.as_str(), "crafthub" | "crafthub.exe") && args == ["connect", app]
}

pub fn registration(servers: &Map<String, Value>, app: &str) -> Registration {
    registration_for(servers, app, &paths::hub_exe())
}

fn registration_for(servers: &Map<String, Value>, app: &str, hub: &Path) -> Registration {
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
            (Kind::ClaudeCode, _) => self.settings_file().exists() || find_claude().is_some(),
            (_, Found::File) => self.settings_file().is_file(),
            (_, Found::Folder) => self.settings_file().parent().is_some_and(Path::is_dir),
        }
    }

    /// The servers registered in the client, by name, each with its `command` and `args`.
    /// `None` when the settings can't be read right now; an empty map when there are none.
    pub fn registered(&self) -> Option<Map<String, Value>> {
        // The panel asks every couple of seconds: a file is parsed again only when it has changed.
        type Cached = HashMap<PathBuf, (paths::FileStamp, Map<String, Value>)>;
        static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

        let file = self.settings_file();
        let Some(stamp) = paths::file_stamp(&file) else { return (!file.exists()).then(Map::new) };
        let mut cache = sync::lock(&CACHE);
        let cache = cache.get_or_insert_with(HashMap::new);
        if let Some((cached_stamp, servers)) = cache.get(&file) {
            if *cached_stamp == stamp {
                return Some(servers.clone());
            }
        }
        let text = fs::read_to_string(&file).ok()?;
        let servers = self.servers_in(&text)?;
        cache.insert(file, (stamp, servers.clone()));
        Some(servers)
    }

    /// The servers in the text of its settings; `None` when it can't be parsed.
    fn servers_in(&self, text: &str) -> Option<Map<String, Value>> {
        match self.kind {
            Kind::ClaudeCode => json_servers(text, "mcpServers"),
            Kind::Json { key, comments: false, .. } => json_servers(text, key),
            Kind::Json { key, comments: true, .. } => jsonc_servers(text, key),
            Kind::Toml { key } => toml_servers(text, key),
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
        self.edit_each(&missing, register_in_claude_code, |text, app| match self.kind {
            Kind::ClaudeCode => Ok(text.to_string()),
            Kind::Json { key, entry, comments: false } => add_to_json(text, key, app, &command, entry),
            Kind::Json { key, entry, comments: true } => add_to_jsonc(text, key, app, &command, entry),
            Kind::Toml { key } => add_to_toml(text, key, app, &command),
        })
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
        self.edit_each(&ours, remove_from_claude_code, |text, app| match self.kind {
            Kind::ClaudeCode => Ok(text.to_string()),
            Kind::Json { key, comments: false, .. } => remove_from_json(text, key, app),
            Kind::Json { key, comments: true, .. } => remove_from_jsonc(text, key, app),
            Kind::Toml { key } => remove_from_toml(text, key, app),
        })
    }

    /// Makes the same change for each app: through its own program for Claude Code (`by_program`,
    /// app by app), in one edit of the settings file for the others.
    fn edit_each(
        &self,
        apps: &[&str],
        by_program: impl Fn(&str) -> Result<(), String>,
        change: impl Fn(&str, &str) -> Result<String, String>,
    ) -> Result<(), String> {
        if !matches!(self.kind, Kind::ClaudeCode) {
            return self.edit(|text| apps.iter().try_fold(text.to_string(), |text, app| change(&text, app)));
        }
        let failures: Vec<String> =
            apps.iter().filter_map(|app| by_program(app).err().map(|why| if apps.len() == 1 { why } else { format!("{app}: {why}") })).collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }

    /// Changes the client's settings file: reads it, applies `change` to its text, keeps a copy
    /// of the old file, writes the new one.
    fn edit(&self, change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
        let file = self.settings_file();
        let existing = match fs::read_to_string(&file) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("could not read {}: {e}", file.display())),
        };
        let changed = change(existing.as_deref().unwrap_or(""))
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
        backup::prune(&dir, self.id, |copy| self.servers_in(copy).is_some_and(|servers| !servers.iter().any(|(app, server)| hub_entry_elsewhere(server, app))));
        Ok(())
    }
}

// ---------------------------------------------------------------- Claude Code

/// Why an app can't be registered with Claude Code, which the hub registers apps with through its
/// `claude` program, and what to do.
pub const NO_CLAUDE: &str = "Claude Code's `claude` program was not found on this computer, and the hub registers apps with Claude Code through it: set CRAFTHUB_CLAUDE to the program's path";

/// Whether the hub can register apps with Claude Code: its `claude` program is found.
pub fn claude_found() -> bool {
    find_claude().is_some()
}

fn claude(args: &[&str]) -> Result<proc::Output, String> {
    let program = find_claude().ok_or(NO_CLAUDE)?;
    Ok(proc::run(&program, args))
}

fn register_in_claude_code(app: &str) -> Result<(), String> {
    let client = get(CLAUDE_CODE).expect("Claude Code is a known client");
    match client.registered().as_ref().map(|servers| servers.get(app)) {
        Some(None) => {}
        Some(Some(existing)) => {
            // Someone else's server under this name: kept in the backup folder, then replaced.
            let dir = paths::backup_dir();
            let copy = serde_json::to_string_pretty(&json!({ app: existing })).unwrap_or_default();
            backup::keep(&dir, CLAUDE_CODE, &timefmt::file_stamp(), &format!("{app}.json"), &copy)
                .map_err(|e| format!("could not keep a copy of Claude Code's {app} server in {} ({e}), so it was left as it is.", dir.display()))?;
            claude(&["mcp", "remove", "-s", "user", app])?;
        }
        // The settings couldn't be read: remove blindly, a failure just means there was nothing.
        None => {
            claude(&["mcp", "remove", "-s", "user", app])?;
        }
    }
    let added = claude(&["mcp", "add-json", "-s", "user", app, &entry(app).to_string()])?;
    if added.ok {
        Ok(())
    } else {
        Err(format!("Claude Code did not accept the server: {}", added.text))
    }
}

fn remove_from_claude_code(app: &str) -> Result<(), String> {
    let removed = claude(&["mcp", "remove", "-s", "user", app])?;
    if removed.ok {
        Ok(())
    } else {
        Err(format!("Claude Code could not remove the server: {}", removed.text))
    }
}

// ---------------------------------------------------------------- all enabled clients at once

/// What the enabled clients have registered, read once for a whole list of apps.
pub struct Snapshot {
    entries: Vec<(&'static Client, Option<Map<String, Value>>)>,
}

#[cfg(test)]
impl Snapshot {
    /// The servers these clients have, as their settings files would give them.
    pub fn of_servers(entries: Vec<(&'static Client, Map<String, Value>)>) -> Snapshot {
        Snapshot { entries: entries.into_iter().map(|(client, servers)| (client, Some(servers))).collect() }
    }
}

/// Where one app stands in the enabled clients.
#[derive(Default)]
pub struct Summary {
    /// Clients where this hub's bridge is registered.
    pub ours: Vec<&'static Client>,
    pub missing: Vec<&'static Client>,
    /// Clients where something else is registered under the app's name, with what.
    pub other: Vec<(&'static Client, String)>,
}

impl Snapshot {
    pub fn take(config: &Config) -> Snapshot {
        Snapshot { entries: enabled(config).into_iter().map(|client| (client, client.registered())).collect() }
    }

    pub fn clients(&self) -> impl Iterator<Item = &'static Client> + '_ {
        self.entries.iter().map(|(client, _)| *client)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether clients are enabled but none of their settings could be read just now.
    pub fn unreadable(&self) -> bool {
        !self.entries.is_empty() && self.entries.iter().all(|(_, servers)| servers.is_none())
    }

    /// The clients whose settings couldn't be read just now.
    pub fn unread(&self) -> impl Iterator<Item = &'static Client> + '_ {
        self.entries.iter().filter(|(_, servers)| servers.is_none()).map(|(client, _)| *client)
    }

    pub fn of(&self, app: &str) -> Summary {
        let mut summary = Summary::default();
        for (client, servers) in &self.entries {
            // A client whose settings can't be read right now is left out rather than guessed at.
            match servers.as_ref().map(|servers| registration(servers, app)) {
                Some(Registration::Ours) => summary.ours.push(*client),
                Some(Registration::Missing) => summary.missing.push(*client),
                Some(Registration::Other(what)) => summary.other.push((*client, what)),
                None => {}
            }
        }
        summary
    }
}

/// The servers for these apps as text to paste into a client's settings by hand: `json` (an
/// `mcpServers` object) or `toml` (`[mcp_servers.<app>]` tables).
pub fn snippet(apps: &[String], format: &str) -> Result<String, String> {
    let command = paths::hub_exe().to_string_lossy().into_owned();
    let mut text = String::new();
    for app in apps {
        text = match format {
            "json" => add_to_json(&text, "mcpServers", app, &command, Entry::Typed)?,
            "toml" => add_to_toml(&text, "mcp_servers", app, &command)?,
            other => return Err(format!("`{other}` is not a format the hub writes: use json or toml.")),
        };
    }
    Ok(text)
}

/// Whether this hub has the app registered in any client it knows, enabled or not.
pub fn registered_anywhere(app: &str) -> bool {
    all().into_iter().any(|client| client.registration(app) == Some(Registration::Ours))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_json_file_keeps_everything_else_as_it_was() {
        // Another server with numbers, accents and nested objects; settings beside the servers,
        // in an order of their own; Windows line endings and a last newline.
        let text = [
            r#"{"#,
            r#"  "zeta": 1,"#,
            r#"  "mcpServers": {"#,
            r#"    "other": {"#,
            r#"      "command": "C:\\Programmi\\caffè.exe","#,
            r#"      "args": ["--port", "8080"],"#,
            r#"      "env": { "TIMEOUT": 30, "RATIO": 0.75, "BIG": 9007199254740993 },"#,
            r#"      "disabled": false"#,
            r#"    }"#,
            r#"  },"#,
            r#"  "alpha": { "nested": [1, 2, 3] }"#,
            r#"}"#,
            "",
        ]
        .join("\r\n");
        let before: Value = serde_json::from_str(&text).unwrap();
        let added = add_to_json(&text, "mcpServers", "fake", r"C:\hub\crafthub.exe", Entry::Plain).unwrap();
        let back: Value = serde_json::from_str(&added).unwrap();
        assert_eq!(back["mcpServers"]["other"], before["mcpServers"]["other"], "the other server is untouched");
        assert_eq!(back["mcpServers"]["other"]["command"], r"C:\Programmi\caffè.exe");
        assert_eq!(back["mcpServers"]["other"]["env"]["BIG"].as_u64(), Some(9_007_199_254_740_993), "a large number keeps every digit");
        assert_eq!(back["alpha"], before["alpha"]);
        let keys: Vec<&String> = back.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["zeta", "mcpServers", "alpha"], "the keys stay in their order");
        assert!(!added.replace("\r\n", "").contains('\n'), "Windows line endings throughout");
        assert!(added.ends_with("\r\n"), "and the last newline kept");
        // Taken out again: the same settings as before.
        let removed = remove_from_json(&added, "mcpServers", "fake").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&removed).unwrap(), before);
    }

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
    fn adds_to_json_keeping_the_rest_as_it_was() {
        let before = "{\n\t\"inputs\": [],\n\t\"servers\": {\n\t\t\"other\": {\n\t\t\t\"command\": \"npx\"\n\t\t}\n\t}\n}\n";
        let after = add_to_json(before, "servers", "figcraft", HUB, Entry::Typed).unwrap();
        let root: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(root["servers"]["figcraft"], json!({ "type": "stdio", "command": HUB, "args": ["connect", "figcraft"] }));
        assert_eq!(root["servers"]["other"]["command"], "npx");
        // Key order, tab indentation and the final newline are the file's own.
        assert!(after.find("\"inputs\"").unwrap() < after.find("\"servers\"").unwrap());
        assert!(after.contains("\n\t\t\"figcraft\": {\n\t\t\t\"type\": \"stdio\""));
        assert!(after.ends_with("}\n"));
        // Taking it out again gives back the file as it was.
        assert_eq!(remove_from_json(&after, "servers", "figcraft").unwrap(), before);
    }

    #[test]
    fn starts_a_json_file_that_does_not_exist() {
        let after = add_to_json("", "mcpServers", "lightcraft", HUB, Entry::Plain).unwrap();
        let servers = json_servers(&after, "mcpServers").unwrap();
        assert_eq!(registration_for(&servers, "lightcraft", Path::new(HUB)), Registration::Ours);
        assert_eq!(servers["lightcraft"].get("type"), None);
    }

    #[test]
    fn keeps_windows_line_endings() {
        let before = "{\r\n  \"mcpServers\": {}\r\n}\r\n";
        let after = add_to_json(before, "mcpServers", "figcraft", HUB, Entry::Typed).unwrap();
        assert!(after.contains("\r\n") && !after.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn refuses_json_it_cannot_parse() {
        let with_comment = "{\n  // my servers\n  \"mcpServers\": {}\n}\n";
        assert!(add_to_json(with_comment, "mcpServers", "figcraft", HUB, Entry::Typed).is_err());
        assert!(add_to_json("[]", "mcpServers", "figcraft", HUB, Entry::Typed).is_err());
        assert!(json_servers(with_comment, "mcpServers").is_none());
    }

    #[test]
    fn adds_to_codex_keeping_comments() {
        let before = "# my settings\nmodel = \"gpt\"  # the model\n\n[windows]\nsandbox = \"x\"\n";
        let after = add_to_toml(before, "mcp_servers", "photocraft", "C:\\hub\\crafthub.exe").unwrap();
        assert!(after.starts_with(before));
        assert!(after.contains("[mcp_servers.photocraft]"));
        assert!(!after.contains("[mcp_servers]\n"));
        let servers = toml_servers(&after, "mcp_servers").unwrap();
        assert_eq!(registration_for(&servers, "photocraft", Path::new("C:\\hub\\crafthub.exe")), Registration::Ours);
        assert_eq!(remove_from_toml(&after, "mcp_servers", "photocraft").unwrap(), before);
    }

    #[test]
    fn tells_our_server_from_someone_elses() {
        let servers = json_servers(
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
    fn a_toml_file_with_a_byte_order_mark_is_read_and_edited() {
        let text = "\u{feff}model = \"o3\"\n";
        assert!(toml_servers(text, "mcp_servers").is_some_and(|servers| servers.is_empty()));
        let edited = add_to_toml(text, "mcp_servers", "figcraft", HUB).unwrap();
        assert!(edited.contains("[mcp_servers.figcraft]") && edited.contains("model = \"o3\""), "{edited}");
    }

    fn json_shape(id: &str) -> (&'static str, Entry, bool) {
        match BUILT_IN.iter().find(|client| client.id == id).map(|client| &client.kind) {
            Some(Kind::Json { key, entry, comments }) => (key, *entry, *comments),
            _ => panic!("{id} is not a built-in JSON client"),
        }
    }

    #[test]
    fn each_client_gets_the_entry_its_docs_show() {
        assert_eq!(json_shape("claude-desktop"), ("mcpServers", Entry::Plain, false));
        assert_eq!(json_shape("cursor"), ("mcpServers", Entry::Typed, false));
        // VS Code and Gemini CLI read their files with comments, and keep them.
        assert_eq!(json_shape("vscode"), ("servers", Entry::Typed, true));
        assert_eq!(json_shape("devin"), ("mcpServers", Entry::Plain, false));
        assert_eq!(json_shape("gemini-cli"), ("mcpServers", Entry::Plain, true));
        assert_eq!(json_shape("antigravity"), ("mcpServers", Entry::Plain, false));
        assert_eq!(json_shape("copilot-cli"), ("mcpServers", Entry::Copilot, false));
        assert_eq!(json_shape("kiro"), ("mcpServers", Entry::Plain, false));
        assert_eq!(json_shape("lm-studio"), ("mcpServers", Entry::Plain, false));
        assert_eq!(json_shape("zed"), ("context_servers", Entry::Plain, true));

        assert_eq!(Entry::Plain.server(HUB, "figcraft"), json!({ "command": HUB, "args": ["connect", "figcraft"] }));
        assert_eq!(Entry::Typed.server(HUB, "figcraft"), json!({ "type": "stdio", "command": HUB, "args": ["connect", "figcraft"] }));
        assert_eq!(Entry::Copilot.server(HUB, "figcraft"), json!({ "type": "local", "command": HUB, "args": ["connect", "figcraft"], "tools": ["*"] }));
    }

    #[test]
    fn built_in_clients_have_distinct_ids_and_files() {
        let ids: std::collections::HashSet<&str> = BUILT_IN.iter().map(|client| client.id).collect();
        assert_eq!(ids.len(), BUILT_IN.len());
        assert!(BUILT_IN.iter().all(|client| crate::hub::valid_id(client.id)));
        let files: std::collections::HashSet<PathBuf> = BUILT_IN.iter().map(Client::settings_file).collect();
        assert_eq!(files.len(), BUILT_IN.len());
    }

    /// Registers an app in `before` as the built-in client `id` would, checks that every server
    /// already there is kept as it was, and that taking the app out gives back the file as it was.
    fn register_in(id: &str, before: &str) -> String {
        let (key, entry, comments) = json_shape(id);
        let read = |text: &str| if comments { jsonc_servers(text, key) } else { json_servers(text, key) }.expect("the file reads");
        let after = if comments { add_to_jsonc(before, key, "figcraft", HUB, entry) } else { add_to_json(before, key, "figcraft", HUB, entry) }.unwrap();
        let (old, new) = (read(before), read(&after));
        assert!(!old.is_empty());
        for (name, server) in &old {
            assert_eq!(new.get(name), Some(server), "{id}: {name} changed");
        }
        assert_eq!(new["figcraft"], entry.server(HUB, "figcraft"));
        assert_eq!(registration_for(&new, "figcraft", Path::new(HUB)), Registration::Ours);
        let back = if comments { remove_from_jsonc(&after, key, "figcraft") } else { remove_from_json(&after, key, "figcraft") }.unwrap();
        assert_eq!(back, before, "{id}: taking the app out again");
        after
    }

    #[test]
    fn gemini_cli_keeps_its_other_settings() {
        let before = r#"{
  "security": {
    "auth": {
      "selectedType": "oauth-personal"
    }
  },
  "mcpServers": {
    "github": {
      "command": "npx",
      "args": [
        "-y",
        "@modelcontextprotocol/server-github"
      ],
      "env": {
        "GITHUB_TOKEN": "$GITHUB_TOKEN"
      },
      "trust": false
    }
  },
  "ui": {
    "theme": "GitHub"
  }
}
"#;
        let after = register_in("gemini-cli", before);
        assert!(after.find("\"security\"").unwrap() < after.find("\"mcpServers\"").unwrap());
        assert!(after.find("\"mcpServers\"").unwrap() < after.find("\"ui\"").unwrap());
    }

    #[test]
    fn copilot_cli_gets_a_local_server_with_all_its_tools() {
        let before = r#"{
  "mcpServers": {
    "playwright": {
      "type": "local",
      "command": "npx",
      "args": [
        "@playwright/mcp@latest"
      ],
      "env": {},
      "tools": [
        "*"
      ]
    }
  }
}
"#;
        let after = register_in("copilot-cli", before);
        assert!(after.contains("\"figcraft\": {\n      \"type\": \"local\""));
    }

    #[test]
    fn other_clients_keep_their_servers_and_remote_ones() {
        // A remote server, as LM Studio's docs show one.
        let remote = r#"{
  "mcpServers": {
    "hf-mcp-server": {
      "url": "https://huggingface.co/mcp",
      "headers": {
        "Authorization": "Bearer <YOUR_HF_TOKEN>"
      }
    }
  }
}
"#;
        // A local one with the fields Kiro, Devin and Antigravity add to theirs.
        let local = "{\n\t\"mcpServers\": {\n\t\t\"fetch\": {\n\t\t\t\"command\": \"uvx\",\n\t\t\t\"args\": [\n\t\t\t\t\"mcp-server-fetch\"\n\t\t\t],\n\t\t\t\"disabled\": false,\n\t\t\t\"autoApprove\": []\n\t\t}\n\t}\n}\n";
        for id in ["lm-studio", "kiro", "devin", "antigravity"] {
            register_in(id, remote);
            let after = register_in(id, local);
            assert!(after.contains("\n\t\t\"figcraft\": {\n\t\t\t\"command\""), "{id} keeps the tabs");
        }
    }

    const ZED_SETTINGS: &str = r#"// Zed settings
//
// For information on how to configure Zed, see the Zed
// documentation: https://zed.dev/docs/configuring-zed
{
  "ui_font_size": 16,
  "theme": {
    "mode": "system",
    "dark": "One Dark" // the one I like
  },
  /* my servers */
  "context_servers": {
    "github": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-github"],
      "env": {},
    },
  },
}
"#;

    #[test]
    fn zed_keeps_its_comments_and_layout() {
        let after = register_in("zed", ZED_SETTINGS);
        for kept in ["// Zed settings\n", "// the one I like", "/* my servers */", "\"args\": [\"-y\", \"@modelcontextprotocol/server-github\"],"] {
            assert!(after.contains(kept), "{kept:?} was lost:\n{after}");
        }
        // Only the new entry is new: the file before it is word for word the same.
        let start = ZED_SETTINGS.find("    },\n  },\n}").unwrap();
        assert!(after.starts_with(&ZED_SETTINGS[..start]));
        assert!(after.ends_with("}\n"));
        // Registering again changes nothing.
        let (key, entry, _) = json_shape("zed");
        assert_eq!(add_to_jsonc(&after, key, "figcraft", HUB, entry).unwrap(), after);
    }

    #[test]
    fn zed_settings_without_servers_get_some() {
        let before = "// Zed settings\r\n{\r\n  \"vim_mode\": true\r\n}\r\n";
        let after = add_to_jsonc(before, "context_servers", "figcraft", HUB, Entry::Plain).unwrap();
        assert!(after.starts_with("// Zed settings\r\n{\r\n  \"vim_mode\": true,\r\n  \"context_servers\": {"));
        assert!(!after.replace("\r\n", "").contains('\n'), "the file's line endings are kept");
        let servers = jsonc_servers(&after, "context_servers").unwrap();
        assert_eq!(registration_for(&servers, "figcraft", Path::new(HUB)), Registration::Ours);
        // A file that isn't there yet.
        let new = add_to_jsonc("", "context_servers", "figcraft", HUB, Entry::Plain).unwrap();
        assert_eq!(registration_for(&jsonc_servers(&new, "context_servers").unwrap(), "figcraft", Path::new(HUB)), Registration::Ours);
        assert!(jsonc_servers("", "context_servers").unwrap().is_empty());
    }

    #[test]
    fn zed_settings_it_cannot_read_are_left_alone() {
        for text in ["{ 'theme': 'One Dark' }", "[]", "{ \"context_servers\": [] }", "{ \"ui_font_size\": 16"] {
            assert!(add_to_jsonc(text, "context_servers", "figcraft", HUB, Entry::Plain).is_err(), "{text}");
        }
        assert!(jsonc_servers("{ 'theme': 'One Dark' }", "context_servers").is_none());
    }

    #[test]
    fn a_client_is_found_by_its_folder_or_by_its_file() {
        let dir = std::env::temp_dir().join(format!("crafthub-found-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let client = |found| Client {
            id: "test",
            name: "Test",
            kind: Kind::Json { key: "mcpServers", entry: Entry::Plain, comments: false },
            file: Location::At(file.clone()),
            found,
            needs_restart: false,
        };
        assert!(client(Found::Folder).detected());
        assert!(!client(Found::File).detected());
        fs::write(&file, "{}").unwrap();
        assert!(client(Found::File).detected());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_claude_in_the_vs_code_extension_newest_first() {
        let home = std::env::temp_dir().join(format!("crafthub-claude-ext-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let name = paths::exe_name("claude");
        assert_eq!(claude_in_editor_extensions(&home, &name), None);
        let place = |editor: &str, folder: &str, age_secs: u64| {
            let dir = home.join(editor).join("extensions").join(folder).join("resources").join("native-binary");
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join(&name);
            fs::write(&file, "").unwrap();
            let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age_secs);
            fs::File::options().write(true).open(&file).unwrap().set_modified(when).unwrap();
            file
        };
        place(".vscode", "anthropic.claude-code-2.1.300-win32-x64", 300);
        let newest = place(".vscode", "anthropic.claude-code-2.1.348-win32-x64", 100);
        // Another publisher's extension, and an update still unpacking, are passed over.
        place(".vscode", "someone.claude-code-helper-1.0.0", 10);
        fs::create_dir_all(home.join(".vscode").join("extensions").join("anthropic.claude-code-2.1.349-win32-x64")).unwrap();
        assert_eq!(claude_in_editor_extensions(&home, &name), Some(newest));
        // The editors built on VS Code keep their extensions in a folder of their own.
        let cursor = place(".cursor", "anthropic.claude-code-2.1.350-win32-x64", 50);
        assert_eq!(claude_in_editor_extensions(&home, &name), Some(cursor));
        let _ = fs::remove_dir_all(&home);
    }
}
