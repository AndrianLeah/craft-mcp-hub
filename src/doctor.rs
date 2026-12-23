//! `crafthub doctor <app>`: everything between the client and the engine, checked in order, with
//! what to do about what is wrong.
//!
//! Each check gives [`Finding`]s, and everything is drawn from their list: the report the command
//! line prints, what it says there is to do and, for the control panel, a list of [`Check`]s, each
//! with how it came out, what was found in a few words, and its one-click fix.

use crate::catalog::Catalog;
use crate::clients::{self, Registration};
use crate::config::Config;
use crate::control::{self, CheckError, CheckOk, EngineState, Occupant, Status, Stranger};
use crate::hub::{self, App, Files, Hub, Live, Reach};
use crate::rpc::clip;
use crate::status::EngineFailure;
use crate::{agent_link, fetch, logger, paths, proc, timefmt};
use serde_json::Value;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How a check came out.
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
}

/// As the report shows it.
impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Mark::Ok => "[OK]",
            Mark::Warn => "[!!]",
            Mark::Fail => "[XX]",
            Mark::Off => "[--]",
            Mark::Unknown => "[??]",
        })
    }
}

/// What a check is about, in the order the panel lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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

/// What a check found, for the panel to say in its own words. As text, it is a few words in English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The app's command-line tool: its name and version, or its file.
    Tool(String),
    NoTool,
    /// Fetched by the hub when the app is turned on.
    ToolToFetch,
    /// The desktop app is open, on this control port.
    Open {
        port: u16,
    },
    /// The desktop app is open, and lets agents use its window.
    OpenToAgents,
    ClosedToAgents,
    /// The desktop app isn't open: the first command opens it.
    NotOpen,
    /// The desktop app isn't open, and the hub doesn't know where it is: the person opens it, with
    /// this control port when it needs one.
    NoDesktopApp {
        control: Option<u16>,
    },
    Files(Files),
    /// The engine can't be kept to a folder.
    AnyFile,
    PortUsed(Stranger),
    /// The server runs on this port, since this long.
    Running {
        port: u16,
        for_secs: u64,
    },
    NotRunning {
        /// Whether the next session starts it.
        starts_with_session: bool,
    },
    /// The server can't run, as something else has its port.
    NoPort,
    /// The engine answers.
    Ready {
        tools: usize,
        /// For a live server whose app is open: a call reached it.
        in_app: bool,
    },
    /// A live server's engine, which starts with the first command.
    Waiting,
    /// Stopped to free its memory.
    Idle,
    /// The engine is ready, and the open app refuses its calls, with this reason.
    AppRefuses(String),
    NoAnswer(CheckError),
    /// The engine doesn't start, with what it said.
    NoStart(String),
    OldSettings,
    NoClient,
    /// The client has the app.
    Added,
    NotAdded,
    /// The client has the app, started by another copy of the hub: this one.
    HubElsewhere(String),
    /// The client has another server by the app's name: this one.
    OtherServer(String),
    /// The client's settings can't be read.
    Unread,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Found::Tool(tool) => f.write_str(tool),
            Found::NoTool => f.write_str("not found"),
            Found::ToolToFetch => f.write_str("downloaded when you turn it on"),
            Found::Open { port } => write!(f, "open, on control port {port}"),
            Found::OpenToAgents => f.write_str("open, and lets agents use its window"),
            Found::ClosedToAgents => f.write_str("open, but not letting agents in"),
            Found::NotOpen => f.write_str("not open: the first command opens it"),
            Found::NoDesktopApp { control: Some(port) } => write!(f, "not found: open it yourself with --control {port}"),
            Found::NoDesktopApp { control: None } => f.write_str("not found: open it yourself"),
            Found::Files(files) => f.write_str(&files.describe()),
            Found::AnyFile => f.write_str("it can't be limited to a folder"),
            Found::PortUsed(Stranger::App(other)) => write!(f, "used by the server of {other}"),
            Found::PortUsed(who) => write!(f, "used by {who}"),
            Found::Running { port, for_secs } => write!(f, "running on port {port}, for {}", spoken(*for_secs)),
            Found::NotRunning { starts_with_session: true } => f.write_str("not running: the next session starts it"),
            Found::NotRunning { starts_with_session: false } => f.write_str("not running"),
            Found::NoPort => f.write_str("not running: it can't start on a busy port"),
            Found::Ready { tools, in_app: false } => write!(f, "ready, with {tools} tools"),
            Found::Ready { tools, in_app: true } => write!(f, "ready, with {tools} tools, and reaches the app"),
            Found::Waiting => f.write_str("starts with the first command"),
            Found::Idle => f.write_str("idle: starts on the next request"),
            Found::AppRefuses(why) => write!(f, "ready, but the app refuses its calls: {why}"),
            Found::NoAnswer(why) => write!(f, "doesn't answer: {why}"),
            Found::NoStart(why) => write!(f, "doesn't start: {why}"),
            Found::OldSettings => f.write_str("it runs with older settings"),
            Found::NoClient => f.write_str("none is on"),
            Found::Added => f.write_str("has it"),
            Found::NotAdded => f.write_str("doesn't have it"),
            Found::HubElsewhere(hub) => write!(f, "starts the hub at {hub}"),
            Found::OtherServer(what) => write!(f, "has another server by this name ({what})"),
            Found::Unread => f.write_str("its settings can't be read"),
        }
    }
}

