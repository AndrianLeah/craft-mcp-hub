//! The kinds of settings files the clients keep: JSON, JSON with comments (VS Code, Gemini CLI, Zed)
//! and TOML (Codex). A change touches only the hub's own entries, and keeps the rest as it was.

use super::Unfit;
use crate::files::{self, with_line_endings_of};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::fmt;

/// The servers of a client, by name.
pub type Servers = Map<String, Value>;

/// How a settings file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, clap::ValueEnum)]
pub enum Format {
    /// Plain JSON; a file with comments in it is left alone
    Json,
    /// JSON with comments, which the client reads and the hub keeps
    Jsonc,
    /// TOML, with a table for each server
    Toml,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Format::Json => "json",
            Format::Jsonc => "jsonc",
            Format::Toml => "toml",
        })
    }
}

impl Format {
    /// The format called this in the hub's settings.
    pub fn named(name: &str) -> Option<Format> {
        [Format::Json, Format::Jsonc, Format::Toml].into_iter().find(|format| format.to_string().eq_ignore_ascii_case(name))
    }
}

/// What a client's entry for an app holds besides `command` and `args`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    /// Nothing else: the client tells a local server by its `command`.
    Plain,
    /// `"type": "stdio"`.
    Typed,
    /// `"type": "local"` and `"tools": ["*"]`, as GitHub Copilot CLI writes its own.
    Copilot,
    /// `"type": "stdio"` and an empty `env`, as Claude Code writes its own.
    ClaudeCode,
}

/// The server the hub registers for an app: its bridge, `crafthub connect <app>`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bridge<'a> {
    pub app: &'a str,
    /// The hub's program.
    pub command: &'a str,
}

impl Bridge<'_> {
    pub(super) fn args(&self) -> [&str; 2] {
        ["connect", self.app]
    }

    pub(super) fn entry(&self, shape: Shape) -> Value {
        let (command, args) = (self.command, self.args());
        match shape {
            Shape::Plain => json!({ "command": command, "args": args }),
            Shape::Typed => json!({ "type": "stdio", "command": command, "args": args }),
            Shape::Copilot => json!({ "type": "local", "command": command, "args": args, "tools": ["*"] }),
            Shape::ClaudeCode => json!({ "type": "stdio", "command": command, "args": args, "env": {} }),
        }
    }

    /// Whether this is what an entry runs.
    pub(super) fn is_in(&self, server: &Value) -> bool {
        command_and_args(server) == (self.command, self.args().to_vec())
    }
}

/// An entry's program and its arguments; empty when it has none.
pub(super) fn command_and_args(server: &Value) -> (&str, Vec<&str>) {
    let command = server.get("command").and_then(Value::as_str).unwrap_or("");
    let args = server.get("args").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    (command, args)
}

/// Whether an entry is the app's bridge, of this hub or of one elsewhere (it was reinstalled in
/// another place, or that copy is gone): its program is called `crafthub` and it connects to the app.
pub(super) fn is_bridge(server: &Value, app: &str) -> bool {
    let (command, args) = command_and_args(server);
    // The program's name, after the last separator of either kind: a path is split the same way
    // whatever system reads it (a backslash is no separator to `Path` on macOS and Linux).
    let name = command.rsplit(['/', '\\']).next().unwrap_or(command).to_ascii_lowercase();
    matches!(name.as_str(), "crafthub" | "crafthub.exe") && args == ["connect", app]
}

/// The app's bridge from elsewhere, made to start the program that `entry` starts. What the person added
/// to it (a time limit, a tool allowed) stays, and so does how it is written.
pub(super) fn updated(bridge: &Value, entry: &Value) -> Value {
    let mut fields = bridge.as_object().cloned().unwrap_or_default();
    for (name, value) in entry.as_object().into_iter().flatten() {
        if name == "command" || !fields.contains_key(name) {
            fields.insert(name.clone(), value.clone());
        }
    }
    Value::Object(fields)
}

