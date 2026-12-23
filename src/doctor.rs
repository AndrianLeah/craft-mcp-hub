//! `crafthub doctor <app>`: everything between the client and the engine, checked in order, with
//! what to do about what is wrong.
//!
//! The same checks give the report the command line prints and, for the control panel, a list of
//! [`Check`]s: each with how it came out, what was found in a few words, and its one-click fix.

use crate::catalog::Catalog;
use crate::clients::{self, Registration};
use crate::config::Config;
use crate::control::{self, EngineState, Occupant, Stranger};
use crate::hub::{self, App, Hub};
use crate::rpc::clip;
use crate::status::EngineFailure;
use crate::{agent_link, fetch, logger, paths, proc, timefmt};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How a check came out. The report marks them `[OK]`, `[!!]`, `[XX]`, `[--]`, `[??]` and `[..]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Ok,
    /// Works, but worth knowing about.
    Warn,
    Fail,
    /// Not there, or not running, which may be as it should.
    Off,
    /// Could not be found out.
    Unknown,
    /// Still going.
    Pending,
}

/// What a check is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Program,
    /// A live server's desktop app.
    App,
    Files,
    /// The port, when something else has it.
    Port,
    Server,
    Engine,
    /// The server runs with other settings than the hub's.
    Settings,
    Client,
}

/// The one click that fixes a check that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fix {
    /// Move the app to this free port.
    Port(u16),
    /// Restart its server.
    Restart,
    /// Turn it on, which registers it with every enabled client.
    TurnOn,
}

/// One line of the checklist the panel shows.
#[derive(Debug, Clone)]
pub struct Check {
    pub topic: Topic,
    /// What the line is called: "Program", "Port 7802", a client's name.
    pub name: String,
    pub mark: Mark,
    /// What was found, in a few words.
    pub found: String,
    pub fix: Option<Fix>,
}

impl Check {
    fn new(topic: Topic, name: impl Into<String>, mark: Mark, found: impl Into<String>) -> Check {
        Check { topic, name: name.into(), mark, found: found.into(), fix: None }
    }

    fn fix(self, fix: Fix) -> Check {
        Check { fix: Some(fix), ..self }
    }
}

/// What the doctor found about an app.
pub struct Diagnosis {
    /// In the order the panel lists them: the program, its files, the port, server and engine,
    /// then each enabled client.
    pub checks: Vec<Check>,
    /// The whole report, as `crafthub doctor` prints it.
    pub report: String,
}

/// The checklist's lines before the checks run, by topic and name: what the panel shows as waiting.
/// For this app, if the hub knows it, and the enabled clients' names.
pub fn planned<'a>(app: Option<&App>, clients: impl Iterator<Item = &'a str>) -> Vec<(Topic, String)> {
    let mut lines = vec![(Topic::Program, "Program".to_string())];
    if app.is_some_and(|app| app.live.is_some()) {
        lines.push((Topic::App, "App".to_string()));
    }
    lines.push((Topic::Files, "Files".to_string()));
    if app.is_some_and(|app| app.installed()) {
        lines.extend([(Topic::Server, "Server".to_string()), (Topic::Engine, "Engine".to_string())]);
    }
    lines.extend(clients.map(|name| (Topic::Client, name.to_string())));
    lines
}

/// The tool the doctor calls to see that a live server's engine reaches the open app: the apps
/// that drive their window have it, and it only reads.
const REACH_TOOL: &str = "agent_folders";

/// Where Claude Code keeps its per-project MCP logs.
fn claude_log_base() -> PathBuf {
    if cfg!(windows) {
        paths::cache_dir().join("claude-cli-nodejs").join("Cache")
    } else {
        paths::cache_dir().join("claude-cli-nodejs")
    }
}

struct LoggedError {
    time: String,
    cwd: String,
    text: String,
}

/// What Claude Code logged as errors for this server in the last 24 hours, newest first.
fn claude_errors(app: &str, max: usize) -> Vec<LoggedError> {
    let since = SystemTime::now() - Duration::from_secs(24 * 3600);
    let mut found = Vec::new();
    for project in fs::read_dir(claude_log_base()).into_iter().flatten().flatten() {
        let logs = project.path().join(format!("mcp-logs-{app}"));
        for file in fs::read_dir(logs).into_iter().flatten().flatten() {
            let recent = file.metadata().and_then(|m| m.modified()).is_ok_and(|modified| modified > since);
            if !recent {
                continue;
            }
            for line in fs::read_to_string(file.path()).unwrap_or_default().lines().filter(|l| l.contains("\"error\"")) {
                let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
                let field = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
                let text = field("error");
                // Claude logs the engines' informational stderr as errors too.
                let noise = ["Connection failed (CONNECTION_CLOSED)", "opened library", "serving MCP", "MCP server on stdio", "MCP server ("];
                if text.is_empty() || noise.iter().any(|n| text.contains(n)) {
                    continue;
                }
                found.push(LoggedError { time: field("timestamp"), cwd: field("cwd"), text });
            }
        }
    }
    found.sort_by(|a, b| b.time.cmp(&a.time));
    found.truncate(max);
    found
}

pub fn report(id: &str) -> String {
    diagnose(id, |_| {}).report
}

/// Checks the app, telling `progress` each time more of the checklist is known.
pub fn diagnose(id: &str, mut progress: impl FnMut(&[Check])) -> Diagnosis {
    let hub = Hub::load();
    let Some(app) = hub.app(id) else {
        return Diagnosis { checks: Vec::new(), report: format!("`{id}` is not an app the hub knows. `crafthub list` shows them.") };
    };
    let mut checks = Vec::new();
    let mut todo: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    out.push(format!("DIAGNOSIS  {}  ·  {} UTC", app.name, timefmt::utc(timefmt::now_secs())));
    out.push(String::new());

    catalog(&hub.catalog, &mut out, &mut todo);
    program(&app, &mut out, &mut checks, &mut todo);
    desktop(&app, &mut out, &mut checks, &mut todo);
    progress(&checks);
    files(&app, &mut out, &mut checks);
    progress(&checks);
    // The report has the clients before the server; the checklist has them last.
    let mut client_checks = Vec::new();
    let registered = client(&app, &mut out, &mut client_checks, &mut todo);
    let tail = server(&app, registered, &mut out, &mut checks, &mut todo, &mut progress);
    checks.extend(client_checks);
    progress(&checks);

    if !tail.is_empty() {
        out.push(String::new());
        out.push("Last lines from the engine:".to_string());
        out.extend(tail.iter().rev().take(8).rev().map(|line| format!("   {line}")));
    }

    out.push(String::new());
    let errors = claude_errors(&app.id, 6);
    if errors.is_empty() {
        out.push("Claude Code logged no errors for this server in the last 24 hours.".to_string());
    } else {
        out.push("Errors Claude Code logged in the last 24 hours (older ones may be fixed already):".to_string());
        for error in errors {
            let text: String = error.text.split_whitespace().collect::<Vec<_>>().join(" ");
            out.push(format!("   {}  {}", error.time.get(5..16).unwrap_or(&error.time).replace('T', " "), clip(&text, 260)));
            if !error.cwd.is_empty() {
                out.push(format!("                session in {}", error.cwd));
            }
        }
    }

    out.push(String::new());
    out.push("What to do:".to_string());
    if todo.is_empty() {
        out.push("   • Nothing: all is well. Client sessions opened from now on connect to this server.".to_string());
    } else {
        out.extend(todo.iter().map(|t| format!("   • {t}")));
    }
    out.push("   • A client session that was open while a server was not working must be restarted to reconnect.".to_string());
    out.push(String::new());
    out.push(format!("Server log: {}", logger::server_log(&app.id).display()));
    Diagnosis { checks, report: out.join("\n") }
}

/// For a live server: the desktop app it opens, and whether it is open.
fn desktop(app: &App, out: &mut Vec<String>, checks: &mut Vec<Check>, todo: &mut Vec<String>) {
    let Some(live) = &app.live else { return };
    if let Some(dirs) = &live.window {
        return window(app, dirs, out, checks, todo);
    }
    let open = control::port_in_use(live.control);
    match (&live.desktop, open) {
        (_, true) => {
            out.push(format!("[OK]  App       open: something listens on its control port {}", live.control));
            checks.push(Check::new(Topic::App, "App", Mark::Ok, format!("open, on control port {}", live.control)));
        }
        (Some(_), false) => {
            out.push(format!(
                "[--]  App       not open: the first command that needs it opens it as {}",
                proc::display_command(&app.desktop_command().unwrap_or_default())
            ));
            checks.push(Check::new(Topic::App, "App", Mark::Off, "not open: the first command opens it"));
        }
        (None, false) => {
            out.push("[!!]  App       not open, and its desktop app was not found next to its command-line tool, so the server can't open it".to_string());
            let name = &live.base_name;
            todo.push(format!(
                "Open {name} yourself with `--control {}` (in the ArtCraft launcher: its launch options), or tell the hub where it is: crafthub add {} --app <path>.",
                live.control, live.base
            ));
            checks.push(Check::new(Topic::App, "App", Mark::Warn, format!("not found: open it yourself with --control {}", live.control)));
        }
    }
    if live.desktop.is_some() || open {
        out.push(format!("      Opened by hand, it must be given `--control {}`, and the folders it may use.", live.control));
    }
}

/// For a live server whose tool has the agent link: whether the app's window lets agents use it.
fn window(app: &App, dirs: &[PathBuf], out: &mut Vec<String>, checks: &mut Vec<Check>, todo: &mut Vec<String>) {
    let Some(live) = &app.live else { return };
    let name = &live.base_name;
    let running = live
        .desktop
        .as_ref()
        .and_then(|desktop| desktop.first())
        .and_then(|program| Path::new(program).file_name())
        .is_some_and(|file| proc::is_running(&file.to_string_lossy()));
    match agent_link::window_port(dirs) {
        Some(port) => {
            out.push(format!("[OK]  App       open, and its window lets agents use it (port {port})"));
            checks.push(Check::new(Topic::App, "App", Mark::Ok, "open, and lets agents use its window"));
        }
        None if running => {
            out.push("[!!]  App       open, but its window doesn't let agents use it: the server's commands are refused until it does".to_string());
            todo.push(agent_link::consent_steps(name));
            checks.push(Check::new(Topic::App, "App", Mark::Warn, "open, but not letting agents in"));
        }
        None if live.desktop.is_some() => {
            out.push(format!(
                "[--]  App       not open: the first command that needs it opens it as {}",
                proc::display_command(&app.desktop_command().unwrap_or_default())
            ));
            out.push(format!("      Its window must let agents use it: {name} › Preferences › AI agents › Let AI agents use this window."));
            checks.push(Check::new(Topic::App, "App", Mark::Off, "not open: the first command opens it"));
        }
        None => {
            out.push("[!!]  App       not open, and its desktop app was not found next to its command-line tool, so the server can't open it".to_string());
            todo.push(format!("Open {name} yourself, or tell the hub where it is: crafthub add {} --app <path>.", live.base));
            checks.push(Check::new(Topic::App, "App", Mark::Warn, "not found: open it yourself"));
        }
    }
}

/// Reports which files the engine may use: it applies whether or not a server is running.
fn files(app: &App, out: &mut Vec<String>, checks: &mut Vec<Check>) {
    match app.files() {
        // The default, or chosen on purpose: reported, but not listed as something to fix.
        Some(files) if files.any() => {
            out.push(format!(
                "[!!]  Files     {}: an AI client can have it open or save any file you can (crafthub root {} <folder> restricts it)",
                files.describe(),
                app.id
            ));
            checks.push(Check::new(Topic::Files, "Files", Mark::Warn, files.describe()));
        }
        Some(files) => {
            out.push(format!("[OK]  Files     {}", files.describe()));
            checks.push(Check::new(Topic::Files, "Files", Mark::Ok, files.describe()));
        }
        None if app.live.is_some() => {
            out.push("[--]  Files     this desktop app can't be opened restricted to a folder: an AI client can have it use any file you can".to_string());
            checks.push(Check::new(Topic::Files, "Files", Mark::Off, "it can't be limited to a folder"));
        }
        None => {
            out.push("[--]  Files     this engine can't be restricted to a folder: an AI client can have it use any file you can".to_string());
            checks.push(Check::new(Topic::Files, "Files", Mark::Off, "it can't be limited to a folder"));
        }
    }
}

/// Which copy of the app catalog the hub uses, which tells it what the app's program is called; and
/// what it passed over, with why. With a signed copy in use there is nothing to do about that.
fn catalog(catalog: &Catalog, out: &mut Vec<String>, todo: &mut Vec<String>) {
    let no_good_copy = !catalog.signed && !catalog.skipped.is_empty();
    let mark = if no_good_copy { "[!!]" } else { "[OK]" };
    out.push(format!("{mark}  Catalog   {}", catalog.source));
    out.extend(catalog.skipped.iter().map(|skipped| format!("                {skipped}")));
    if no_good_copy {
        todo.push("Fetch a signed copy of the app catalog: crafthub catalog --update.".to_string());
    }
}

fn program(app: &App, out: &mut Vec<String>, checks: &mut Vec<Check>, todo: &mut Vec<String>) {
    match &app.cli {
        Some(cli) => {
            let (program, prefix) = cli.split_first().expect("a found tool has a program");
            let args: Vec<String> = prefix.iter().cloned().chain(["--version".to_string()]).collect();
            let version = proc::run(Path::new(program), &args).text.lines().next().unwrap_or("").to_string();
            out.push(format!("[OK]  Program   {}  ({})", proc::display_command(cli), clip(&version, 60)));
            // The version's first words ("photocraft-cli 0.23.1"), else the program's name.
            let short = version.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
            let name = Path::new(program).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            checks.push(Check::new(Topic::Program, "Program", Mark::Ok, if short.is_empty() { name } else { short }));
            fetched_by_hub(app, out);
        }
        None if app.fetchable => {
            out.push(format!("[--]  Program   not downloaded yet: the ArtCraft launcher installs only the desktop app on macOS, and the hub fetches {}'s command-line tool when it is turned on", app.name));
            todo.push(format!("Turn it on, or fetch its tool now: crafthub tools {}.", app.id));
            checks.push(Check::new(Topic::Program, "Program", Mark::Off, "downloaded when you turn it on"));
        }
        None => {
            out.push(format!("[XX]  Program   the command-line tool of {} was not found", app.name));
            todo.push(format!(
                "Install or update {} (the ArtCraft launcher does it). If it is a portable app, or installed somewhere unusual, tell the hub the folder it is in: crafthub app-folders add <folder>.",
                app.name
            ));
            checks.push(Check::new(Topic::Program, "Program", Mark::Fail, "not found"));
        }
    }
}

/// For a tool the hub downloaded: which version, and whether it matches the desktop app.
fn fetched_by_hub(app: &App, out: &mut Vec<String>) {
    let hub = Hub::load();
    let Some(listed) = hub.listed(&app.id) else { return };
    let Some(fetched) = fetch::fetched_version(listed) else { return };
    if !app.cli.as_deref().is_some_and(fetch::is_ours) {
        return;
    }
    match fetch::desktop_version(listed) {
        Some(desktop) if desktop != fetched => out.push(format!(
            "[--]  Update    downloaded tool {fetched}, desktop app {desktop}: the server updates it by itself and switches once no session is connected"
        )),
        _ => out.push(format!("[OK]  Update    downloaded by the hub ({fetched}, same as the desktop app); it follows the app's updates by itself")),
    }
}

/// Reports the registration in each enabled AI client. Returns whether this hub's bridge is
/// registered in at least one.
fn client(app: &App, out: &mut Vec<String>, checks: &mut Vec<Check>, todo: &mut Vec<String>) -> bool {
    let enabled = clients::enabled(&Config::load());
    if enabled.is_empty() {
        out.push("[--]  Client    no AI client is enabled".to_string());
        todo.push(hub::no_client_hint());
        checks.push(Check::new(Topic::Client, "AI clients", Mark::Off, "none is on"));
        return false;
    }
    let mut registered = false;
    let mut turn_on = false;
    for client in enabled {
        match client.registered().map(|servers| clients::registration(&servers, &app.id)) {
            None => {
                out.push(format!("[??]  Client    {}: its settings ({}) could not be read", client.name, client.settings_file().display()));
                checks.push(Check::new(Topic::Client, client.name, Mark::Unknown, "its settings can't be read"));
            }
            Some(Registration::Ours) => {
                out.push(format!("[OK]  Client    {}: registered, sessions connect to port {}", client.name, app.port));
                checks.push(Check::new(Topic::Client, client.name, Mark::Ok, "has it"));
                registered = true;
            }
            Some(Registration::Missing) => {
                out.push(format!("[--]  Client    {}: not registered", client.name));
                checks.push(Check::new(Topic::Client, client.name, Mark::Off, "doesn't have it").fix(Fix::TurnOn));
                turn_on = true;
            }
            Some(Registration::Other(what)) => {
                out.push(format!("[!!]  Client    {}: `{}` is registered by something else ({what})", client.name, app.id));
                checks.push(Check::new(Topic::Client, client.name, Mark::Warn, format!("has another server by this name ({what})")).fix(Fix::TurnOn));
                turn_on = true;
            }
        }
    }
    if turn_on {
        todo.push(format!("Turn it on to register it in every enabled client: crafthub on {}.", app.id));
    }
    registered
}

/// How long ago, in words: "a minute", "5 minutes", "2 hours", "3 days".
fn spoken(since: u64) -> String {
    let seconds = timefmt::now_secs().saturating_sub(since);
    let (n, one, many) = match seconds {
        0..120 => return "a minute".to_string(),
        120..7200 => (seconds / 60, "minute", "minutes"),
        7200..172_800 => (seconds / 3600, "hour", "hours"),
        _ => (seconds / 86_400, "day", "days"),
    };
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// Reports the server and its engine. Returns the engine's last stderr lines.
fn server(
    app: &App,
    registered: bool,
    out: &mut Vec<String>,
    checks: &mut Vec<Check>,
    todo: &mut Vec<String>,
    progress: &mut dyn FnMut(&[Check]),
) -> Vec<String> {
    let port = app.port;
    // A busy port: the free one to move to, in the check's fix and in the command to type.
    let busy = |checks: &mut Vec<Check>, todo: &mut Vec<String>, by: &str| {
        let free = hub::free_port(&Config::load(), None);
        checks.push(Check::new(Topic::Port, format!("Port {port}"), Mark::Fail, format!("used by {by}")).fix(Fix::Port(free)));
        checks.push(Check::new(Topic::Server, "Server", Mark::Off, "not running: it can't start on a busy port"));
        todo.push(format!("Give {} another port: crafthub port {} {free}.", app.name, app.id));
    };
    let status = match control::occupant(&app.id, port) {
        Occupant::Free => {
            let hint = if registered { " (the next client session starts it, and so does `crafthub check`)" } else { "" };
            out.push(format!("[--]  Server    nothing is running on port {port}{hint}"));
            let found = if registered { "not running: the next session starts it" } else { "not running" };
            checks.push(Check::new(Topic::Server, "Server", Mark::Off, found));
            return Vec::new();
        }
        Occupant::Other(who) => {
            out.push(format!("[XX]  Port {port}  used by {who}"));
            let by = match who {
                Stranger::App(other) => format!("the server of {other}"),
                who => who.to_string(),
            };
            busy(checks, todo, &by);
            return Vec::new();
        }
        Occupant::Ours(status) => *status,
    };
    out.push(format!("[OK]  Server    running on port {port} (pid {}, version {}, up {})", status.pid, status.version, timefmt::ago(status.started_at)));
    checks.push(Check::new(Topic::Server, "Server", Mark::Ok, format!("running on port {port}, for {}", spoken(status.started_at))));
    progress(checks);
    // The round trip is what takes time: it goes first, so the engine's line can say how many tools.
    let test = control::check(&app.id, port);
    let engine = &status.engine;
    match engine.state {
        EngineState::Ready => {
            out.push(format!("[OK]  Engine    ready: {} (pid {}, restarts: {})", engine.server, engine.pid, engine.restarts));
            match &test {
                // Listing the tools doesn't reach a live server's app: one call does, while it is
                // open (the doctor never opens it).
                Ok(ok) if app.live.is_some() && status.live.as_ref().is_some_and(|live| live.app_open) && ok.names.iter().any(|name| name == REACH_TOOL) => {
                    match control::call_tool(&app.id, port, REACH_TOOL) {
                        Ok(_) => {
                            out.push(format!("[OK]  App call  {REACH_TOOL} reached the open app"));
                            checks.push(Check::new(Topic::Engine, "Engine", Mark::Ok, format!("ready, with {} tools, and reaches the app", ok.tools)));
                        }
                        Err(why) => {
                            let why = why.to_string();
                            out.push(format!("[XX]  App call  {REACH_TOOL} failed in the open app: {}", clip(&why, 300)));
                            todo.push(format!("The open app refuses the engine's calls: {}", clip(&why, 300)));
                            checks.push(
                                Check::new(Topic::Engine, "Engine", Mark::Fail, format!("ready, but the app refuses its calls: {}", clip(&why, 120)))
                                    .fix(Fix::Restart),
                            );
                        }
                    }
                }
                Ok(ok) => checks.push(Check::new(Topic::Engine, "Engine", Mark::Ok, format!("ready, with {} tools", ok.tools))),
                Err(why) => checks.push(Check::new(Topic::Engine, "Engine", Mark::Fail, format!("doesn't answer: {why}")).fix(Fix::Restart)),
            }
        }
        // A live server's engine waits for a command that needs the desktop app. The round trip
        // above doesn't open the app: it is answered from what the engine said last time.
        EngineState::Idle if app.live.is_some() => {
            out.push("[OK]  Engine    waiting: it starts, attached to the app, with the first command that needs the app".to_string());
            match &test {
                Ok(_) => checks.push(Check::new(Topic::Engine, "Engine", Mark::Ok, "starts with the first command")),
                Err(why) => checks.push(Check::new(Topic::Engine, "Engine", Mark::Fail, format!("doesn't answer: {why}")).fix(Fix::Restart)),
            }
        }
        // Stopped to free its memory, which is as it should be: the next request starts it. The
        // round trip above started it, and says whether it answers.
        EngineState::Idle => {
            // A server whose engine stopped with nobody connected exits: the sessions connected
            // are the ones that stopped sending requests.
            let limit = if status.sessions > 0 { engine.quiet_stop } else { engine.idle_stop };
            out.push(format!(
                "[OK]  Engine    idle: starts on the next request (stopped after {} with no request, to free its memory; the MCP test below starts it)",
                timefmt::span(Duration::from_secs(limit))
            ));
            match &test {
                Ok(_) => checks.push(Check::new(Topic::Engine, "Engine", Mark::Ok, "idle: starts on the next request")),
                Err(why) => checks.push(Check::new(Topic::Engine, "Engine", Mark::Fail, format!("doesn't answer: {why}")).fix(Fix::Restart)),
            }
        }
        EngineState::Failed => {
            out.push(format!("[XX]  Engine    does not start: {}", status.last_error));
            if status.engine_failure() == EngineFailure::NoProgram {
                todo.push(format!("The engine's program does not start: check that {} is installed, then crafthub restart {}.", app.name, app.id));
            } else {
                todo.push(format!("The {} engine exits at once: see its last lines below. The server retries every 30 seconds.", app.name));
            }
            checks.push(Check::new(Topic::Engine, "Engine", Mark::Fail, format!("doesn't start: {}", status.last_error)).fix(Fix::Restart));
        }
        EngineState::Starting | EngineState::Stopped | EngineState::Unknown => {
            out.push("[..]  Engine    starting".to_string());
            checks.push(Check::new(Topic::Engine, "Engine", Mark::Pending, "starting"));
        }
    }
    if hub::stale(app, &status) {
        out.push("[!!]  Settings  the server was started with other settings or by another version of the hub".to_string());
        todo.push(format!("Restart it to apply the current settings: crafthub restart {}.", app.id));
        checks.push(Check::new(Topic::Settings, "Settings", Mark::Warn, "it runs with older settings").fix(Fix::Restart));
    }
    if app.profile.library {
        out.push(format!("      Library   {}", status.library.as_deref().unwrap_or("none open (the AI client opens one with library_open)")));
    }
    let names = if status.session_names.is_empty() { String::new() } else { format!(" ({})", status.session_names.join(", ")) };
    out.push(format!("      Sessions  {} connected{names} · {} requests so far", status.sessions, status.requests));
    // The engines sessions opened to work apart from the others.
    for workspace in &status.workspaces {
        let sessions = if workspace.sessions == 1 { "1 session".to_string() } else { format!("{} sessions", workspace.sessions) };
        let library = workspace.library.as_deref().map(|library| format!(", library {library}")).unwrap_or_default();
        out.push(format!("      Private   {}: {} (pid {}), {sessions}{library}", workspace.name, workspace.state, workspace.pid));
    }
    match test {
        Ok(ok) => out.push(format!("[OK]  MCP test  {} tools in {} ms", ok.tools, ok.millis)),
        Err(why) => out.push(format!("[XX]  MCP test  {why}")),
    }
    status.stderr_tail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_in_words() {
        let now = timefmt::now_secs();
        assert_eq!(spoken(now - 30), "a minute");
        assert_eq!(spoken(now - 5 * 60), "5 minutes");
        assert_eq!(spoken(now - 2 * 3600 - 60), "2 hours");
        assert_eq!(spoken(now - 3 * 86_400), "3 days");
        assert_eq!(spoken(now - 2 * 86_400), "2 days");
    }

    /// An app left out of a good copy, or another copy that is bad, is told but isn't a problem.
    #[test]
    fn the_catalog_is_marked_only_when_no_signed_copy_is_in_use() {
        for (signed, skipped, mark, to_do) in [(true, 0, "[OK]", 0), (true, 1, "[OK]", 0), (false, 0, "[OK]", 0), (false, 1, "[!!]", 1)] {
            let used = Catalog { apps: Vec::new(), source: "a copy".into(), signed, skipped: vec!["Something was not used.".to_string(); skipped] };
            let (mut out, mut todo) = (Vec::new(), Vec::new());
            catalog(&used, &mut out, &mut todo);
            assert_eq!((out[0].as_str(), out.len(), todo.len()), (format!("{mark}  Catalog   a copy").as_str(), 1 + skipped, to_do), "{signed} {skipped}");
        }
    }
}