/// One line of the checklist the panel shows.
#[derive(Debug, Clone)]
pub struct Check {
    pub topic: Topic,
    /// What the line is called: "Program", "Port 7802", a client's name.
    pub name: String,
    pub mark: Mark,
    pub found: Found,
    pub fix: Option<Fix>,
}

/// What a check found: its line in the report, what there is to do about it and, for most, what
/// the checklist has for it.
struct Finding {
    /// None for what is told and not judged: the sessions, the library.
    mark: Option<Mark>,
    /// What the line is called in the report.
    label: String,
    said: String,
    /// The lines under it, as they are printed.
    under: Vec<String>,
    advice: Option<String>,
    checks: Vec<Check>,
}

impl Finding {
    fn new(mark: Mark, label: impl Into<String>, said: impl Into<String>) -> Finding {
        Finding { mark: Some(mark), label: label.into(), said: said.into(), under: Vec::new(), advice: None, checks: Vec::new() }
    }

    fn told(label: &str, said: String) -> Finding {
        Finding { mark: None, ..Finding::new(Mark::Ok, label, said) }
    }

    fn under(mut self, line: String) -> Finding {
        self.under.push(line);
        self
    }

    fn advice(self, advice: impl Into<String>) -> Finding {
        Finding { advice: Some(advice.into()), ..self }
    }

    /// Puts it in the checklist, marked as here.
    fn listed(mut self, topic: Topic, name: impl Into<String>, found: Found) -> Finding {
        self.checks.extend(self.mark.map(|mark| Check { topic, name: name.into(), mark, found, fix: None }));
        self
    }

    fn fix(mut self, fix: Fix) -> Finding {
        if let Some(check) = self.checks.last_mut() {
            check.fix = Some(fix);
        }
        self
    }

    fn lines(&self) -> impl Iterator<Item = String> + '_ {
        let mark = self.mark.map_or("    ".to_string(), |mark| mark.to_string());
        [format!("{mark}  {:<10}{}", format!("{}  ", self.label), self.said)].into_iter().chain(self.under.iter().cloned())
    }
}

/// The checklist these come to, in the order of its topics.
fn checklist(found: &[Finding]) -> Vec<Check> {
    let mut checks: Vec<Check> = found.iter().flat_map(|finding| finding.checks.iter().cloned()).collect();
    checks.sort_by_key(|check| check.topic);
    checks
}

/// What there is to do about these, each thing once.
fn to_do(found: &[Finding]) -> Vec<&str> {
    let mut advice: Vec<&str> = Vec::new();
    for said in found.iter().filter_map(|finding| finding.advice.as_deref()) {
        if !advice.contains(&said) {
            advice.push(said);
        }
    }
    advice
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
    const DAY: u64 = 24 * 3600;
    let since = SystemTime::now() - Duration::from_secs(DAY);
    let since_utc = timefmt::utc(timefmt::now_secs() - DAY);
    let mut found = Vec::new();
    for project in fs::read_dir(claude_log_base()).into_iter().flatten().flatten() {
        let logs = project.path().join(format!("mcp-logs-{app}"));
        for file in fs::read_dir(logs).into_iter().flatten().flatten() {
            if file.metadata().and_then(|m| m.modified()).is_ok_and(|modified| modified > since) {
                found.extend(errors_since(&fs::read_to_string(file.path()).unwrap_or_default(), &since_utc));
            }
        }
    }
    found.sort_by(|a, b| b.time.cmp(&a.time));
    found.truncate(max);
    found
}

