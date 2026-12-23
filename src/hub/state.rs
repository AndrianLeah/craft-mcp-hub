//! What an app's state is, as the panel and `crafthub list` show it: on, ready, off, failing, not
//! installed…, with a word, a detail and a tip, and whether its server must restart for a setting.

use super::*;
use crate::status::EngineFailure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    NotInstalled,
    /// Installed, not added to the hub yet.
    New,
    Off,
    /// Registered in the client by something other than this hub.
    Other,
    /// Registered; the server starts with the next client session.
    Ready,
    Starting,
    On,
    Error,
    PortBusy,
}

impl StateKind {
    /// It in a word or two, as `crafthub list` says it. (The panel has words of its own.)
    pub fn label(self) -> &'static str {
        match self {
            StateKind::NotInstalled => "Not installed",
            StateKind::New => "New",
            StateKind::Off => "Off",
            StateKind::Other => "Other setup",
            StateKind::Ready => "Ready",
            StateKind::Starting => "Starting",
            StateKind::On => "On",
            StateKind::Error => "Error",
            StateKind::PortBusy => "Port in use",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub kind: StateKind,
    pub detail: String,
    /// The long explanation, for a tooltip or the diagnosis.
    pub tip: String,
    pub library: Option<String>,
    pub status: Option<Status>,
    /// The running server was started with other settings or by another version.
    pub stale: bool,
    /// The app is on, but some enabled client doesn't have it: says which.
    pub partial: Option<String>,
    /// The names of those clients.
    pub missing_from: Vec<&'static str>,
    /// The app was uninstalled while it was on: the enabled clients that still have it, whose
    /// chats can't start it. Turning it off takes it out of them.
    pub left_in: Vec<&'static str>,
}

impl AppState {
    pub(super) fn new(kind: StateKind, detail: impl Into<String>, tip: impl Into<String>) -> AppState {
        AppState {
            kind,
            detail: detail.into(),
            tip: tip.into(),
            library: None,
            status: None,
            stale: false,
            partial: None,
            missing_from: Vec::new(),
            left_in: Vec::new(),
        }
    }

    /// Whether the app is registered with a client by this hub.
    pub fn is_on(&self) -> bool {
        matches!(self.kind, StateKind::Ready | StateKind::Starting | StateKind::On | StateKind::Error | StateKind::PortBusy)
    }
}

/// Why the engine doesn't start, in a few words.
fn short_error(failure: EngineFailure) -> &'static str {
    match failure {
        EngineFailure::LibraryInUse => "library open elsewhere",
        EngineFailure::NoProgram => "program not found",
        EngineFailure::Other => "see Diagnose",
    }
}

pub(super) fn plural(n: usize, one: &str, many: &str) -> String {
    match n {
        0 => format!("no {many}"),
        1 => format!("1 {one}"),
        _ => format!("{n} {many}"),
    }
}

/// The sessions, and the private engines when sessions opened some: `2 sessions · 1 private engine`.
pub(super) fn sessions_detail(status: &Status) -> String {
    let sessions = plural(status.sessions, "session", "sessions");
    match status.workspaces.len() {
        0 => sessions,
        1 => format!("{sessions} · 1 private engine"),
        n => format!("{sessions} · {n} private engines"),
    }
}

/// The private engines, after `lead`: `w1 (pid 4120), w2 (pid 4388)`; nothing when there are none.
pub(super) fn private_engines(status: &Status, lead: &str) -> String {
    if status.workspaces.is_empty() {
        return String::new();
    }
    let engines: Vec<String> = status.workspaces.iter().map(|workspace| format!("{} (pid {})", workspace.name, workspace.pid)).collect();
    let label = if lead.is_empty() { "" } else { "private engines: " };
    format!("{lead}{label}{}", engines.join(", "))
}

/// Whether an app is on, as [`AppState::is_on`] says it, without asking what is on its port: a
/// program that isn't the hub's can take seconds not to answer there.
pub fn is_on(app: &App, registered: &Snapshot) -> bool {
    app.installed() && !registered.of(&app.id).ours.is_empty()
}