impl Format {
    /// The key the servers are under, unless the client says otherwise.
    pub(super) fn usual_key(self) -> &'static str {
        match self {
            Format::Json | Format::Jsonc => "mcpServers",
            Format::Toml => "mcp_servers",
        }
    }

    /// The servers under `key` in a file's text, each with its `command` and `args`; `None` when it
    /// can't be parsed.
    pub(super) fn read(self, text: &str, key: &str) -> Option<Servers> {
        let text = files::without_bom(text);
        match self {
            Format::Json => read_json(text, key),
            Format::Jsonc => read_jsonc(text, key),
            Format::Toml => read_toml(text, key),
        }
    }

    /// The text with the app's bridge under its name, in place of what was there; its bridge from
    /// elsewhere is only updated (see [`updated`]).
    pub(super) fn set(self, text: &str, key: &str, bridge: &Bridge, shape: Shape) -> Result<String, Unfit> {
        let entry = bridge.entry(shape);
        let from_elsewhere = self.read(text, key).and_then(|servers| servers.get(bridge.app).map(|server| is_bridge(server, bridge.app))).unwrap_or(false);
        let changed = self.change(text, key, |servers| if from_elsewhere { servers.update(bridge.app, &entry) } else { servers.set(bridge.app, &entry) })?;
        self.took(changed, key, bridge.app, |server| server.is_some_and(|server| bridge.is_in(server)))
    }

    /// The text without the app's entry.
    pub(super) fn remove(self, text: &str, key: &str, app: &str) -> Result<String, Unfit> {
        let changed = self.change(text, key, |servers| servers.remove(app))?;
        self.took(changed, key, app, |server| server.is_none())
    }

    /// Whether the file has `key`, with servers under it or none.
    pub(super) fn has(self, text: &str, key: &str) -> bool {
        let text = files::without_bom(text);
        match self {
            Format::Json | Format::Jsonc => times(text, key) > 0,
            Format::Toml => text.parse::<toml_edit::DocumentMut>().is_ok_and(|doc| doc.contains_key(key)),
        }
    }

    /// The text without `key` and all that is under it; `None` when it can't be parsed.
    pub(super) fn without(self, text: &str, key: &str) -> Option<String> {
        let plain = files::without_bom(text);
        match self {
            Format::Json => {
                let mut root: Value = serde_json::from_str(plain).ok()?;
                root.as_object_mut()?.shift_remove(key);
                write_json(plain, &root).ok()
            }
            Format::Jsonc => {
                let root = jsonc_parser::cst::CstRootNode::parse(plain, &jsonc_options()).ok()?;
                root.object_value()?.get(key)?.remove();
                Some(root.to_string())
            }
            Format::Toml => {
                let mut doc = plain.parse::<toml_edit::DocumentMut>().ok()?;
                doc.remove(key);
                Some(with_line_endings_of(plain, &doc.to_string()))
            }
        }
    }

    /// Whether there is nothing in the file, not even a comment.
    pub(super) fn is_blank(self, text: &str) -> bool {
        let text: String = files::without_bom(text).split_whitespace().collect();
        text.is_empty() || (self != Format::Toml && text == "{}")
    }

    fn change(self, text: &str, key: &str, change: impl FnOnce(&mut dyn Entries)) -> Result<String, Unfit> {
        let plain = files::without_bom(text);
        if self != Format::Toml && times(plain, key) > 1 {
            return Err(Unfit::KeyTwice { key: key.to_string() });
        }
        match self {
            Format::Json => change_json(plain, key, change),
            Format::Jsonc => change_jsonc(plain, key, change),
            Format::Toml => change_toml(plain, key, change).map(|changed| with_line_endings_of(plain, &changed)),
        }
    }

    /// The changed text, once it is read back as the client reads it. An edit goes to the first of two
    /// entries with one name, and a client takes the last: it would seem done, and change nothing.
    fn took(self, changed: String, key: &str, app: &str, as_wanted: impl FnOnce(Option<&Value>) -> bool) -> Result<String, Unfit> {
        let servers = self.read(&changed, key).unwrap_or_default();
        if as_wanted(servers.get(app)) {
            Ok(changed)
        } else {
            Err(Unfit::AppTwice { app: app.to_string(), key: key.to_string() })
        }
    }
}

