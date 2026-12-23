//! Claude Code, which changes its settings itself: the hub registers apps through its `claude`
//! program, because running sessions rewrite that file all the time.

use super::formats::{is_bridge, updated, Bridge, Shape};
use super::{backup, from_before, Client, CLAUDE_CODE};
use crate::{paths, proc, timefmt};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// Why an app can't be registered with Claude Code, and what to do.
pub const NO_CLAUDE: &str = "Claude Code's `claude` program was not found on this computer, and the hub registers apps with Claude Code through it: set CRAFTHUB_CLAUDE to the program's path";

/// Whether the hub can register apps with Claude Code: its `claude` program is found.
pub fn claude_found() -> bool {
    find_claude().is_some()
}

fn claude(args: &[&str]) -> Result<proc::Output, String> {
    let program = find_claude().ok_or(NO_CLAUDE)?;
    Ok(proc::run(&program, args))
}

fn add(app: &str, server: &Value) -> Result<(), String> {
    let added = claude(&["mcp", "add-json", "-s", "user", app, &server.to_string()])?;
    if added.ok {
        Ok(())
    } else {
        Err(format!("Claude Code did not accept the server: {}", added.text))
    }
}

pub(super) fn remove(app: &str) -> Result<(), String> {
    let removed = claude(&["mcp", "remove", "-s", "user", app])?;
    if removed.ok {
        Ok(())
    } else {
        Err(format!("Claude Code could not remove the server: {}", removed.text))
    }
}

/// Registers the app. Claude Code doesn't replace a server: the one that has the app's name is kept
/// in the backup folder and taken out first, and put back when the hub's is refused.
pub(super) fn register(client: &Client, bridge: &Bridge) -> Result<(), String> {
    let (app, ours) = (bridge.app, bridge.entry(Shape::ClaudeCode));
    let existing = match client.registered() {
        Some(servers) => servers.get(app).cloned(),
        // The settings couldn't be read: taken out blindly, a failure just means there was nothing.
        None => {
            claude(&["mcp", "remove", "-s", "user", app])?;
            None
        }
    };
    let Some(existing) = existing else { return add(app, &ours) };
    let ours = if is_bridge(&existing, app) { updated(&existing, &ours) } else { ours };
    let copy = keep_a_copy(app, &existing)?;
    // One it can't take out keeps its name, and the hub's is refused below for that.
    let _ = remove(app);
    let Err(why) = add(app, &ours) else { return Ok(()) };
    let still_there = client.registered().is_some_and(|servers| servers.get(app) == Some(&existing));
    Err(if still_there || add(app, &existing).is_ok() {
        format!("{why}\nThe {app} server it had is as it was.")
    } else {
        format!("{why}\nThe {app} server it had could not be put back: it is in {}.", copy.display())
    })
}

/// Keeps what Claude Code has under this name in the backup folder, and says in which file.
fn keep_a_copy(app: &str, server: &Value) -> Result<PathBuf, String> {
    let (dir, name) = (paths::backup_dir(), format!("{app}.json"));
    let text = serde_json::to_string_pretty(&json!({ app: server })).unwrap_or_default();
    let copy = backup::keep(&dir, CLAUDE_CODE, &timefmt::file_stamp(), &name, &text)
        .map_err(|e| format!("could not keep a copy of Claude Code's {app} server in {} ({e}), so it was left as it is.", dir.display()))?;
    backup::prune(&dir, CLAUDE_CODE, &name, |copy| serde_json::from_str(copy).is_ok_and(|servers| from_before(&servers)));
    Ok(copy)
}
/// The newest file called `name` exactly `depth` folders below `base`.
fn newest_below(base: &Path, depth: usize, name: &str) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: usize, name: &str, found: &mut Vec<PathBuf>) {
        if depth == 0 {
            let file = dir.join(name);
            if file.is_file() {
                found.push(file);
            }
            return;
        }
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                walk(&entry.path(), depth - 1, name, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(base, depth, name, &mut found);
    found.into_iter().max_by_key(|file| fs::metadata(file).and_then(|m| m.modified()).ok())
}

/// Claude Code's command-line program: on PATH, in its usual install folders, or the copy that
/// ships inside the Claude desktop app.
fn find_claude() -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("CRAFTHUB_CLAUDE").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(given));
    }
    if let Some(found) = paths::find_in_path("claude") {
        return Some(found);
    }
    let home = paths::home_dir();
    let name = paths::exe_name("claude");
    for dir in [home.join(".local").join("bin"), home.join(".claude").join("local")] {
        if dir.join(&name).is_file() {
            return Some(dir.join(&name));
        }
    }
    let desktop = if cfg!(windows) {
        // %LOCALAPPDATA%\Claude-Data\<package>\claude-code\<version>\<build>\claude.exe
        newest_below(&paths::local_data_dir().join("Claude-Data"), 4, &name)
    } else if cfg!(target_os = "macos") {
        let base = paths::local_data_dir().join("Claude").join("claude-code");
        newest_below(&base, 1, &name).or_else(|| newest_below(&base, 2, &name))
    } else {
        None
    };
    desktop.or_else(|| claude_in_editor_extensions(&home, &name))
}

/// The copy that ships with Claude Code's extension for VS Code and the editors built on it, for
/// those who use Claude Code only there:
/// `~/.vscode/extensions/anthropic.claude-code-<version>-<platform>/resources/native-binary/claude`.
/// Its folder changes with every update of the extension, so the newest copy wins.
fn claude_in_editor_extensions(home: &Path, name: &str) -> Option<PathBuf> {
    [".vscode", ".vscode-insiders", ".vscode-server", ".cursor", ".windsurf"]
        .iter()
        .flat_map(|editor| fs::read_dir(home.join(editor).join("extensions")).into_iter().flatten().flatten())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("anthropic.claude-code-"))
        .map(|entry| entry.path().join("resources").join("native-binary").join(name))
        .filter(|file| file.is_file())
        .max_by_key(|file| fs::metadata(file).and_then(|meta| meta.modified()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn finds_claude_in_the_vs_code_extension_newest_first() {
        let home = Folder::new("claude-extension");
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
    }
}