/// What an app is doing: its registration in the enabled clients plus what really answers on its port.
pub fn state(app: &App, registered: &Snapshot) -> AppState {
    if !app.installed() && app.fetchable {
        return AppState::new(
            StateKind::New,
            "its command-line tool is fetched when it's turned on",
            "The ArtCraft launcher installs only the desktop app on macOS. Turning it on downloads the matching command-line tool \
             from the app's release, checked against the release's checksums and the app's signature.",
        );
    }
    if !app.installed() {
        if !app.configured {
            return AppState::new(StateKind::NotInstalled, "", "");
        }
        // Uninstalled after it was added. Still in some AI client, it is something to fix: their
        // chats would try to start it in vain.
        let left_in: Vec<&'static str> = registered.of(&app.id).ours.iter().map(|client| client.name).collect();
        let mut state = match left_in.as_slice() {
            [] => AppState::new(StateKind::NotInstalled, "its command-line tool is gone", ""),
            clients => AppState::new(
                StateKind::NotInstalled,
                format!("its command-line tool is gone, but it is still in {}: `crafthub off {}` takes it out", clients.join(", "), app.id),
                format!("{} was uninstalled while it was on: chats in {} can't start it. Turning it off takes it out of them.", app.name, clients.join(", ")),
            ),
        };
        state.left_in = left_in;
        return state;
    }
    let summary = registered.of(&app.id);
    let occupant = if app.port == 0 { Occupant::Free } else { control::occupant(&app.id, app.port) };
    if summary.ours.is_empty() {
        return match summary.other.first() {
            Some((client, what)) => AppState::new(
                StateKind::Other,
                format!("registered by {what}"),
                format!(
                    "{} has this name registered by something other than this hub. Turning it on here replaces that (a copy is kept in the hub's backup folder).",
                    client.name
                ),
            ),
            None if !app.configured => AppState::new(StateKind::New, "installed, not added yet", "Add it to give it a port and turn it on."),
            None => {
                let running = matches!(occupant, Occupant::Ours(_));
                AppState::new(StateKind::Off, if running { "server still running" } else { "" }, "")
            }
        };
    }
    let absent: Vec<&str> = summary.missing.iter().map(|client| client.name).chain(summary.other.iter().map(|(client, _)| client.name)).collect();
    let mut state = running_state(app, occupant);
    if !absent.is_empty() {
        state.partial = Some(format!("not in {}", absent.join(", ")));
        state.missing_from = absent;
    }
    state
}

/// The state of an app that is registered: what its server is doing.
pub(super) fn running_state(app: &App, occupant: Occupant) -> AppState {
    match occupant {
        Occupant::Free => AppState::new(StateKind::Ready, "starts with the next session", "No server is running: the next client session starts it."),
        Occupant::Other(who) => {
            let tip = format!("Port {} is used by {who}. Choose another port.", app.port);
            let detail = match who {
                Stranger::App(other) => format!("by {other}"),
                who => who.to_string(),
            };
            AppState::new(StateKind::PortBusy, detail, tip)
        }
        Occupant::Ours(status) => {
            let stale = stale(app, &status);
            let open = status.live.as_ref().is_some_and(|live| live.app_open);
            let window = app.live.as_ref().is_some_and(|live| live.window.is_some());
            let mut state = match status.engine.state {
                EngineState::Ready if window && !open => AppState::new(
                    StateKind::On,
                    format!("{} · app closed, or not letting agents in", plural(status.sessions, "session", "sessions")),
                    "The app is closed, or doesn't let AI agents use its window (its Preferences › AI agents). The next command opens it if it's closed.",
                ),
                EngineState::Ready if app.live.is_some() && !open => AppState::new(
                    StateKind::On,
                    format!("{} · app closed: it opens on the next command", plural(status.sessions, "session", "sessions")),
                    "The app was closed. The next command that needs it opens it again.",
                ),
                EngineState::Ready if app.live.is_some() => {
                    let tip = match app.live.as_ref() {
                        Some(live) if live.window.is_none() => format!("Server pid {} · attached to the app on port {}", status.pid, live.control),
                        _ => format!("Server pid {} · working in the app's window, which lets agents use it", status.pid),
                    };
                    AppState::new(StateKind::On, format!("{} · app open", plural(status.sessions, "session", "sessions")), tip)
                }
                EngineState::Idle if app.live.is_some() => {
                    let (detail, tip) = if open {
                        ("app open: attaches on the next request", "The app is open; the server attaches to it on the next request.")
                    } else {
                        (
                            "opens the app when needed",
                            "The app is not open: the first command that needs it opens it. Until then, sessions list its tools from the last time.",
                        )
                    };
                    AppState::new(StateKind::Ready, detail, tip)
                }
                EngineState::Ready => {
                    let tip =
                        format!("Server pid {} · engine {} (pid {}){}", status.pid, status.engine.server, status.engine.pid, private_engines(&status, " · "));
                    AppState::new(StateKind::On, sessions_detail(&status), tip)
                }
                // The shared engine was stopped for being idle, while sessions work on private ones.
                EngineState::Idle if !status.workspaces.is_empty() => {
                    let tip = format!("The shared engine is stopped while idle; the private engines run: {}.", private_engines(&status, ""));
                    AppState::new(StateKind::On, sessions_detail(&status), tip)
                }
                // Waiting for a session, like a server that isn't running: the server is, with its
                // engine stopped to free its memory.
                EngineState::Idle => AppState::new(StateKind::Ready, "idle: starts on the next request", idle_tip(&status)),
                EngineState::Failed => AppState::new(StateKind::Error, short_error(status.engine_failure()), status.last_error.clone()),
                EngineState::Starting | EngineState::Stopped | EngineState::Unknown => AppState::new(StateKind::Starting, "the engine is getting ready", ""),
            };
            if stale {
                state.tip = format!("{} Restart it to apply the current settings.", state.tip).trim().to_string();
            }
            state.stale = stale;
            state.library = status.library.clone();
            state.status = Some(*status);
            state
        }
    }
}

