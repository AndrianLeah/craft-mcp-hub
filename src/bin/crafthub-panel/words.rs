//! What the hub hands the panel as a type, in the panel's own words: how an app is, what a check
//! found, what has a port, what uninstalling does. Every match here says each case, so a new one
//! doesn't compile until it has its words; and they are texts of the panel's like any other, with a
//! line in each language. What another program said (an engine, the system, a settings file) passes
//! as it is.

use crate::text::sentence;
use crafthub::config::{PortOwner, ServerId};
use crafthub::control::{CheckError, Stranger};
use crafthub::doctor::{Found, Topic};
use crafthub::hub::{AppState, Files, PortConflict, StateTip};
use crafthub::linuxapp;
use crafthub::uninstall::{LeftOver, Step, Undone};
use std::time::Duration;

/// How an app is, at length: over its state in the Details, and on its card when it failed. One that
/// runs with older settings is to be restarted, whatever else is said of it.
pub fn tip(state: &AppState) -> String {
    let older = state.stale.then(|| tr!("Restart it to apply the current settings."));
    state.tip.as_ref().map(state_tip).into_iter().chain(older).collect::<Vec<_>>().join(" ")
}

fn state_tip(tip: &StateTip) -> String {
    let named = |engines: &[(String, u32)]| engines.iter().map(|(name, pid)| format!("{name} (pid {pid})")).collect::<Vec<_>>().join(", ");
    match tip {
        StateTip::ToolToFetch => {
            tr!("The ArtCraft launcher installs only the desktop app on macOS. Turning it on downloads the matching command-line tool from the app's release, checked against the release's checksums and the app's signature.")
        }
        StateTip::StillIn { app, clients } => tr!(
            "{app} was uninstalled while it was on: chats in {clients} can't start it. Turning it off takes it out of them.",
            app = app,
            clients = clients.join(", ")
        ),
        StateTip::OtherSetup { client } => tr!(
            "{client} has this name registered by something other than this hub. Turning it on here replaces that (a copy is kept in the hub's backup folder).",
            client = client
        ),
        StateTip::NotAdded => tr!("Add it to give it a port and turn it on."),
        StateTip::StartsWithSession => tr!("No server is running: the next chat starts it."),
        StateTip::PortUsed { port, by } => tr!("Port {port} is used {by}. Choose another port.", port = port, by = used_by(by)),
        StateTip::WindowClosed => {
            tr!("The app is closed, or doesn't let AI agents use its window (its Preferences › AI agents). The next command opens it if it's closed.")
        }
        StateTip::AppClosed => tr!("The app was closed. The next command that needs it opens it again."),
        StateTip::Attached { server, control } => tr!("Server pid {pid} · attached to the app on port {port}", pid = server, port = control),
        StateTip::InWindow { server } => tr!("Server pid {pid} · working in the app's window, which lets agents use it", pid = server),
        StateTip::AttachesNext => tr!("The app is open; the server attaches to it on the next request."),
        StateTip::OpensApp => {
            tr!("The app is not open: the first command that needs it opens it. Until then, chats list its tools from the last time.")
        }
        StateTip::Running { server, engine, pid, private } => {
            let engine = format!("{engine} (pid {pid})");
            if private.is_empty() {
                tr!("Server pid {pid} · engine {engine}", pid = server, engine = engine)
            } else {
                tr!("Server pid {pid} · engine {engine} · private engines: {private}", pid = server, engine = engine, private = named(private))
            }
        }
        StateTip::OnlyPrivate(private) => {
            tr!("The shared engine is stopped while idle; the private engines run: {engines}.", engines = named(private))
        }
        StateTip::Idle(after) => tr!(
            "The server is running; its engine was stopped after {after} with no request, to free its memory. The next request starts it again.",
            after = limit(*after)
        ),
        StateTip::Failed(why) => why.clone(),
    }
}

/// What a line of a diagnosis is about.
pub fn topic(topic: Topic) -> String {
    match topic {
        Topic::Program => tr!("Program"),
        Topic::App => tr!("App"),
        Topic::Files => tr!("Files"),
        Topic::Port(port) => tr!("Port {port}", port = port),
        Topic::Server => tr!("Server"),
        Topic::Engine => tr!("Engine"),
        Topic::Settings => tr!("Settings"),
        Topic::Client(name) => name.to_string(),
        Topic::Clients => tr!("AI assistants"),
    }
}

