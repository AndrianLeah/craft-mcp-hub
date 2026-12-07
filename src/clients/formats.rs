//! Reading and editing the three kinds of settings files the clients keep: JSON, JSON with comments
//! (Zed) and TOML (Codex), changing only the hub's entries and keeping the rest as it was.

use super::*;

pub(super) fn json_servers(text: &str, key: &str) -> Option<Map<String, Value>> {
    let text = files::without_bom(text);
    if text.trim().is_empty() {
        return Some(Map::new());
    }
    let root: Value = serde_json::from_str(text).ok()?;
    Some(root.get(key).and_then(Value::as_object).cloned().unwrap_or_default())
}

/// The whitespace the file indents with: a tab, or some spaces.
pub(super) fn indent_of(text: &str) -> &str {
    text.lines()
        .find_map(|line| {
            let content = line.trim_start_matches([' ', '\t']);
            let indent = &line[..line.len() - content.len()];
            (!indent.is_empty() && !content.is_empty()).then_some(indent)
        })
        .unwrap_or("  ")
}

/// Applies `change` to the servers under `key`, and writes the file back the way it was written:
/// same key order, indentation and line endings.
pub(super) fn edit_json(text: &str, key: &str, change: impl FnOnce(&mut Map<String, Value>)) -> Result<String, String> {
    let text = files::without_bom(text);
    let mut root: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|e| format!("is not plain JSON ({e})"))? };
    let servers = root
        .as_object_mut()
        .ok_or("does not hold a JSON object")?
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("has a `{key}` that is not an object"))?;
    change(servers);

    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent_of(text).as_bytes());
    root.serialize(&mut serde_json::Serializer::with_formatter(&mut out, formatter)).map_err(|e| e.to_string())?;
    let mut out = String::from_utf8(out).map_err(|e| e.to_string())?;
    if text.is_empty() || text.ends_with('\n') {
        out.push('\n');
    }
    if text.contains("\r\n") {
        out = out.replace('\n', "\r\n");
    }
    Ok(out)
}

pub(super) fn add_to_json(text: &str, key: &str, app: &str, command: &str, entry: Entry) -> Result<String, String> {
    edit_json(text, key, |servers| {
        servers.insert(app.to_string(), entry.server(command, app));
    })
}

pub(super) fn remove_from_json(text: &str, key: &str, app: &str) -> Result<String, String> {
    edit_json(text, key, |servers| {
        servers.shift_remove(app);
    })
}

/// What a client that reads JSONC accepts: comments and trailing commas, nothing looser.
pub(super) fn jsonc_options() -> jsonc_parser::ParseOptions {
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

pub(super) fn jsonc_servers(text: &str, key: &str) -> Option<Map<String, Value>> {
    let root: Value = jsonc_parser::parse_to_serde_value(files::without_bom(text), &jsonc_options()).ok()?;
    match root {
        Value::Null => Some(Map::new()),
        root => Some(root.as_object()?.get(key).and_then(Value::as_object).cloned().unwrap_or_default()),
    }
}

/// Applies `change` to the servers under `key` in the file's syntax tree, so that only the entry
/// it touches is written anew: comments, blank lines, layout and line endings stay as they were.
pub(super) fn edit_jsonc(text: &str, key: &str, change: impl FnOnce(&jsonc_parser::cst::CstObject)) -> Result<String, String> {
    let text = files::without_bom(text);
    let root = jsonc_parser::cst::CstRootNode::parse(text, &jsonc_options()).map_err(|e| format!("is not valid JSON with comments ({e})"))?;
    let object = root.object_value_or_create().ok_or("does not hold a JSON object")?;
    let servers = object.object_value_or_create(key).ok_or_else(|| format!("has a `{key}` that is not an object"))?;
    change(&servers);
    let mut out = root.to_string();
    if text.trim().is_empty() {
        out.push('\n');
    }
    Ok(out)
}

/// A JSON value as the syntax tree takes it.
pub(super) fn cst_value(value: &Value) -> jsonc_parser::cst::CstInputValue {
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

pub(super) fn add_to_jsonc(text: &str, key: &str, app: &str, command: &str, entry: Entry) -> Result<String, String> {
    edit_jsonc(text, key, |servers| {
        let server = cst_value(&entry.server(command, app));
        match servers.get(app) {
            Some(existing) => existing.set_value(server),
            None => {
                servers.append(app, server);
            }
        }
    })
}

pub(super) fn remove_from_jsonc(text: &str, key: &str, app: &str) -> Result<String, String> {
    edit_jsonc(text, key, |servers| {
        if let Some(existing) = servers.get(app) {
            existing.remove();
        }
    })
}

pub(super) fn toml_servers(text: &str, key: &str) -> Option<Map<String, Value>> {
    let doc = files::without_bom(text).parse::<toml_edit::DocumentMut>().ok()?;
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

/// Applies `change` to the table of servers under `key`; comments and layout of the rest are kept.
pub(super) fn edit_toml(text: &str, key: &str, change: impl FnOnce(&mut toml_edit::Table)) -> Result<String, String> {
    let mut doc = files::without_bom(text)
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("is not valid TOML ({})", e.to_string().lines().next().unwrap_or("")))?;
    let servers = doc.entry(key).or_insert_with(|| {
        // Implicit: only the `[<key>.<name>]` tables are written, no empty `[<key>]`.
        let mut table = toml_edit::Table::new();
        table.set_implicit(true);
        toml_edit::Item::Table(table)
    });
    change(servers.as_table_mut().ok_or_else(|| format!("has a `{key}` that is not a table"))?);
    Ok(doc.to_string())
}

pub(super) fn add_to_toml(text: &str, key: &str, app: &str, command: &str) -> Result<String, String> {
    edit_toml(text, key, |servers| {
        let mut args = toml_edit::Array::new();
        args.push("connect");
        args.push(app);
        let mut server = toml_edit::Table::new();
        server.insert("command", toml_edit::value(command));
        server.insert("args", toml_edit::value(args));
        servers.insert(app, toml_edit::Item::Table(server));
    })
}

pub(super) fn remove_from_toml(text: &str, key: &str, app: &str) -> Result<String, String> {
    edit_toml(text, key, |servers| {
        servers.remove(app);
    })
}