/// The errors in one of Claude Code's logs from this time on (`2026-11-16 10:02:03`, UTC), and those
/// with no time.
fn errors_since(log: &str, since: &str) -> Vec<LoggedError> {
    // Claude logs the engines' informational stderr as errors too.
    let noise = ["Connection failed (CONNECTION_CLOSED)", "opened library", "serving MCP", "MCP server on stdio", "MCP server ("];
    let errors = log.lines().filter(|line| line.contains("\"error\"")).filter_map(|line| {
        let entry: Value = serde_json::from_str(line).ok()?;
        let field = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        Some(LoggedError { time: field("timestamp"), cwd: field("cwd"), text: field("error") })
    });
    errors
        .filter(|error| !error.text.is_empty() && !noise.iter().any(|n| error.text.contains(n)))
        .filter(|error| error.time.is_empty() || error.time.replace('T', " ").as_str() >= since)
        .collect()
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
    let mut found = vec![catalog(&hub.catalog)];
    found.extend(unknown_settings(&hub.config, &app));
    found.push(program(&app));
    found.extend(fetched_by_hub(&app));
    found.extend(desktop(&app));
    progress(&checklist(&found));
    found.push(files(&app));
    progress(&checklist(&found));
    // The report has the clients before the server; the checklist has them last, once they all are.
    let clients = client(&app);
    let registered = checklist(&clients).iter().any(|check| matches!(check.found, Found::Added | Found::HubElsewhere(_)));
    let clients_at = found.len();
    let mut tail = Vec::new();
    match control::occupant(&app.id, app.port) {
        Occupant::Ours(status) => {
            found.push(running(&status));
            progress(&checklist(&found));
            tail = status.stderr_tail.clone();
            found.extend(engine(&app, *status));
        }
        occupant => found.push(not_running(&app, occupant, registered)),
    }
    found.splice(clients_at..clients_at, clients);
    let checks = checklist(&found);
    progress(&checks);

    let mut out = vec![format!("DIAGNOSIS  {}  ·  {} UTC", app.name, timefmt::utc(timefmt::now_secs())), String::new()];
    out.extend(found.iter().flat_map(Finding::lines));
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
    match to_do(&found).as_slice() {
        [] => out.push("   • Nothing: all is well. Client sessions opened from now on connect to this server.".to_string()),
        advice => out.extend(advice.iter().map(|said| format!("   • {said}"))),
    }
    out.push("   • A client session that was open while a server was not working must be restarted to reconnect.".to_string());
    out.push(String::new());
    out.push(format!("Server log: {}", logger::server_log(&app.id).display()));
    Diagnosis { checks, report: out.join("\n") }
}

/// Which copy of the app catalog the hub uses, which tells it what the app's program is called; and
/// what it passed over, with why. With a signed copy in use there is nothing to do about that.
fn catalog(catalog: &Catalog) -> Finding {
    let no_good_copy = !catalog.signed && !catalog.skipped.is_empty();
    let finding = Finding::new(if no_good_copy { Mark::Warn } else { Mark::Ok }, "Catalog", &catalog.source);
    let finding = catalog.skipped.iter().fold(finding, |finding, skipped| finding.under(format!("                {skipped}")));
    if no_good_copy {
        finding.advice("Fetch a signed copy of the app catalog: crafthub catalog --update.")
    } else {
        finding
    }
}

/// What is written in the settings, for the hub or for this app, that the hub doesn't know.
fn unknown_settings(config: &Config, app: &App) -> Option<Finding> {
    let base = app.live.as_ref().map_or(&app.id, |live| &live.base);
    let names = config.unknown(Some(base)).join(", ");
    (!names.is_empty()).then(|| {
        Finding::new(Mark::Warn, "Settings", format!("config.toml has settings this version doesn't know, which do nothing: {names}"))
            .advice(format!("Look at how these are spelled in {}: {names}.", paths::config_file().display()))
    })
}