/// What a check of a diagnosis found, in a few words.
pub fn found(found: &Found) -> String {
    match found {
        Found::Tool(tool) => tool.clone(),
        Found::NoTool => tr!("not found"),
        Found::ToolToFetch => tr!("downloaded when you turn it on"),
        Found::Open { port } => tr!("open, on control port {port}", port = port),
        Found::OpenToAgents => tr!("open, and lets agents use its window"),
        Found::ClosedToAgents => tr!("open, but not letting agents in"),
        Found::NotOpen => tr!("not open: the first command opens it"),
        Found::NoDesktopApp { control: Some(port) } => tr!("not found: open it yourself with --control {port}", port = port),
        Found::NoDesktopApp { control: None } => tr!("not found: open it yourself"),
        Found::Files(allowed) => files(allowed),
        Found::AnyFile => tr!("it can't be limited to a folder"),
        Found::PortUsed(Stranger::App(app)) => tr!("used by the server of {app}", app = app),
        Found::PortUsed(by) => tr!("used {by}", by = used_by(by)),
        Found::Running { port, for_secs } => tr!("running on port {port}, for {time}", port = port, time = so_far(*for_secs)),
        Found::NotRunning { starts_with_session: true } => tr!("not running: the next chat starts it"),
        Found::NotRunning { starts_with_session: false } => tr!("not running"),
        Found::NoPort => tr!("not running: it can't start on a busy port"),
        Found::Ready { tools, in_app: false } => trn!("ready, with 1 tool", "ready, with {n} tools", *tools),
        Found::Ready { tools, in_app: true } => trn!("ready, with 1 tool, and reaches the app", "ready, with {n} tools, and reaches the app", *tools),
        Found::Waiting => tr!("starts with the first command"),
        Found::Idle => tr!("idle: starts on the next request"),
        Found::AppRefuses(why) => tr!("ready, but the app refuses its calls: {why}", why = why),
        Found::NoAnswer(why) => tr!("doesn't answer: {why}", why = check_error(why)),
        Found::NoStart(why) => tr!("doesn't start: {why}", why = why),
        Found::OldSettings => tr!("it runs with older settings"),
        Found::NoClient => tr!("none is on"),
        Found::Added => tr!("has it"),
        Found::NotAdded => tr!("doesn't have it"),
        Found::HubElsewhere(hub) => tr!("starts the hub at {hub}", hub = hub),
        Found::OtherServer(what) => tr!("has another server by this name ({what})", what = what),
        Found::Unread => tr!("its settings can't be read"),
    }
}

/// The files an app's engine may use, in a few words.
fn files(files: &Files) -> String {
    let what = match files.folders.as_slice() {
        [] if files.every_drive => match &files.drive {
            Some(drive) => tr!("any file on {drive}", drive = drive),
            None => tr!("any file on this computer's drives"),
        },
        [] => tr!("any file you can open"),
        folders => tr!("only {folders}", folders = folders.join(", ")),
    };
    match &files.save {
        Some(folder) if files.folders.len() != 1 => tr!("{files}; it saves only into {folder}", files = what, folder = folder),
        _ => what,
    }
}

/// Who has a port, after "used".
fn used_by(who: &Stranger) -> String {
    match who {
        Stranger::App(app) => tr!("by the hub server of {app}", app = app),
        Stranger::Silent => tr!("by a program that does not answer"),
        Stranger::System => tr!("by the system, which keeps it for itself"),
        Stranger::OtherHub => tr!("by a hub server started from another hub folder (its token differs)"),
        Stranger::Program => tr!("by another program"),
    }
}

/// Why an app's server didn't pass a check, to go on a sentence with.
pub fn check_error(why: &CheckError) -> String {
    match why {
        CheckError::NotRunning { port } => tr!("no server is running on port {port}", port = port),
        CheckError::PortUsed { port, by } => tr!("port {port} is used {by}", port = port, by = used_by(by)),
        CheckError::Unreachable { port } => tr!("the program on port {port} does not answer", port = port),
        CheckError::NoAnswer { to } => tr!("no answer to {request}", request = to),
        CheckError::TokenRefused => tr!("the server refused the hub token"),
        CheckError::Failed(why) => why.clone(),
    }
}

/// A failed check in a few words, for the card. The whole answer goes in its tooltip.
pub fn check_in_short(why: &CheckError, took: Duration) -> String {
    match why {
        CheckError::NoAnswer { .. } | CheckError::Unreachable { .. } => tr!("no answer in {seconds} s", seconds = took.as_secs().max(1)),
        CheckError::NotRunning { .. } => tr!("not running"),
        CheckError::PortUsed { port, .. } => tr!("port {port} is taken", port = port),
        CheckError::TokenRefused => tr!("refused the hub's token"),
        CheckError::Failed(why) => why.clone(),
    }
}

