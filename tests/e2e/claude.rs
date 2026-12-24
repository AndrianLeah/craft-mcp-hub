//! A stand-in for Claude Code's `claude` program, which the hub registers the apps through. It knows
//! two commands, with the arguments the hub gives them, and answers as the real one does:
//!
//! - `claude mcp add-json -s user <name> <server>` adds a server to the user's settings,
//!   `.claude.json` in `CLAUDE_CONFIG_DIR`, unless there is one by that name;
//! - `claude mcp remove -s user <name>` takes one out, if it is there.
//!
//! While a file named like the stand-in engine's record with the extension `claude-refuses` exists,
//! it refuses to add a server that holds one of the words in it, as a company's policy may.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Whether these are arguments for `claude`, not for an engine, which is started with `mcp` too.
pub fn is_for_it(args: &[String]) -> bool {
    matches!(args, [mcp, command, ..] if mcp == "mcp" && matches!(command.as_str(), "add-json" | "remove"))
}

pub fn run(record: &Path, args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["mcp", "add-json", "-s", "user", name, server] => add(record, name, server),
        ["mcp", "remove", "-s", "user", name] => remove(name),
        _ => Err(format!("error: unknown command: {}", args.join(" "))),
    };
    match done {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn add(record: &Path, name: &str, server: &str) -> Result<String, String> {
    let refused = std::fs::read_to_string(record.with_extension("claude-refuses")).unwrap_or_default();
    if refused.split_whitespace().any(|word| server.contains(word)) {
        return Err(format!("Cannot add MCP server \"{name}\": not allowed by enterprise policy"));
    }
    let server: Value = serde_json::from_str(server).map_err(|e| format!("Invalid configuration: {e}"))?;
    change(|servers| {
        if servers.contains_key(name) {
            return Err(format!("MCP server {name} already exists in user config"));
        }
        servers.insert(name.to_string(), server);
        Ok(format!("Added stdio MCP server {name} to user config"))
    })
}

fn remove(name: &str) -> Result<String, String> {
    change(|servers| match servers.shift_remove(name) {
        Some(_) => Ok(format!("Removed MCP server {name} from user config")),
        None => Err(format!("No user-scoped MCP server found with name: {name}")),
    })
}

/// Changes the servers in the settings; what `change` refuses changes nothing.
fn change(change: impl FnOnce(&mut Map<String, Value>) -> Result<String, String>) -> Result<String, String> {
    let file = PathBuf::from(std::env::var_os("CLAUDE_CONFIG_DIR").expect("the tests give every program one")).join(".claude.json");
    let mut settings: Value = match std::fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("The settings are not JSON: {e}"))?,
        Err(_) => json!({}),
    };
    let servers = settings.as_object_mut().ok_or("The settings are not an object")?.entry("mcpServers").or_insert_with(|| json!({}));
    let said = change(servers.as_object_mut().ok_or("mcpServers is not an object")?)?;
    std::fs::create_dir_all(file.parent().expect("a file is in a folder"))
        .and_then(|()| std::fs::write(&file, format!("{settings:#}")))
        .map_err(|e| format!("The settings can't be written: {e}"))?;
    Ok(said)
}
