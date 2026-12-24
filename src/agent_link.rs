//! The Craft suite's agent link (December 2026): while the person lets agents use an app (in its
//! Preferences › AI agents, or the ArtCraft Launcher's AI agents switch), its window serves a control
//! channel on loopback and says where in its settings folder, in `agent-connection.json`. The app's
//! own `<app>-cli mcp` reads that file before every call, and sends the call to the window; with no
//! window accepting agents it works without one. A live server checks the same file, so it knows
//! whether its tool's calls will reach the window.
//!
//! Only the person can let agents in: the apps refuse that from agents and from their control
//! channel, and the hub never writes it.

use crate::{control, paths};
use std::path::{Path, PathBuf};

/// The file a window accepting agents publishes in the app's settings folder.
pub const CONNECTION_FILE: &str = "agent-connection.json";

/// The largest connection file read; anything bigger is not one.
const MAX_CONNECTION_BYTES: u64 = 1 << 20;

/// The folders the app may keep its settings in: the system's settings folder, under the app's
/// name or its id (Windows: `%APPDATA%\FigCraft`).
pub fn settings_dirs(name: &str, id: &str) -> Vec<PathBuf> {
    let base = paths::app_config_dir();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for folder in [name.to_string(), id.to_string(), name.to_lowercase()] {
        let dir = base.join(folder);
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// The port of the app's window that accepts agents now, if one does: a connection file in one of
/// `dirs` names it, and something listens there (a window that crashed leaves its file behind).
pub fn window_port(dirs: &[PathBuf]) -> Option<u16> {
    dirs.iter().find_map(|dir| published_port(dir).filter(|port| control::port_in_use(*port)))
}

fn published_port(dir: &Path) -> Option<u16> {
    let file = dir.join(CONNECTION_FILE);
    if std::fs::metadata(&file).ok()?.len() > MAX_CONNECTION_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(&file).ok()?;
    let connection: serde_json::Value = serde_json::from_str(crate::files::without_bom(&text)).ok()?;
    u16::try_from(connection.get("port")?.as_u64()?).ok().filter(|port| *port != 0)
}

/// What to do when the person doesn't let agents use `name`'s window: the steps, for the assistant
/// to tell them.
pub fn consent_steps(name: &str) -> String {
    format!(
        "{name} is open but doesn't let AI agents use its window, and only the person using it can allow that. \
         Ask them to turn on {name} › Preferences › AI agents › Let AI agents use this window \
         (with the ArtCraft Launcher's AI-MCP flag on: the launcher's Settings › AI agents switch instead), then call again."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{once_let_go_of, Folder};
    use std::net::{Ipv4Addr, TcpListener};

    #[test]
    fn finds_the_window_that_accepts_agents() {
        let dir = Folder::new("agent-link");
        let dirs = [dir.join("missing"), dir.to_path_buf()];
        assert_eq!(window_port(&dirs), None, "no connection file");

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let file = dir.join(CONNECTION_FILE);
        std::fs::write(&file, format!(r#"{{"version":1,"pid":1,"port":{port},"tokenFile":"t","app":"0.21.0"}}"#)).unwrap();
        assert_eq!(window_port(&dirs), Some(port));

        // A window that crashed leaves its file, with nothing listening on the port: also in the
        // folder looked in before the one the app uses now.
        let crashed = Folder::new("agent-link-crashed");
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        std::fs::write(crashed.join(CONNECTION_FILE), format!(r#"{{"port":{free}}}"#)).unwrap();
        assert!(once_let_go_of(|| window_port(&[crashed.to_path_buf(), dir.to_path_buf()]) == Some(port)));
        drop(listener);
        assert!(once_let_go_of(|| window_port(&dirs).is_none()));
        // An empty file (a window still writing it) or one that isn't a connection is none.
        for text in ["", "{", r#"{"port":0}"#, r#"{"port":70000}"#] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(published_port(&dir), None, "{text}");
        }
    }

    #[test]
    fn looks_under_the_apps_name_and_id() {
        let dirs = settings_dirs("FigCraft", "figcraft");
        let base = paths::app_config_dir();
        assert_eq!(dirs, [base.join("FigCraft"), base.join("figcraft")]);
        assert_eq!(settings_dirs("fake", "fake"), [base.join("fake")]);
    }
}