/// Whether the app's running server was started with other settings or by another version.
pub fn stale(app: &App, status: &Status) -> bool {
    let expected = proc::display_command(&app.engine_command().unwrap_or_default());
    let idle_stop = app.idle_stop.map_or(0, |limit| limit.as_secs());
    let quiet_stop = app.quiet_stop.map_or(0, |limit| limit.as_secs());
    // A live server also opens the desktop app the way it was told when it started.
    let opens = app.live.is_some().then(|| proc::display_command(&app.desktop_command().unwrap_or_default()));
    let opened = status.live.as_ref().map(|live| &live.open);
    // An engine that may use any file and has no file access without folders is given every
    // drive (Windows): a USB stick or a disc coming or going changes them, which is no reason to
    // restart it and lose what it has open.
    let same = |running: &str, expected: &str| match app.every_drive_flags() {
        [] => running == expected,
        flags => without_drives(running, flags) == without_drives(expected, flags),
    };
    let same_command = same(&status.engine.command, &expected);
    let same_app = match (opened, &opens) {
        (Some(opened), Some(opens)) => same(opened, opens),
        (opened, opens) => opened.is_none() && opens.is_none(),
    };
    status.version != VERSION || !same_command || status.engine.idle_stop != idle_stop || status.engine.quiet_stop != quiet_stop || !same_app
}

/// The arguments of a command line (as [`proc::display_command`] writes one) without the drives
/// (`C:\`) given after `flags`.
fn without_drives(command: &str, flags: &[String]) -> Vec<String> {
    let mut quoted = false;
    let args = command.split(|c| {
        quoted ^= c == '"';
        c == ' ' && !quoted
    });
    let mut args = args.map(|arg| arg.trim_matches('"').to_string()).peekable();
    let drive = |arg: &String| matches!(arg.as_bytes(), [letter, b':', b'\\'] if letter.is_ascii_alphabetic());
    let mut kept = Vec::new();
    while let Some(arg) = args.next() {
        if !flags.contains(&arg) || args.next_if(drive).is_none() {
            kept.push(arg);
        }
    }
    kept
}

/// What an idle engine is, in a sentence. A server whose engine stopped with no session connected
/// exits, so the sessions that stopped sending requests are the ones it stopped for.
pub(super) fn idle_tip(status: &Status) -> String {
    let limit = if status.sessions > 0 { status.engine.quiet_stop } else { status.engine.idle_stop };
    let after = timefmt::span(Duration::from_secs(limit));
    format!("The server is running; its engine was stopped after {after} with no request, to free its memory. The next request starts it again.")
}