fn program(app: &App) -> Finding {
    let Some(cli) = &app.cli else {
        if app.fetchable {
            let why = "the ArtCraft launcher installs only the desktop app on macOS";
            let said = format!("not downloaded yet: {why}, and the hub fetches {}'s command-line tool when it is turned on", app.name);
            return Finding::new(Mark::Off, "Program", said).advice(format!("Turn it on, or fetch its tool now: crafthub tools {}.", app.id)).listed(
                Topic::Program,
                "Program",
                Found::ToolToFetch,
            );
        }
        return Finding::new(Mark::Fail, "Program", format!("the command-line tool of {} was not found", app.name))
            .advice(format!(
                "Install or update {} (the ArtCraft launcher does it). If it is a portable app, or installed somewhere unusual, tell the hub the folder it is in: crafthub app-folders add <folder>.",
                app.name
            ))
            .listed(Topic::Program, "Program", Found::NoTool);
    };
    let (program, prefix) = cli.split_first().expect("a found tool has a program");
    let args: Vec<String> = prefix.iter().cloned().chain(["--version".to_string()]).collect();
    let version = proc::run(Path::new(program), &args).text.lines().next().unwrap_or("").to_string();
    // The version's first words ("photocraft-cli 0.23.1"), else the program's name.
    let short = version.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    let name = Path::new(program).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    Finding::new(Mark::Ok, "Program", format!("{}  ({})", proc::display_command(cli), clip(&version, 60))).listed(
        Topic::Program,
        "Program",
        Found::Tool(if short.is_empty() { name } else { short }),
    )
}

/// For a tool the hub downloaded: which version, and whether it matches the desktop app.
fn fetched_by_hub(app: &App) -> Option<Finding> {
    if !app.cli.as_deref().is_some_and(fetch::is_ours) {
        return None;
    }
    let hub = Hub::load();
    let listed = hub.listed(&app.id)?;
    let fetched = fetch::fetched_version(listed)?;
    Some(match fetch::desktop_version(listed) {
        Some(desktop) if desktop != fetched => Finding::new(
            Mark::Off,
            "Update",
            format!("downloaded tool {fetched}, desktop app {desktop}: the server updates it by itself and switches once no session is connected"),
        ),
        _ => Finding::new(Mark::Ok, "Update", format!("downloaded by the hub ({fetched}, same as the desktop app); it follows the app's updates by itself")),
    })
}

/// For a live server: the desktop app it opens, and whether it is open.
fn desktop(app: &App) -> Option<Finding> {
    let live = app.live.as_ref()?;
    let app_line = |mark, said: String, found| Finding::new(mark, "App", said).listed(Topic::App, "App", found);
    let open = match &live.reach {
        Reach::ControlPort(_) => control::port_in_use(live.control)
            .then(|| app_line(Mark::Ok, format!("open: something listens on its control port {}", live.control), Found::Open { port: live.control })),
        Reach::AgentLink(settings) => match agent_link::window_port(settings) {
            Some(port) => Some(app_line(Mark::Ok, format!("open, and its window lets agents use it (port {port})"), Found::OpenToAgents)),
            None => window_is_open(live).then(|| {
                let said = "open, but its window doesn't let agents use it: the server's commands are refused until it does";
                app_line(Mark::Warn, said.to_string(), Found::ClosedToAgents).advice(agent_link::consent_steps(&live.base_name))
            }),
        },
    };
    let (is_open, found) = (open.is_some(), live.desktop.is_some());
    let line = open.unwrap_or_else(|| not_open(app, live));
    // What it takes to open it by hand, or to let agents use it.
    Some(match live.reach {
        Reach::ControlPort(_) if found || is_open => {
            line.under(format!("      Opened by hand, it must be given `--control {}`, and the folders it may use.", live.control))
        }
        Reach::AgentLink(_) if found && !is_open => {
            line.under(format!("      Its window must let agents use it: {} › Preferences › AI agents › Let AI agents use this window.", live.base_name))
        }
        _ => line,
    })
}