/// Why a port can't be an app's.
pub fn port_conflict(conflict: &PortConflict) -> String {
    match conflict {
        PortConflict::Reserved(port) => tr!("Port {port} is reserved by the system: use 1024 or higher.", port = port),
        PortConflict::Given { port, to: PortOwner::Server(server) } => tr!("Port {port} is already given to {app}.", port = port, app = server),
        PortConflict::Given { port, to: PortOwner::Desktop(app) } => {
            let live = ServerId { app: app.clone(), live: true };
            tr!("Port {port} is already given to the desktop app of {live} (its control port).", port = port, live = live)
        }
        PortConflict::Used { port, by } => tr!("Port {port} is already used {by}.", port = port, by = used_by(by)),
    }
}

/// What uninstalling does step by step, a line each and the apps in one. `clients` are those the
/// apps are taken out of.
pub fn uninstall_steps(steps: &[Step], clients: &[&str]) -> Vec<String> {
    let turned_off = |step: &&Step| matches!(step, Step::TurnOff { .. });
    let set_up: Vec<&str> =
        steps.iter().filter_map(|step| if let Step::TurnOff { name, set_up: true, .. } = step { Some(name.as_str()) } else { None }).collect();
    let apps = if !set_up.is_empty() {
        Some(tr!("Turn off {apps} and take them out of every AI assistant", apps = set_up.join(", ")))
    } else if !steps.iter().any(|step| turned_off(&step)) {
        None
    } else if clients.is_empty() {
        Some(tr!("Turn off every app the hub knows, as its settings can't be read to tell which are on, and take them out of every AI assistant"))
    } else {
        let assistants = clients.join(", ");
        Some(tr!(
            "Turn off every app the hub knows, as its settings can't be read to tell which are on, and take them out of {assistants}",
            assistants = assistants
        ))
    };
    apps.into_iter().chain(steps.iter().filter_map(uninstall_step)).collect()
}

/// A step of uninstalling. Turning an app off has no line of its own.
fn uninstall_step(step: &Step) -> Option<String> {
    Some(match step {
        Step::TurnOff { .. } => return None,
        Step::DeleteApp(path) | Step::DeleteProgram(path) => tr!("Delete {path}", path = path.display()),
        Step::DeleteMenuEntry => {
            tr!("Delete the app menu entry ({file}) and its icons ({icons})", file = linuxapp::desktop_file().display(), icons = linuxapp::icon_files())
        }
        Step::DeleteShortcut(path) => tr!("Delete the Start menu shortcut ({path})", path = path.display()),
        Step::LeavePrograms(folder) => {
            tr!("Leave the programs in {folder} for you to delete: a program can't delete itself while it runs", folder = folder.display())
        }
        Step::DeleteHubFiles { home, keep_settings: None } => {
            tr!("Delete {folder} (settings, access token, logs, backups, downloaded tools)", folder = home.display())
        }
        Step::DeleteHubFiles { home, keep_settings: Some(_) } => {
            tr!("Delete {folder} (access token, logs, backups, downloaded tools), and keep config.toml, which can't be read", folder = home.display())
        }
    })
}

/// Why a step of uninstalling couldn't be done.
pub fn undone(why: &Undone) -> String {
    match why {
        Undone::TurnOff(error) => sentence(&error.to_string()),
        Undone::Delete { path, why } => tr!("Could not delete {path}: {why}", path = path.display(), why = why),
        Undone::KeepSettings(why) => tr!("{why}: it may name custom apps still in an AI assistant", why = why),
        Undone::Other(why) => sentence(why),
    }
}

/// What is left to delete by hand once the hub is gone. (The panel's fonts have no arrow for the
/// way there.)
pub fn left_over(left: &LeftOver) -> String {
    let folder = left.folder.display();
    match &left.programs {
        None => tr!(
            "Delete {folder} once this window is closed, and take it out of your PATH (Settings, then \"Edit environment variables for your account\").",
            folder = folder
        ),
        Some(programs) => {
            let programs: Vec<String> = programs.iter().map(|program| program.display().to_string()).collect();
            tr!(
                "Delete {programs} once this window is closed, and take {folder} out of your PATH if nothing else there needs it (Settings, then \"Edit environment variables for your account\").",
                programs = crate::text::and_list(&programs.iter().map(String::as_str).collect::<Vec<_>>()),
                folder = folder
            )
        }
    }
}

