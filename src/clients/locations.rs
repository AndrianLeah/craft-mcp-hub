//! Where each AI client keeps its MCP servers, on each system.

use crate::paths;
use std::fs;
use std::path::PathBuf;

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