/// A live server's desktop app that isn't open: the hub opens it, if it knows where it is.
fn not_open(app: &App, live: &Live) -> Finding {
    if live.desktop.is_some() {
        let command = proc::display_command(&app.desktop_command().unwrap_or_default());
        return Finding::new(Mark::Off, "App", format!("not open: the first command that needs it opens it as {command}")).listed(
            Topic::App,
            "App",
            Found::NotOpen,
        );
    }
    let control = matches!(live.reach, Reach::ControlPort(_)).then_some(live.control);
    let how = control.map(|port| format!(" with `--control {port}` (in the ArtCraft launcher: its launch options)")).unwrap_or_default();
    Finding::new(Mark::Warn, "App", "not open, and its desktop app was not found next to its command-line tool, so the server can't open it")
        .advice(format!("Open {} yourself{how}, or tell the hub where it is: crafthub add {} --app <path>.", live.base_name, live.base))
        .listed(Topic::App, "App", Found::NoDesktopApp { control })
}

fn window_is_open(live: &Live) -> bool {
    let program = live.desktop.as_ref().and_then(|desktop| desktop.first());
    program.and_then(|program| Path::new(program).file_name()).is_some_and(|file| proc::is_running(&file.to_string_lossy()))
}

/// Which files the engine may use: it applies whether or not a server is running.
fn files(app: &App) -> Finding {
    match app.files() {
        // The default, or chosen on purpose: reported, but not listed as something to fix.
        Some(files) if files.any() => {
            let what = files.describe();
            let said = format!("{what}: an AI client can have it open or save any file you can (crafthub root {} <folder> restricts it)", app.id);
            Finding::new(Mark::Warn, "Files", said).listed(Topic::Files, "Files", Found::Files(files))
        }
        Some(files) => Finding::new(Mark::Ok, "Files", files.describe()).listed(Topic::Files, "Files", Found::Files(files)),
        None => {
            let which =
                if app.live.is_some() { "this desktop app can't be opened restricted to a folder" } else { "this engine can't be restricted to a folder" };
            Finding::new(Mark::Off, "Files", format!("{which}: an AI client can have it use any file you can")).listed(Topic::Files, "Files", Found::AnyFile)
        }
    }
}

/// The registration in each enabled AI client.
fn client(app: &App) -> Vec<Finding> {
    let enabled = clients::enabled(&Config::load());
    if enabled.is_empty() {
        let line = Finding::new(Mark::Off, "Client", "no AI client is enabled").advice(hub::no_client_hint());
        return vec![line.listed(Topic::Client, "AI clients", Found::NoClient)];
    }
    let turn_on = format!("Turn it on to register it in every enabled client: crafthub on {}.", app.id);
    let of_client = |client: &'static clients::Client| {
        let line = |mark, said: String| Finding::new(mark, "Client", format!("{}: {said}", client.name));
        match client.registered().map(|servers| clients::registration(&servers, &app.id)) {
            None => {
                let file = client.settings_file().display().to_string();
                line(Mark::Unknown, format!("its settings ({file}) could not be read"))
                    .advice(format!(
                        "Put right or move away {file}: until it can be read, the hub can't tell whether {} has the app, nor give it.",
                        client.name
                    ))
                    .listed(Topic::Client, client.name, Found::Unread)
            }
            Some(Registration::Ours) => {
                line(Mark::Ok, format!("registered, sessions connect to port {}", app.port)).listed(Topic::Client, client.name, Found::Added)
            }
            Some(Registration::OursElsewhere(hub)) => line(Mark::Warn, format!("registered, but it starts the crafthub at {hub}"))
                .advice(turn_on.as_str())
                .listed(Topic::Client, client.name, Found::HubElsewhere(hub))
                .fix(Fix::TurnOn),
            Some(Registration::Missing) => {
                line(Mark::Off, "not registered".to_string()).advice(turn_on.as_str()).listed(Topic::Client, client.name, Found::NotAdded).fix(Fix::TurnOn)
            }
            Some(Registration::Other(what)) => line(Mark::Warn, format!("`{}` is registered by something else ({what})", app.id))
                .advice(turn_on.as_str())
                .listed(Topic::Client, client.name, Found::OtherServer(what))
                .fix(Fix::TurnOn),
        }
    };
    enabled.into_iter().map(of_client).collect()
}

/// This many seconds, in words: "a minute", "5 minutes", "2 hours", "3 days".
fn spoken(seconds: u64) -> String {
    match seconds {
        0..120 => "a minute".to_string(),
        120..7200 => timefmt::count(seconds / 60, "minute", "minutes"),
        7200..172_800 => timefmt::count(seconds / 3600, "hour", "hours"),
        _ => timefmt::count(seconds / 86_400, "day", "days"),
    }
}

