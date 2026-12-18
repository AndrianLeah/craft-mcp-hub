//! Where each AI client keeps its MCP servers, on each system, and where Claude Code's own
//! command-line program is.

use super::*;

/// Claude Code's user settings file.
pub(super) fn claude_config_file() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir).join(".claude.json"),
        None => paths::home_dir().join(".claude.json"),
    }
}

pub(super) fn claude_desktop_file() -> PathBuf {
    const NAME: &str = "claude_desktop_config.json";
    if cfg!(windows) {
        // The packaged Windows build keeps its settings in Claude-Data\<package>, not in the
        // documented %APPDATA%\Claude.
        let packaged = fs::read_dir(paths::local_data_dir().join("Claude-Data"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|dir| dir.is_dir())
            .max_by_key(|dir| fs::metadata(dir.join(NAME)).and_then(|m| m.modified()).ok());
        if let Some(dir) = packaged {
            return dir.join(NAME);
        }
    }
    paths::app_config_dir().join("Claude").join(NAME)
}

pub(super) fn cursor_file() -> PathBuf {
    paths::home_dir().join(".cursor").join("mcp.json")
}

pub(super) fn vscode_file() -> PathBuf {
    paths::app_config_dir().join("Code").join("User").join("mcp.json")
}

pub(super) fn codex_file() -> PathBuf {
    let home = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| paths::home_dir().join(".codex"));
    home.join("config.toml")
}

/// `~/.config/devin/mcp_config.json`, and `%APPDATA%\devin\mcp_config.json` on Windows.
pub(super) fn devin_file() -> PathBuf {
    let dir = if cfg!(windows) { paths::app_config_dir() } else { paths::home_dir().join(".config") };
    dir.join("devin").join("mcp_config.json")
}

/// `~/.gemini/settings.json`, where `GEMINI_CLI_HOME` stands for the home folder when it is set.
pub(super) fn gemini_file() -> PathBuf {
    let home = std::env::var_os("GEMINI_CLI_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(paths::home_dir);
    home.join(".gemini").join("settings.json")
}

pub(super) fn antigravity_file() -> PathBuf {
    paths::home_dir().join(".gemini").join("config").join("mcp_config.json")
}

/// `~/.copilot/mcp-config.json`, where `COPILOT_HOME` replaces the whole `~/.copilot` when it is set.
pub(super) fn copilot_file() -> PathBuf {
    let home = std::env::var_os("COPILOT_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| paths::home_dir().join(".copilot"));
    home.join("mcp-config.json")
}

pub(super) fn kiro_file() -> PathBuf {
    paths::home_dir().join(".kiro").join("settings").join("mcp.json")
}

pub(super) fn lm_studio_file() -> PathBuf {
    paths::home_dir().join(".lmstudio").join("mcp.json")
}

/// Zed's settings file, as its `paths::config_dir` finds it: `%APPDATA%\Zed` on Windows,
/// `~/.config/zed` on macOS, and the XDG config folder (the Flatpak's own, in a Flatpak) on Linux.
pub(super) fn zed_file() -> PathBuf {
    let dir = if cfg!(windows) {
        paths::app_config_dir().join("Zed")
    } else if cfg!(target_os = "macos") {
        paths::home_dir().join(".config").join("zed")
    } else {
        std::env::var_os("FLATPAK_XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(paths::app_config_dir).join("zed")
    };
    dir.join("settings.json")
}

/// The newest file called `name` exactly `depth` folders below `base`.
pub(super) fn newest_below(base: &Path, depth: usize, name: &str) -> Option<PathBuf> {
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
pub(super) fn find_claude() -> Option<PathBuf> {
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
pub(super) fn claude_in_editor_extensions(home: &Path, name: &str) -> Option<PathBuf> {
    [".vscode", ".vscode-insiders", ".vscode-server", ".cursor", ".windsurf"]
        .iter()
        .flat_map(|editor| fs::read_dir(home.join(editor).join("extensions")).into_iter().flatten().flatten())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("anthropic.claude-code-"))
        .map(|entry| entry.path().join("resources").join("native-binary").join(name))
        .filter(|file| file.is_file())
        .max_by_key(|file| fs::metadata(file).and_then(|meta| meta.modified()).ok())
}