/// The entries of a file being changed.
trait Entries {
    fn set(&mut self, app: &str, server: &Value);
    /// As [`updated`] does.
    fn update(&mut self, app: &str, server: &Value);
    fn remove(&mut self, app: &str);
}

// ---------------------------------------------------------------- JSON

fn read_json(text: &str, key: &str) -> Option<Servers> {
    if text.trim().is_empty() {
        return Some(Map::new());
    }
    let root: Value = serde_json::from_str(text).ok()?;
    Some(root.get(key).and_then(Value::as_object).cloned().unwrap_or_default())
}

/// The whitespace the file indents with: a tab, or some spaces.
fn indent_of(text: &str) -> &str {
    text.lines()
        .find_map(|line| {
            let content = line.trim_start_matches([' ', '\t']);
            let indent = &line[..line.len() - content.len()];
            (!indent.is_empty() && !content.is_empty()).then_some(indent)
        })
        .unwrap_or("  ")
}

/// Changes the servers under `key`, and writes the file back the way it was written: same key order,
/// indentation and line endings.
fn change_json(text: &str, key: &str, change: impl FnOnce(&mut dyn Entries)) -> Result<String, Unfit> {
    let invalid = |why: String| Unfit::Invalid { format: Format::Json, why };
    let mut root: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|e| invalid(e.to_string()))? };
    let servers = root
        .as_object_mut()
        .ok_or(Unfit::NoObject)?
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| Unfit::OtherUnderKey { format: Format::Json, key: key.to_string() })?;
    change(servers);
    write_json(text, &root).map_err(invalid)
}

/// The value as JSON, written the way `text` is.
fn write_json(text: &str, root: &Value) -> Result<String, String> {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent_of(text).as_bytes());
    root.serialize(&mut serde_json::Serializer::with_formatter(&mut out, formatter)).map_err(|e| e.to_string())?;
    let mut out = String::from_utf8(out).map_err(|e| e.to_string())?;
    if text.is_empty() || text.ends_with('\n') {
        out.push('\n');
    }
    Ok(with_line_endings_of(text, &out))
}

impl Entries for Servers {
    fn set(&mut self, app: &str, server: &Value) {
        self.insert(app.to_string(), server.clone());
    }

    fn update(&mut self, app: &str, server: &Value) {
        let existing = self.get(app).cloned().unwrap_or_default();
        Entries::set(self, app, &updated(&existing, server));
    }

    fn remove(&mut self, app: &str) {
        self.shift_remove(app);
    }
}

// ---------------------------------------------------------------- JSON with comments

/// What a client that reads JSON with comments accepts: those and trailing commas, nothing looser.
fn jsonc_options() -> jsonc_parser::ParseOptions {
    jsonc_parser::ParseOptions {
        allow_comments: true,
        allow_trailing_commas: true,
        allow_loose_object_property_names: false,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    }
}

fn read_jsonc(text: &str, key: &str) -> Option<Servers> {
    let root: Value = jsonc_parser::parse_to_serde_value(text, &jsonc_options()).ok()?;
    match root {
        Value::Null => Some(Map::new()),
        root => Some(root.as_object()?.get(key).and_then(Value::as_object).cloned().unwrap_or_default()),
    }
}

/// How many times a JSON file has `key`: twice, when a merge or a paste left it so. A client goes by
/// the last one, and a change could go to the other or drop it.
fn times(text: &str, key: &str) -> usize {
    let root = jsonc_parser::cst::CstRootNode::parse(text, &jsonc_options()).ok();
    let properties = root.and_then(|root| root.object_value()).map(|object| object.properties()).unwrap_or_default();
    let named = |property: &jsonc_parser::cst::CstObjectProp| property.name().and_then(|name| name.decoded_value().ok()).is_some_and(|name| name == key);
    properties.iter().filter(|property| named(property)).count()
}