/// The server's port with the app's server not on it: free, or used by something else.
fn not_running(app: &App, occupant: Occupant, registered: bool) -> Finding {
    let port = app.port;
    let Occupant::Other(who) = occupant else {
        let hint = if registered { " (the next client session starts it, and so does `crafthub check`)" } else { "" };
        let line = Finding::new(Mark::Off, "Server", format!("nothing is running on port {port}{hint}"));
        return line.listed(Topic::Server, "Server", Found::NotRunning { starts_with_session: registered });
    };
    // The free one to move to, in the check's fix and in the command to type.
    let free = hub::free_port(&Config::load(), None);
    let name = format!("Port {port}");
    let mut line = Finding::new(Mark::Fail, name.clone(), format!("used by {who}"))
        .advice(format!("Give {} another port: crafthub port {} {free}.", app.name, app.id))
        .listed(Topic::Port, name, Found::PortUsed(who))
        .fix(Fix::Port(free));
    line.checks.push(Check { topic: Topic::Server, name: "Server".to_string(), mark: Mark::Off, found: Found::NoPort, fix: None });
    line
}

/// The app's server, which is up.
fn running(status: &Status) -> Finding {
    let port = status.port;
    let for_secs = timefmt::now_secs().saturating_sub(status.started_at);
    let said = format!("running on port {port} (pid {}, version {}, up {})", status.pid, status.version, timefmt::ago(status.started_at));
    Finding::new(Mark::Ok, "Server", said).listed(Topic::Server, "Server", Found::Running { port, for_secs })
}

/// The engine of a server that is up, tried with a round trip, and what else the server says.
fn engine(app: &App, mut status: Status) -> Vec<Finding> {
    let test = control::check(&app.id, app.port);
    // By now it has started, or not: the server says which engine it is.
    if status.engine.state == EngineState::Starting {
        if let Occupant::Ours(now) = control::occupant(&app.id, app.port) {
            status = *now;
        }
    }
    // Listing the tools doesn't reach a live server's app: one call does, while it is open (the
    // doctor never opens it).
    let app_open = status.engine.state == EngineState::Ready && status.live.as_ref().is_some_and(|live| live.app_open);
    let has_tool = test.as_ref().is_ok_and(|ok| ok.names.iter().any(|name| name == REACH_TOOL));
    let call = (app_open && has_tool).then(|| control::call_tool(&app.id, app.port, REACH_TOOL).map(drop));
    engine_findings(app, &status, &test, call)
}