/// What each of these apps is doing (see [`state`]), in their order. They are asked side by side: a
/// program that isn't the hub's and has an app's port can take seconds not to answer.
pub fn states(apps: &[App], registered: &Snapshot) -> Vec<AppState> {
    thread::scope(|scope| {
        let asked: Vec<_> = apps.iter().map(|app| scope.spawn(|| state(app, registered))).collect();
        asked.into_iter().map(|state| state.join().expect("an app's state is asked without panicking")).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::app::tests::{app_with, figcraft_live};
    use serde_json::{json, Value};

    /// An app uninstalled after it was added waits with the apps not installed; one some AI client
    /// still has says which, and how to take it out, as their chats can't start it.
    #[test]
    fn an_app_uninstalled_while_on_says_which_clients_still_have_it() {
        let mut app = app_with("wordcraft", None);
        app.cli = None;
        let ours = json!({ "command": paths::hub_exe().to_string_lossy(), "args": ["connect", "wordcraft"] });
        let with = |servers: Value| servers.as_object().cloned().unwrap();
        let (desktop, codex) = (clients::get("claude-desktop").unwrap(), clients::get("codex").unwrap());

        let nowhere = Snapshot::of_servers(vec![(desktop, with(json!({}))), (codex, with(json!({ "photocraft": ours.clone() })))]);
        let gone = state(&app, &nowhere);
        assert_eq!((gone.kind, gone.detail.as_str()), (StateKind::NotInstalled, "its command-line tool is gone"));
        assert!(gone.left_in.is_empty() && !gone.is_on());

        let left = Snapshot::of_servers(vec![(desktop, with(json!({ "wordcraft": ours.clone() }))), (codex, with(json!({ "photocraft": ours })))]);
        let left_in = state(&app, &left);
        assert_eq!(left_in.kind, StateKind::NotInstalled);
        assert_eq!(left_in.left_in, ["Claude Desktop"]);
        assert_eq!(left_in.detail, "its command-line tool is gone, but it is still in Claude Desktop: `crafthub off wordcraft` takes it out");

        // Whether an app is on is known without asking its port, and is the same answer.
        app.port = 0;
        for (installed, clients, on) in [(false, &left, false), (true, &left, true), (true, &nowhere, false)] {
            app.cli = installed.then(|| vec!["wordcraft-cli".to_string()]);
            assert_eq!((is_on(&app, clients), state(&app, clients).is_on()), (on, on), "installed: {installed}");
        }
        app.cli = None;

        // Never added: nothing to say, wherever its name is.
        app.configured = false;
        let never = state(&app, &left);
        assert!(never.detail.is_empty() && never.left_in.is_empty());
    }

    #[test]
    fn an_idle_engine_is_ready_for_the_next_session() {
        let app = App {
            name: "GridCraft".into(),
            port: 7803,
            idle_stop: Some(Duration::from_secs(600)),
            quiet_stop: Some(Duration::from_secs(1800)),
            ..app_with("gridcraft", None)
        };
        let engine = control::EngineStatus {
            state: EngineState::Idle,
            command: proc::display_command(&app.engine_command().unwrap()),
            idle_stop: 600,
            quiet_stop: 1800,
            ..Default::default()
        };
        let status = Status { app: app.id.clone(), version: VERSION.into(), engine, ..Default::default() };

        let state = running_state(&app, Occupant::Ours(Box::new(status.clone())));
        assert_eq!(state.kind, StateKind::Ready);
        assert_eq!(state.kind.label(), "Ready");
        assert_eq!(state.detail, "idle: starts on the next request");
        assert!(state.tip.contains("10 minutes"), "{}", state.tip);
        assert!(!state.stale);
        assert!(state.is_on());

        // A server started before the setting changed is told to restart, like for other settings.
        let changed = App { idle_stop: Some(Duration::from_secs(1800)), ..app.clone() };
        assert!(stale(&changed, &status));
        let never = App { idle_stop: None, ..app };
        assert!(stale(&never, &status));
    }

    /// The status of a server that `app` was started with, as it would answer now.
    fn running(app: &App) -> Status {
        let engine = control::EngineStatus {
            state: EngineState::Ready,
            command: proc::display_command(&app.engine_command().unwrap()),
            idle_stop: app.idle_stop.map_or(0, |limit| limit.as_secs()),
            quiet_stop: app.quiet_stop.map_or(0, |limit| limit.as_secs()),
            ..Default::default()
        };
        let live = app.live.as_ref().map(|live| control::LiveStatus {
            control: live.control,
            open: proc::display_command(&app.desktop_command().unwrap_or_default()),
            ..Default::default()
        });
        Status { app: app.id.clone(), version: VERSION.into(), engine, live, ..Default::default() }
    }

    /// The command line with one more drive after the ones given with `flag`.
    fn with_a_drive(command: &str, flag: &str) -> String {
        let last = command.rfind(flag).unwrap_or_else(|| panic!("no {flag} in {command}"));
        format!("{}{flag} Q:\\ {}", &command[..last], &command[last..])
    }

    /// A USB stick plugged in or taken out changes the drives an app that may use any file is given,
    /// for reading and for writing: no reason to restart it and lose what it has open.
    #[test]
    fn a_drive_that_comes_or_goes_restarts_nothing() {
        let figcraft = app_with("figcraft", None);
        let mut status = running(&figcraft);
        assert!(!stale(&figcraft, &status));
        for flag in ["--automation-read-root", "--automation-write-root"] {
            status.engine.command = with_a_drive(&status.engine.command, flag);
        }
        assert!(!stale(&figcraft, &status), "{}", status.engine.command);

        // The desktop app a live server opens is given them too.
        let live = figcraft_live(None);
        let mut status = running(&live);
        assert!(!stale(&live, &status));
        let open = &mut status.live.as_mut().unwrap().open;
        *open = with_a_drive(&with_a_drive(open, "--automation-read-root"), "--automation-write-root");
        assert!(!stale(&live, &status), "{status:?}");

        // Kept to a whole drive, it is not to have the others any more.
        assert!(stale(&app_with("figcraft", Some(vec!["Q:\\".into()])), &running(&figcraft)));
        // The drive an engine saves into was chosen, or is the home folder's.
        let mut photocraft = app_with("photocraft", None);
        let mut status = running(&photocraft);
        status.engine.command = with_a_drive(&status.engine.command, "--automation-read-root");
        assert!(!stale(&photocraft, &status), "{}", status.engine.command);
        photocraft.save_root = Some("Q:\\".into());
        assert!(stale(&photocraft, &status));
    }

    #[test]
    fn the_drives_of_a_command_are_left_out() {
        let flags = ["--read".to_string(), "--write".to_string()];
        let without = |command: &str| without_drives(command, &flags);
        let before = r#""C:\Program Files\FigCraft\figcraft-cli.exe" mcp --read C:\ --read F:\ --write C:\ --write F:\"#;
        let with_usb = r#""C:\Program Files\FigCraft\figcraft-cli.exe" mcp --read C:\ --read E:\ --read F:\ --write C:\ --write E:\ --write F:\"#;
        assert_eq!(without(before), without(with_usb));
        assert_eq!(without(before), [r"C:\Program Files\FigCraft\figcraft-cli.exe", "mcp"]);
        // A folder isn't a drive, whatever its name, and another flag isn't one for files.
        assert_eq!(without(r#"x --read "C:\My --read E:\""#), ["x", "--read", r"C:\My --read E:\"]);
        assert_eq!(without("x --save F:\\"), ["x", "--save", "F:\\"]);
    }

    #[test]
    fn an_app_whose_sessions_work_on_private_engines_says_so() {
        let app = App {
            name: "VectorCraft".into(),
            port: 7802,
            idle_stop: Some(Duration::from_secs(600)),
            quiet_stop: Some(Duration::from_secs(1800)),
            ..app_with("vectorcraft", None)
        };
        let command = proc::display_command(&app.engine_command().unwrap());
        let private = |name: &str, pid: u32| control::WorkspaceStatus { name: name.into(), state: EngineState::Ready, pid, sessions: 1, ..Default::default() };
        let status = |state: EngineState, sessions: usize, workspaces: Vec<control::WorkspaceStatus>| Status {
            app: app.id.clone(),
            version: VERSION.into(),
            engine: control::EngineStatus { state, command: command.clone(), idle_stop: 600, quiet_stop: 1800, ..Default::default() },
            sessions,
            workspaces,
            ..Default::default()
        };

        let ready = running_state(&app, Occupant::Ours(Box::new(status(EngineState::Ready, 3, vec![private("w1", 4120)]))));
        assert_eq!((ready.kind, ready.detail.as_str()), (StateKind::On, "3 sessions · 1 private engine"));
        assert!(ready.tip.ends_with(" · private engines: w1 (pid 4120)"), "{}", ready.tip);

        // The shared engine stopped for being idle: the app is still on, for the private ones.
        let idle = running_state(&app, Occupant::Ours(Box::new(status(EngineState::Idle, 2, vec![private("w1", 4120), private("w2", 4388)]))));
        assert_eq!((idle.kind, idle.detail.as_str()), (StateKind::On, "2 sessions · 2 private engines"));
        assert_eq!(idle.tip, "The shared engine is stopped while idle; the private engines run: w1 (pid 4120), w2 (pid 4388).");

        let alone = running_state(&app, Occupant::Ours(Box::new(status(EngineState::Ready, 1, Vec::new()))));
        assert_eq!(alone.detail, "1 session");
    }
}