/// Changes the servers under `key` in the file's syntax tree, so that only the entry it touches is
/// written anew: comments, blank lines, layout and line endings stay as they were.
fn change_jsonc(text: &str, key: &str, change: impl FnOnce(&mut dyn Entries)) -> Result<String, Unfit> {
    let format = Format::Jsonc;
    let root = jsonc_parser::cst::CstRootNode::parse(text, &jsonc_options()).map_err(|e| Unfit::Invalid { format, why: e.to_string() })?;
    let object = root.object_value_or_create().ok_or(Unfit::NoObject)?;
    let mut servers = object.object_value_or_create(key).ok_or_else(|| Unfit::OtherUnderKey { format, key: key.to_string() })?;
    change(&mut servers);
    let mut out = root.to_string();
    if text.trim().is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

impl Entries for jsonc_parser::cst::CstObject {
    fn set(&mut self, app: &str, server: &Value) {
        match self.get(app) {
            Some(existing) => existing.set_value(cst_value(server)),
            None => {
                self.append(app, cst_value(server));
            }
        }
    }

    fn update(&mut self, app: &str, server: &Value) {
        let Some(existing) = self.object_value(app) else { return };
        for (name, value) in server.as_object().into_iter().flatten() {
            match existing.get(name) {
                Some(field) if name == "command" => field.set_value(cst_value(value)),
                Some(_) => {}
                None => {
                    existing.append(name, cst_value(value));
                }
            }
        }
    }

    fn remove(&mut self, app: &str) {
        if let Some(existing) = self.get(app) {
            existing.remove();
        }
    }
}

/// A JSON value as the syntax tree takes it.
fn cst_value(value: &Value) -> jsonc_parser::cst::CstInputValue {
    use jsonc_parser::cst::CstInputValue as Input;
    match value {
        Value::Null => Input::Null,
        Value::Bool(b) => Input::Bool(*b),
        Value::Number(n) => Input::Number(n.to_string()),
        Value::String(s) => Input::String(s.clone()),
        Value::Array(items) => Input::Array(items.iter().map(cst_value).collect()),
        Value::Object(map) => Input::Object(map.iter().map(|(k, v)| (k.clone(), cst_value(v))).collect()),
    }
}

// ---------------------------------------------------------------- TOML

fn read_toml(text: &str, key: &str) -> Option<Servers> {
    let doc = text.parse::<toml_edit::DocumentMut>().ok()?;
    let mut servers = Map::new();
    if let Some(table) = doc.get(key).and_then(|item| item.as_table_like()) {
        for (name, server) in table.iter() {
            let command = server.get("command").and_then(|c| c.as_str()).unwrap_or("");
            let args: Vec<&str> = server.get("args").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
            servers.insert(name.to_string(), json!({ "command": command, "args": args }));
        }
    }
    Some(servers)
}

/// Changes the table of servers under `key`; comments and layout of the rest are kept.
fn change_toml(text: &str, key: &str, change: impl FnOnce(&mut dyn Entries)) -> Result<String, Unfit> {
    let format = Format::Toml;
    let first_line = |e: toml_edit::TomlError| e.to_string().lines().next().unwrap_or_default().to_string();
    let mut doc = text.parse::<toml_edit::DocumentMut>().map_err(|e| Unfit::Invalid { format, why: first_line(e) })?;
    let servers = doc.entry(key).or_insert_with(|| {
        // Implicit: only the `[<key>.<name>]` tables are written, no empty `[<key>]`.
        let mut table = toml_edit::Table::new();
        table.set_implicit(true);
        toml_edit::Item::Table(table)
    });
    change(servers.as_table_mut().ok_or_else(|| Unfit::OtherUnderKey { format, key: key.to_string() })?);
    Ok(doc.to_string())
}

impl Entries for toml_edit::Table {
    /// (A client that keeps TOML has its servers' `command` and `args` alone.)
    fn set(&mut self, app: &str, server: &Value) {
        let (command, args) = command_and_args(server);
        let mut table = toml_edit::Table::new();
        table.insert("command", toml_edit::value(command));
        table.insert("args", toml_edit::value(args.into_iter().collect::<toml_edit::Array>()));
        self.insert(app, toml_edit::Item::Table(table));
    }

    fn update(&mut self, app: &str, server: &Value) {
        let command = self.get_mut(app).and_then(|item| item.as_table_like_mut()?.get_mut("command")?.as_value_mut());
        if let Some(command) = command {
            // With the comment after it.
            let decor = command.decor().clone();
            *command = command_and_args(server).0.into();
            *command.decor_mut() = decor;
        }
    }

    fn remove(&mut self, app: &str) {
        self.remove(app);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const HUB: &str = "/opt/crafthub/crafthub";

    pub(in crate::clients) fn bridge(app: &str) -> Bridge<'_> {
        Bridge { app, command: HUB }
    }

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
            r#"      "sizes": [90.42225290942383, 107579.99884492991],"#,
            r#"      "disabled": false"#,
            r#"    }"#,
            r#"  },"#,
            r#"  "alpha": { "nested": [1, 2, 3] }"#,
            r#"}"#,
            "",
        ]
        .join("\r\n");
        let before: Value = serde_json::from_str(&text).unwrap();
        let added = Format::Json.set(&text, "mcpServers", &bridge("fake"), Shape::Plain).unwrap();
        let back: Value = serde_json::from_str(&added).unwrap();
        assert_eq!(back["mcpServers"]["other"], before["mcpServers"]["other"], "the other server is untouched");
        assert_eq!(back["mcpServers"]["other"]["command"], r"C:\Programmi\caffè.exe");
        assert_eq!(back["mcpServers"]["other"]["env"]["BIG"].as_u64(), Some(9_007_199_254_740_993), "a large number keeps every digit");
        assert!(added.contains("90.42225290942383") && added.contains("107579.99884492991"), "a long decimal keeps its last digit: {added}");
        assert_eq!(back["alpha"], before["alpha"]);
        let keys: Vec<&String> = back.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["zeta", "mcpServers", "alpha"], "the keys stay in their order");
        assert!(!added.replace("\r\n", "").contains('\n'), "Windows line endings throughout");
        assert!(added.ends_with("\r\n"), "and the last newline kept");
        // Taken out again: the same settings as before.
        let removed = Format::Json.remove(&added, "mcpServers", "fake").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&removed).unwrap(), before);
    }

    #[test]
    fn adds_to_json_keeping_the_rest_as_it_was() {
        let before = "{\n\t\"inputs\": [],\n\t\"servers\": {\n\t\t\"other\": {\n\t\t\t\"command\": \"npx\"\n\t\t}\n\t}\n}\n";
        let after = Format::Json.set(before, "servers", &bridge("figcraft"), Shape::Typed).unwrap();
        let root: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(root["servers"]["figcraft"], json!({ "type": "stdio", "command": HUB, "args": ["connect", "figcraft"] }));
        assert_eq!(root["servers"]["other"]["command"], "npx");
        // Key order, tab indentation and the final newline are the file's own.
        assert!(after.find("\"inputs\"").unwrap() < after.find("\"servers\"").unwrap());
        assert!(after.contains("\n\t\t\"figcraft\": {\n\t\t\t\"type\": \"stdio\""));
        assert!(after.ends_with("}\n"));
        // Taking it out again gives back the file as it was.
        assert_eq!(Format::Json.remove(&after, "servers", "figcraft").unwrap(), before);
    }

    #[test]
    fn starts_a_json_file_that_does_not_exist() {
        let after = Format::Json.set("", "mcpServers", &bridge("lightcraft"), Shape::Plain).unwrap();
        let servers = Format::Json.read(&after, "mcpServers").unwrap();
        assert!(bridge("lightcraft").is_in(&servers["lightcraft"]));
        assert_eq!(servers["lightcraft"].get("type"), None);
    }

    #[test]
    fn refuses_json_it_cannot_parse() {
        let with_comment = "{\n  // my servers\n  \"mcpServers\": {}\n}\n";
        let set = |text: &str| Format::Json.set(text, "mcpServers", &bridge("figcraft"), Shape::Typed);
        assert!(matches!(set(with_comment), Err(Unfit::Invalid { format: Format::Json, why }) if why.contains("line 2")));
        assert_eq!(set("[]"), Err(Unfit::NoObject));
        assert_eq!(set(r#"{ "mcpServers": [] }"#), Err(Unfit::OtherUnderKey { format: Format::Json, key: "mcpServers".to_string() }));
        assert!(Format::Json.read(with_comment, "mcpServers").is_none());
    }

    #[test]
    fn adds_to_codex_keeping_comments() {
        let before = "# my settings\nmodel = \"gpt\"  # the model\n\n[windows]\nsandbox = \"x\"\n";
        let after = Format::Toml.set(before, "mcp_servers", &bridge("photocraft"), Shape::Plain).unwrap();
        assert!(after.starts_with(before));
        assert!(after.contains("[mcp_servers.photocraft]"));
        assert!(!after.contains("[mcp_servers]\n"));
        let servers = Format::Toml.read(&after, "mcp_servers").unwrap();
        assert!(bridge("photocraft").is_in(&servers["photocraft"]));
        assert_eq!(Format::Toml.remove(&after, "mcp_servers", "photocraft").unwrap(), before);
    }

    #[test]
    fn a_toml_file_with_a_byte_order_mark_is_read_and_edited() {
        let text = "\u{feff}model = \"o3\"\n";
        assert!(Format::Toml.read(text, "mcp_servers").is_some_and(|servers| servers.is_empty()));
        let edited = Format::Toml.set(text, "mcp_servers", &bridge("figcraft"), Shape::Plain).unwrap();
        assert!(edited.contains("[mcp_servers.figcraft]") && edited.contains("model = \"o3\""), "{edited}");
    }

    #[test]
    fn zed_settings_without_servers_get_some() {
        let before = "// Zed settings\r\n{\r\n  \"vim_mode\": true\r\n}\r\n";
        let after = Format::Jsonc.set(before, "context_servers", &bridge("figcraft"), Shape::Plain).unwrap();
        assert!(after.starts_with("// Zed settings\r\n{\r\n  \"vim_mode\": true,\r\n  \"context_servers\": {"));
        assert!(!after.replace("\r\n", "").contains('\n'), "the file's line endings are kept");
        let servers = Format::Jsonc.read(&after, "context_servers").unwrap();
        assert!(bridge("figcraft").is_in(&servers["figcraft"]));
        // A file that isn't there yet.
        let new = Format::Jsonc.set("", "context_servers", &bridge("figcraft"), Shape::Plain).unwrap();
        assert!(bridge("figcraft").is_in(&Format::Jsonc.read(&new, "context_servers").unwrap()["figcraft"]));
        assert!(Format::Jsonc.read("", "context_servers").unwrap().is_empty());
    }

    #[test]
    fn zed_settings_it_cannot_read_are_left_alone() {
        let set = |text: &str| Format::Jsonc.set(text, "context_servers", &bridge("figcraft"), Shape::Plain);
        for text in ["{ 'theme': 'One Dark' }", "{ \"ui_font_size\": 16"] {
            assert!(matches!(set(text), Err(Unfit::Invalid { format: Format::Jsonc, .. })), "{text}");
        }
        assert_eq!(set("[]"), Err(Unfit::NoObject));
        assert_eq!(set("{ \"context_servers\": [] }"), Err(Unfit::OtherUnderKey { format: Format::Jsonc, key: "context_servers".to_string() }));
        assert!(Format::Jsonc.read("{ 'theme': 'One Dark' }", "context_servers").is_none());
    }

    /// Every format through what is done to a file: an app is added beside another server, takes the
    /// place of someone else's server, and is taken out, which gives the file back as it was; with
    /// Unix and with Windows line endings.
    #[test]
    fn every_format_takes_an_app_in_and_gives_the_file_back() {
        let json = "{\n  \"model\": \"x\",\n  \"servers\": {\n    \"other\": {\n      \"command\": \"npx\"\n    }\n  }\n}\n";
        let jsonc = "// mine\n{\n  \"model\": \"x\", // the model\n  \"servers\": {\n    \"other\": { \"command\": \"npx\" }\n  }\n}\n";
        let toml = "# mine\nmodel = \"x\"  # the model\n\n[servers.other]\ncommand = \"npx\"\n";
        for (format, before) in [(Format::Json, json), (Format::Jsonc, jsonc), (Format::Toml, toml)] {
            for before in [before.to_string(), before.replace('\n', "\r\n")] {
                let servers = |text: &str| format.read(text, "servers").expect("it can be read");
                let theirs = Bridge { app: "figcraft", command: "node" };
                let with_theirs = format.set(&before, "servers", &theirs, Shape::Typed).unwrap();
                let with_ours = format.set(&with_theirs, "servers", &bridge("figcraft"), Shape::Typed).unwrap();
                for (text, bridge) in [(&with_theirs, theirs), (&with_ours, bridge("figcraft"))] {
                    let now = servers(text);
                    assert_eq!(now.keys().collect::<Vec<_>>(), ["other", "figcraft"], "{format}: {text}");
                    assert!(bridge.is_in(&now["figcraft"]) && now["other"] == servers(&before)["other"], "{format}: {text}");
                    assert_eq!(text.matches("\r\n").count(), if before.contains('\r') { text.matches('\n').count() } else { 0 }, "{format}: {text:?}");
                }
                assert_eq!(format.remove(&with_ours, "servers", "figcraft").unwrap(), before, "{format}");
            }
        }
    }

    /// A file that had no servers gets the key for them with the first one, and is the same as before
    /// without it.
    #[test]
    fn the_key_added_for_the_servers_can_be_taken_out() {
        let json = "{\n  \"model\": \"x\"\n}\n";
        let jsonc = "// mine\n{\n  \"model\": \"x\" // the model\n}\n";
        let toml = "# mine\nmodel = \"x\"  # the model\n";
        for (format, text) in [(Format::Json, json), (Format::Jsonc, jsonc), (Format::Toml, toml), (Format::Json, ""), (Format::Jsonc, ""), (Format::Toml, "")]
        {
            for before in [text.to_string(), text.replace('\n', "\r\n")] {
                let with_it = format.set(&before, "servers", &bridge("figcraft"), Shape::Plain).unwrap();
                assert!(!format.has(&before, "servers") && format.has(&with_it, "servers"), "{format}: {with_it}");
                let emptied = format.remove(&with_it, "servers", "figcraft").unwrap();
                let without = format.without(&emptied, "servers").unwrap();
                assert_eq!(format.is_blank(&without), text.is_empty(), "{format}: {without:?}");
                assert!(text.is_empty() || without == before, "{format}: {without:?}");
            }
        }
        assert!(!Format::Jsonc.is_blank("{} // mine") && !Format::Toml.is_blank("# mine"));
    }

    /// A merge or a paste left the servers' key, or a server, in the file twice: the client goes by
    /// the last one. The hub doesn't change one and read the other, and drops neither.
    #[test]
    fn a_file_with_something_twice_is_refused() {
        let key = r#"{ "servers": { "other": {} }, "servers": { "more": {} } }"#;
        for format in [Format::Json, Format::Jsonc] {
            let twice = Err(Unfit::KeyTwice { key: "servers".to_string() });
            assert_eq!(format.set(key, "servers", &bridge("figcraft"), Shape::Plain), twice, "{format}");
            assert_eq!(format.remove(key, "servers", "more"), twice, "{format}");
            // Another key that is there twice is no matter.
            assert!(format.set(r#"{ "a": 1, "a": 2 }"#, "servers", &bridge("figcraft"), Shape::Plain).is_ok(), "{format}");
        }
        let server = r#"{ "servers": { "figcraft": { "command": "one" }, "figcraft": { "command": "two" } } } // mine"#;
        let twice = Err(Unfit::AppTwice { app: "figcraft".to_string(), key: "servers".to_string() });
        assert_eq!(Format::Jsonc.set(server, "servers", &bridge("figcraft"), Shape::Plain), twice);
        assert_eq!(Format::Jsonc.remove(server, "servers", "figcraft"), twice);
    }

    #[test]
    fn toml_it_cannot_change_is_refused() {
        let set = |text: &str| Format::Toml.set(text, "servers", &bridge("figcraft"), Shape::Plain);
        let why = "TOML parse error at line 2, column 1".to_string();
        assert_eq!(set("[servers]\n[servers]\n"), Err(Unfit::Invalid { format: Format::Toml, why }), "where it is, without the lines that show it");
        assert_eq!(set("servers = 1\n"), Err(Unfit::OtherUnderKey { format: Format::Toml, key: "servers".to_string() }));
    }

    /// Written the same way in the settings and on the command line, in small letters or not.
    #[test]
    fn a_format_is_known_by_its_name() {
        use clap::ValueEnum;
        for format in [Format::Json, Format::Jsonc, Format::Toml] {
            let name = format.to_string();
            assert_eq!((Format::named(&name), Format::named(&name.to_uppercase())), (Some(format), Some(format)));
            assert_eq!(<Format as ValueEnum>::from_str(&name, true), Ok(format));
        }
        assert_eq!(Format::named("yaml"), None);
    }

    /// The hub was somewhere else when it registered the app, and the person added to its entry since:
    /// only what it runs changes.
    #[test]
    fn a_bridge_from_elsewhere_keeps_what_was_added_to_it() {
        let json = r#"{
  "servers": {
    "figcraft": {
      "command": "C:\\Old place\\crafthub.exe",
      "args": [
        "connect",
        "figcraft"
      ],
      "autoApprove": [
        "get_node"
      ]
    }
  }
}
"#;
        let jsonc = r#"{
  "servers": {
    "figcraft": {
      "command": "C:\\Old place\\crafthub.exe", // the hub
      "args": ["connect", "figcraft"],
      "autoApprove": ["get_node"] // it only reads
    }
  }
}
"#;
        let toml = r#"[servers.figcraft]
command = 'C:\Old place\crafthub.exe' # the hub
args = ["connect", "figcraft"]
tool_timeout_sec = 300

[servers.figcraft.env]
KEY = "value"
"#;
        let inline = r#"servers.figcraft = { command = 'C:\Old place\crafthub.exe', args = ["connect", "figcraft"], tool_timeout_sec = 300 }
"#;
        for (format, before) in [(Format::Json, json), (Format::Jsonc, jsonc), (Format::Toml, toml), (Format::Toml, inline)] {
            let after = format.set(before, "servers", &bridge("figcraft"), Shape::Plain).unwrap();
            let expected = before.replace(r#""C:\\Old place\\crafthub.exe""#, &format!("{HUB:?}")).replace(r"'C:\Old place\crafthub.exe'", &format!("{HUB:?}"));
            assert!(expected.contains(HUB));
            assert_eq!(after, expected, "{format}");
        }
        // One that isn't the hub's is replaced whole.
        let theirs = json.replace("crafthub.exe", "figcraft-cli.exe");
        assert!(!Format::Json.set(&theirs, "servers", &bridge("figcraft"), Shape::Plain).unwrap().contains("autoApprove"));
        // A field an entry has now and the old one didn't is added.
        assert!(Format::Json.set(json, "servers", &bridge("figcraft"), Shape::Typed).unwrap().contains(r#""type": "stdio""#));
    }
}