/// What the server says of itself and of its engine, with how the round trip through it went and,
/// for a live server in its open app, a call that reaches the app.
fn engine_findings(app: &App, status: &Status, test: &Result<CheckOk, CheckError>, call: Option<Result<(), CheckError>>) -> Vec<Finding> {
    let engine = &status.engine;
    let in_checklist = |line: Finding, found: Found| line.listed(Topic::Engine, "Engine", found);
    let restart = format!("Restart it, as it doesn't answer: crafthub restart {}.", app.id);

    let mut found = Vec::new();
    let line = match engine.state {
        EngineState::Ready => Finding::new(Mark::Ok, "Engine", format!("ready: {} (pid {}, restarts: {})", engine.server, engine.pid, engine.restarts)),
        // A live server's engine waits for a command that needs the desktop app. The round trip
        // doesn't open the app: it is answered from what the engine said last time.
        EngineState::Idle if app.live.is_some() => {
            Finding::new(Mark::Ok, "Engine", "waiting: it starts, attached to the app, with the first command that needs the app")
        }
        // Stopped to free its memory, which is as it should be: the next request starts it. The
        // round trip started it, and says whether it answers.
        EngineState::Idle => {
            // A server whose engine stopped with nobody connected exits: the sessions connected
            // are the ones that stopped sending requests.
            let limit = timefmt::span(Duration::from_secs(if status.sessions > 0 { engine.quiet_stop } else { engine.idle_stop }));
            let why = format!("stopped after {limit} with no request, to free its memory; the MCP test below starts it");
            Finding::new(Mark::Ok, "Engine", format!("idle: starts on the next request ({why})"))
        }
        EngineState::Failed => Finding::new(Mark::Fail, "Engine", format!("does not start: {}", status.last_error)),
        EngineState::Starting | EngineState::Stopped | EngineState::Unknown => match test {
            Ok(_) => Finding::new(Mark::Ok, "Engine", "ready"),
            Err(_) => Finding::new(Mark::Off, "Engine", "starting"),
        },
    };
    // What is wrong with the engine, and what to do about it: said by the line that found it.
    let failed = (engine.state == EngineState::Failed).then(|| match status.engine_failure() {
        EngineFailure::NoProgram => {
            format!("The engine's program does not start: check that {} is installed, then crafthub restart {}.", app.name, app.id)
        }
        _ => format!("The {} engine exits at once: see its last lines below. The server retries every 30 seconds.", app.name),
    });
    found.push(match (&failed, test, &call) {
        (Some(advice), ..) => in_checklist(line.advice(advice.as_str()), Found::NoStart(status.last_error.clone())).fix(Fix::Restart),
        (None, Ok(_), None) if engine.state == EngineState::Idle => in_checklist(line, if app.live.is_some() { Found::Waiting } else { Found::Idle }),
        (None, Ok(ok), None) => in_checklist(line, Found::Ready { tools: ok.tools, in_app: false }),
        _ => line,
    });
    match (call, test) {
        (Some(Ok(())), Ok(ok)) => {
            let line = Finding::new(Mark::Ok, "App call", format!("{REACH_TOOL} reached the open app"));
            found.push(in_checklist(line, Found::Ready { tools: ok.tools, in_app: true }));
        }
        (Some(Err(why)), _) => {
            let why = why.to_string();
            let line = Finding::new(Mark::Fail, "App call", format!("{REACH_TOOL} failed in the open app: {}", clip(&why, 300)))
                .advice(format!("The open app refuses the engine's calls: {}", clip(&why, 300)));
            found.push(in_checklist(line, Found::AppRefuses(clip(&why, 120))).fix(Fix::Restart));
        }
        _ => {}
    }

    if hub::stale(app, status) {
        found.push(
            Finding::new(Mark::Warn, "Settings", "the server was started with other settings or by another version of the hub")
                .advice(format!("Restart it to apply the current settings: crafthub restart {}.", app.id))
                .listed(Topic::Settings, "Settings", Found::OldSettings)
                .fix(Fix::Restart),
        );
    }
    if app.profile.library {
        found.push(Finding::told("Library", status.library.clone().unwrap_or("none open (the AI client opens one with library_open)".to_string())));
    }
    let names = if status.session_names.is_empty() { String::new() } else { format!(" ({})", status.session_names.join(", ")) };
    found.push(Finding::told("Sessions", format!("{} connected{names} · {} requests so far", status.sessions, status.requests)));
    // The engines sessions opened to work apart from the others.
    for workspace in &status.workspaces {
        let sessions = timefmt::count(workspace.sessions as u64, "session", "sessions");
        let library = workspace.library.as_deref().map(|library| format!(", library {library}")).unwrap_or_default();
        found.push(Finding::told("Private", format!("{}: {} (pid {}), {sessions}{library}", workspace.name, workspace.state, workspace.pid)));
    }
    found.push(match (test, failed) {
        (Ok(ok), _) => Finding::new(Mark::Ok, "MCP test", format!("{} tools in {} ms", ok.tools, ok.millis)),
        (Err(why), Some(advice)) => Finding::new(Mark::Fail, "MCP test", why.to_string()).advice(advice),
        (Err(why), None) => in_checklist(Finding::new(Mark::Fail, "MCP test", why.to_string()).advice(restart), Found::NoAnswer(why.clone())).fix(Fix::Restart),
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::{app_with, figcraft_live};
    use crate::status::{EngineStatus, LiveStatus};

    #[test]
    fn says_how_long_in_words() {
        assert_eq!(spoken(30), "a minute");
        assert_eq!(spoken(5 * 60), "5 minutes");
        assert_eq!(spoken(2 * 3600 + 60), "2 hours");
        assert_eq!(spoken(3 * 86_400), "3 days");
        assert_eq!(spoken(2 * 86_400), "2 days");
    }

    /// An app left out of a good copy, or another copy that is bad, is told but isn't a problem.
    #[test]
    fn the_catalog_is_marked_only_when_no_signed_copy_is_in_use() {
        for (signed, skipped, mark, to_do) in [(true, 0, Mark::Ok, 0), (true, 1, Mark::Ok, 0), (false, 0, Mark::Ok, 0), (false, 1, Mark::Warn, 1)] {
            let used = Catalog { apps: Vec::new(), source: "a copy".into(), signed, skipped: vec!["Something was not used.".to_string(); skipped] };
            let found = catalog(&used);
            assert_eq!((found.mark, found.under.len(), found.advice.iter().len()), (Some(mark), skipped, to_do), "{signed} {skipped}");
        }
    }

    fn passed() -> Result<CheckOk, CheckError> {
        Ok(CheckOk { tools: 20, names: vec![REACH_TOOL.to_string()], millis: 12, server: "fake 1.0".to_string() })
    }

    fn refused() -> Result<CheckOk, CheckError> {
        Err(CheckError::NoAnswer { to: "tools/list".to_string() })
    }

    fn status(state: EngineState, last_error: &str) -> Status {
        let engine = EngineStatus { state, ..EngineStatus::default() };
        Status { engine, last_error: last_error.to_string(), live: Some(LiveStatus { app_open: true, ..LiveStatus::default() }), ..Status::default() }
    }

    /// Whatever the server says of its engine: once the round trip has been made the checklist says
    /// how it went, and each thing that is wrong has its fix and what to do about it.
    #[test]
    fn what_fails_has_a_fix_and_advice() {
        use EngineState::{Failed, Idle, Ready, Starting, Stopped, Unknown};
        let refusal = || Some(Err(CheckError::Failed("no window lets agents in".to_string())));
        for app in [app_with("photocraft", None), figcraft_live(None)] {
            for state in [Starting, Ready, Idle, Failed, Stopped, Unknown] {
                for (test, call) in [(passed(), None), (refused(), None), (passed(), refusal())] {
                    let found = engine_findings(&app, &status(state, "it exited"), &test, call.clone());
                    let case = format!("{} {state:?} {} {}", app.id, test.is_ok(), call.is_some());
                    let engine: Vec<Check> = checklist(&found).into_iter().filter(|check| check.topic == Topic::Engine).collect();
                    let good = test.is_ok() && call.is_none() && state != Failed;
                    if state != Failed || call.is_none() {
                        assert_eq!(engine.len(), 1, "{case}");
                    }
                    assert_eq!((engine[0].mark, engine[0].fix.is_none()), (if good { Mark::Ok } else { Mark::Fail }, good), "{case}: {}", engine[0].found);
                    for finding in &found {
                        let wrong = matches!(finding.mark, Some(Mark::Fail | Mark::Warn | Mark::Unknown));
                        assert_eq!(wrong, finding.advice.is_some(), "{case}: {}", finding.label);
                    }
                }
            }
        }
    }

    #[test]
    fn a_line_of_the_report_has_its_mark_and_its_name() {
        let lines = |finding: Finding| finding.lines().collect::<Vec<_>>().join("\n");
        assert_eq!(lines(Finding::new(Mark::Ok, "Files", "only D:")), "[OK]  Files     only D:");
        assert_eq!(lines(Finding::new(Mark::Fail, "Port 7802", "used")), "[XX]  Port 7802  used");
        assert_eq!(lines(Finding::told("Sessions", "0".into()).under("  more".into())), "      Sessions  0\n  more");
    }

    #[test]
    fn only_errors_of_the_last_day_are_told() {
        let line = |time: &str, error: &str| format!(r#"{{"error":"{error}","timestamp":"{time}","cwd":"C:\\Work"}}"#);
        let log = [
            line("2026-12-20T09:00:00.000Z", "an old one"),
            line("2026-12-22T10:02:03.120Z", "a new one"),
            r#"{"error":"one with no time"}"#.to_string(),
            line("2026-12-22T12:00:00.000Z", "fake-engine: serving MCP"),
            r#"{"debug":"no \"error\" here"}"#.to_string(),
            "an \"error\" that isn't JSON".to_string(),
        ];
        let found = errors_since(&log.join("\n"), "2026-12-22 10:02:03");
        assert_eq!(found.iter().map(|error| error.text.as_str()).collect::<Vec<_>>(), ["a new one", "one with no time"]);
        assert_eq!(found[0].cwd, r"C:\Work");
    }
}