/// A limit: "10 minutes", "90 seconds".
fn limit(time: Duration) -> String {
    match time.as_secs() {
        seconds if seconds >= 60 && seconds.is_multiple_of(60) => minutes(seconds / 60),
        seconds => trn!("1 second", "{n} seconds", seconds as usize),
    }
}

/// How long something has lasted, about: "a minute", "5 minutes", "2 hours", "3 days".
fn so_far(seconds: u64) -> String {
    match seconds {
        0..120 => tr!("a minute"),
        120..7200 => minutes(seconds / 60),
        7200..172_800 => trn!("1 hour", "{n} hours", (seconds / 3600) as usize),
        _ => trn!("1 day", "{n} days", (seconds / 86_400) as usize),
    }
}

fn minutes(n: u64) -> String {
    trn!("1 minute", "{n} minutes", n as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang;

    fn owned(text: &str) -> String {
        text.to_string()
    }

    /// Whoever can have a port.
    fn everyone() -> [Stranger; 5] {
        [Stranger::App(owned("wordcraft")), Stranger::Silent, Stranger::System, Stranger::OtherHub, Stranger::Program]
    }

    /// Every explanation of a state but what an engine says itself.
    fn tips() -> Vec<StateTip> {
        let private = || vec![(owned("w1"), 43), (owned("w2"), 44)];
        let mut tips = vec![
            StateTip::ToolToFetch,
            StateTip::StillIn { app: owned("WordCraft"), clients: vec!["Codex", "Cursor"] },
            StateTip::OtherSetup { client: "Codex" },
            StateTip::NotAdded,
            StateTip::StartsWithSession,
            StateTip::WindowClosed,
            StateTip::AppClosed,
            StateTip::Attached { server: 41, control: 7701 },
            StateTip::InWindow { server: 41 },
            StateTip::AttachesNext,
            StateTip::OpensApp,
            StateTip::Running { server: 41, engine: owned("photocraft 0.23.1"), pid: 42, private: Vec::new() },
            StateTip::Running { server: 41, engine: owned("photocraft 0.23.1"), pid: 42, private: private() },
            StateTip::OnlyPrivate(private()),
        ];
        tips.extend([600, 60, 90, 1].map(|seconds| StateTip::Idle(Duration::from_secs(seconds))));
        tips.extend(everyone().map(|by| StateTip::PortUsed { port: 7801, by }));
        tips
    }

    fn check_errors() -> Vec<CheckError> {
        let mut errors = vec![CheckError::NotRunning { port: 7801 }, CheckError::Unreachable { port: 7801 }, CheckError::TokenRefused];
        errors.push(CheckError::NoAnswer { to: owned("tools/list") });
        errors.extend(everyone().map(|by| CheckError::PortUsed { port: 7801, by }));
        errors
    }

    /// Everything a check can find but a tool's own name.
    fn founds() -> Vec<Found> {
        let files = |folders: &[&str], every_drive: bool, drive: Option<&str>, save: Option<&str>| {
            Found::Files(Files { folders: folders.iter().map(|folder| owned(folder)).collect(), every_drive, drive: drive.map(owned), save: save.map(owned) })
        };
        let mut founds = vec![
            Found::NoTool,
            Found::ToolToFetch,
            Found::Open { port: 7705 },
            Found::OpenToAgents,
            Found::ClosedToAgents,
            Found::NotOpen,
            Found::NoDesktopApp { control: Some(7705) },
            Found::NoDesktopApp { control: None },
            files(&[], false, None, None),
            files(&[], true, None, None),
            files(&[], true, Some("C:"), None),
            files(&[], true, None, Some("D:/x")),
            files(&["D:/x"], false, None, Some("D:/x")),
            files(&["D:/x", "D:/y"], false, None, Some("D:/x")),
            Found::AnyFile,
            Found::NotRunning { starts_with_session: true },
            Found::NotRunning { starts_with_session: false },
            Found::NoPort,
            Found::Ready { tools: 1, in_app: false },
            Found::Ready { tools: 24, in_app: false },
            Found::Ready { tools: 1, in_app: true },
            Found::Ready { tools: 24, in_app: true },
            Found::Waiting,
            Found::Idle,
            Found::AppRefuses(owned("no window")),
            Found::NoStart(owned("no licence")),
            Found::OldSettings,
            Found::NoClient,
            Found::Added,
            Found::NotAdded,
            Found::HubElsewhere(owned("D:/crafthub.exe")),
            Found::OtherServer(owned("node x.js")),
            Found::Unread,
        ];
        founds.extend(everyone().map(Found::PortUsed));
        founds.extend([3, 300, 7300, 300_000].map(|for_secs| Found::Running { port: 7801, for_secs }));
        founds.extend(check_errors().into_iter().map(Found::NoAnswer));
        founds
    }

    /// What uninstalling can do, leave undone and leave behind.
    fn uninstalling() -> Vec<String> {
        let turn_off = |set_up| Step::TurnOff { id: owned("photocraft"), name: owned("PhotoCraft"), set_up };
        let steps = [
            Step::DeleteApp("x".into()),
            Step::DeleteMenuEntry,
            Step::DeleteShortcut("x".into()),
            Step::DeleteProgram("x".into()),
            Step::LeavePrograms("x".into()),
            Step::DeleteHubFiles { home: "x".into(), keep_settings: None },
            Step::DeleteHubFiles { home: "x".into(), keep_settings: Some(owned("why")) },
        ];
        let mut said = uninstall_steps(&steps, &[]);
        for (set_up, clients) in [(true, vec!["Codex"]), (false, vec!["Codex"]), (false, Vec::new())] {
            said.extend(uninstall_steps(&[turn_off(set_up), turn_off(set_up)], &clients));
        }
        said.extend([undone(&Undone::Delete { path: "x".into(), why: owned("in use") }), undone(&Undone::KeepSettings(owned("it is odd")))]);
        said.extend([None, Some(vec!["a".into(), "b".into()])].map(|programs| left_over(&LeftOver { folder: "x".into(), programs })));
        said
    }

    /// Everything the panel says for the hub's own types.
    fn everything() -> Vec<String> {
        let mut said: Vec<String> = tips().iter().map(state_tip).collect();
        said.extend(founds().iter().map(found));
        said.extend(check_errors().iter().flat_map(|why| [check_error(why), check_in_short(why, Duration::from_secs(10))]));
        said.extend(uninstalling());
        said
    }

    /// In the language of the panel, whatever the hub hands it: a sentence of the hub's reworded, or
    /// one put together from others, used to be shown in English among the Italian ones.
    #[test]
    fn whatever_the_hub_hands_the_panel_is_said_in_italian() {
        crate::ui_tests::alone_in("words::tests::whatever_the_hub_hands_the_panel_is_said_in_italian", None, || {
            let english = everything();
            lang::choose("it");
            for (english, italian) in english.iter().zip(everything()) {
                assert_ne!(*english, italian);
            }
            let said = |who: Stranger| found(&Found::PortUsed(who));
            assert_eq!(said(Stranger::Program), "usata da un altro programma");
            assert_eq!(said(Stranger::System), "usata dal sistema, che la tiene per sé");
            let older = AppState { stale: true, tip: Some(StateTip::AppClosed), ..demo_state() };
            assert_eq!(tip(&older), "L'app è stata chiusa. La riapre il prossimo comando che ne ha bisogno. Riavviala per applicare le impostazioni attuali.");
        });
    }

    fn demo_state() -> AppState {
        crate::demo::shared(crate::demo::Scene::Main).rows.remove(0).state
    }

    /// What another program says is no text of the panel's: it is shown as it came.
    #[test]
    fn what_another_program_says_is_kept() {
        assert_eq!(state_tip(&StateTip::Failed(owned("no licence"))), "no licence");
        assert_eq!(found(&Found::Tool(owned("photocraft-cli 0.23.1"))), "photocraft-cli 0.23.1");
        assert_eq!(check_error(&CheckError::Failed(owned("no licence"))), "no licence");
        assert_eq!(undone(&Undone::Other(owned("the disk is full"))), "The disk is full");
    }

    #[test]
    fn a_state_with_older_settings_says_what_to_do_about_them() {
        let said = |stale: bool, tip: Option<StateTip>| super::tip(&AppState { stale, tip, ..demo_state() });
        assert_eq!(said(false, None), "");
        assert_eq!(said(false, Some(StateTip::StartsWithSession)), "No server is running: the next chat starts it.");
        assert_eq!(said(true, None), "Restart it to apply the current settings.");
        assert_eq!(
            said(true, Some(StateTip::InWindow { server: 41 })),
            "Server pid 41 · working in the app's window, which lets agents use it Restart it to apply the current settings."
        );
    }

    #[test]
    fn says_how_long_in_words() {
        assert_eq!([30, 5 * 60, 2 * 3600, 3 * 86_400].map(so_far), ["a minute", "5 minutes", "2 hours", "3 days"]);
        assert_eq!([600, 60, 90, 1].map(|seconds| limit(Duration::from_secs(seconds))), ["10 minutes", "1 minute", "90 seconds", "1 second"]);
    }
}
