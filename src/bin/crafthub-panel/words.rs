//! What the hub hands the panel as a type, in the panel's own words: how an app is, what a check
//! found, what has a port, what uninstalling does. Every match here says each case, so a new one
//! doesn't compile until it has its words; and they are texts of the panel's like any other, with a
//! line in each language. What another program said (an engine, the system, a settings file) passes
//! as it is.

use crate::text::sentence;
use crafthub::catalog::{Refusal, UpdateError};
use crafthub::clients::{ClientError, Format, Unfit};
use crafthub::config::{PortOwner, ServerId, SettingsError, Unreadable, LIVE_SUFFIX};
use crafthub::control::{CheckError, CloseError, StartError, Stranger};
use crafthub::doctor::{Found, Topic};
use crafthub::download::DownloadError;
use crafthub::fetch::FetchError;
use crafthub::files::WriteError;
use crafthub::hub::{live_id, ActionError, AppState, DescriptionError, Done, Files, PortConflict, Problem, StateTip};
use crafthub::linuxapp;
use crafthub::uninstall::{LeftOver, Step, Undone};
use std::path::Path;
use std::time::Duration;

/// How an app is, at length: over its state in the Details, and on its card when it failed. One that
/// runs with older settings is to be restarted, whatever else is said of it: on a line of its own, as
/// that isn't always a sentence.
pub fn tip(state: &AppState) -> String {
    let older = state.stale.then(|| tr!("Restart it to apply the current settings."));
    state.tip.as_ref().map(state_tip).into_iter().chain(older).collect::<Vec<_>>().join("\n")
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
        Stranger::Earlier => tr!("by what looks like a hub server from before an update (close it, or restart the computer)"),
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

/// Why the library an app's engine has open wasn't closed.
fn close_error(error: &CloseError) -> String {
    match error {
        CloseError::Server(why) => check_error(why),
        CloseError::NoConnection => tr!("the server does not answer"),
        CloseError::NoAnswer => tr!("no answer from the server"),
        CloseError::Refused => tr!("the server refused the request"),
        CloseError::NotClosed(None) => tr!("the library could not be closed"),
        CloseError::NotClosed(Some(why)) => why.clone(),
    }
}

/// Why a check couldn't be made or passed, in a few words, for the card. The whole answer goes in
/// its tooltip.
pub fn check_in_short(error: &ActionError, took: Duration) -> String {
    let [Problem::Check(why)] = error.problems.as_slice() else { return problems(error) };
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

/// Why an app's server didn't start.
fn no_start(why: &StartError) -> String {
    match why {
        StartError::PortUsed { port, by } => port_conflict(&PortConflict::Used { port: *port, by: by.clone() }),
        StartError::NotStarted { program, why } => tr!("could not start {program}: {why}", program = program.display(), why = why),
        StartError::Ended { why: Some(why), log } => tr!("the server ended as it started: {why} (log: {log})", why = why, log = log.display()),
        StartError::Ended { why: None, log } => tr!("the server ended as it started (log: {log})", log = log.display()),
        StartError::TooSlow { port, seconds, log } => {
            tr!("the server did not start on port {port} within {seconds} s (log: {log})", port = port, seconds = seconds, log = log.display())
        }
    }
}

/// Why the hub's settings couldn't be changed.
fn settings_error(error: &SettingsError) -> String {
    match error {
        SettingsError::Unreadable(why) => {
            tr!("{why}. Fix it, or move it away to start afresh: nothing was saved, so what it holds isn't lost.", why = unreadable(why))
        }
        SettingsError::Busy { lock } => {
            tr!("the hub's settings are being changed by another program (lock {lock}): try again", lock = lock.display())
        }
        SettingsError::NoLock { lock, why } => tr!("cannot take the settings' lock {lock}: {why}", lock = lock.display(), why = why),
        SettingsError::NotWritten { file, why } => not_written(file, why),
    }
}

/// Why the list of apps is still the one there was.
fn catalog_error(error: &UpdateError) -> String {
    match error {
        UpdateError::Download(why) => download_error(why),
        UpdateError::Refused(why) => {
            let why = match why {
                Refusal::TooLarge => tr!("it is larger than it may be"),
                Refusal::NoSignature => tr!("it has no signature"),
                Refusal::NotASignature => tr!("its signature can't be read"),
                Refusal::OtherSignature => tr!("its signature isn't ArtCraft's"),
                Refusal::NoApp => tr!("it has no app the hub can read"),
            };
            tr!("The list of apps was downloaded, but not kept: {why}.", why = why)
        }
        UpdateError::NotWritten { file, why } => not_written(file, why),
    }
}

/// Why an app's command-line tool wasn't fetched.
fn fetch_error(error: &FetchError) -> String {
    match error {
        FetchError::ComesWithApp { app } => tr!("{name}'s command-line tool comes with its installer on this system.", name = app),
        FetchError::NotInstalled { app } => tr!("{name} is not installed: install it with the ArtCraft launcher first.", name = app),
        FetchError::NotPublished { app } => {
            tr!("The list of apps doesn't say where {name} is published, so its command-line tool can't be downloaded.", name = app)
        }
        FetchError::NoVersion { app } => tr!("Could not read which version of {name} is installed.", name = app),
        FetchError::Busy { app } => tr!("{name}'s command-line tool is already being downloaded.", name = app),
        FetchError::Download(why) => download_error(why),
        FetchError::NotInRelease { app, version, asset } => {
            tr!("The {name} {version} release has no {file}.", name = app, version = version, file = asset)
        }
        FetchError::OtherSum { asset } => tr!("The download of {file} does not match its checksum; nothing was installed.", file = asset),
        FetchError::NoProgram { asset, program } => tr!("{file} has no {program} in it.", file = asset, program = program),
        FetchError::NoDeveloper { app, program } => tr!(
            "The list of apps names no developer for {name}, so who signed {program} can't be checked; nothing was installed.",
            name = app,
            program = program
        ),
        FetchError::NotSigned { app, asset, program } => {
            tr!("{program} in {file} is not signed by {name}'s developer; nothing was installed.", program = program, file = asset, name = app)
        }
        FetchError::Disk { folder, why } => tr!("could not write in {folder}: {why}", folder = folder.display(), why = why),
    }
}

fn download_error(error: &DownloadError) -> String {
    match error {
        DownloadError::NoCurl => tr!("curl was not found on this computer"),
        DownloadError::Failed { url, why } => tr!("could not download {url}: {why}", url = url, why = why),
    }
}

fn not_written(file: &Path, why: &WriteError) -> String {
    let why = match why {
        WriteError::ReadOnly(_) => tr!("it is read-only"),
        WriteError::System(why) => why.clone(),
    };
    tr!("cannot write {file}: {why}", file = file.display(), why = why)
}

fn unreadable(settings: &Unreadable) -> String {
    tr!("{file} can't be read: {why}", file = settings.file.display(), why = settings.why)
}

/// Why an assistant's settings couldn't be read or changed.
fn client_error(error: &ClientError) -> String {
    match error {
        ClientError::NotRead { file, why } => tr!("{file} can't be read: {why}", file = file.display(), why = why),
        ClientError::NotWritten { file, why } => not_written(file, why),
        ClientError::NotDeleted { file, why } => tr!("could not delete {file}: {why}", file = file.display(), why = why),
        ClientError::NotCopied { file, folder, why } => tr!(
            "could not keep a copy of {file} in {folder} ({why}), so it was left as it is.",
            file = file.display(),
            folder = folder.display(),
            why = why
        ),
        ClientError::Unfit { file, why } => {
            tr!("{file} {why}, so it was left as it is. Fix it, then try again.", file = file.display(), why = unfit(why))
        }
        ClientError::Busy { file, lock } => {
            tr!("{file} is being changed by another program (lock {lock}): try again", file = file.display(), lock = lock.display())
        }
        ClientError::NoLock { lock, why } => tr!("cannot take the lock {lock}: {why}", lock = lock.display(), why = why),
        ClientError::AlwaysWritten { file } => {
            tr!("{file} is being written by another program all the time: try again", file = file.display())
        }
        ClientError::MayHave { file, app: Some(app) } => {
            tr!("{file} can't be read, so it may still have {app}", file = file.display(), app = app)
        }
        ClientError::MayHave { file, app: None } => tr!("{file} can't be read, so it may still have your apps", file = file.display()),
        ClientError::UnknownFormat { client, format } => {
            tr!("the hub's settings say that {client} keeps its own in `{format}`, a format the hub doesn't know", client = client, format = format)
        }
        ClientError::NoClaude => tr!(
            "Claude Code's `claude` program was not found on this computer, and the hub adds apps to Claude Code through it: set CRAFTHUB_CLAUDE to the program's path"
        ),
        ClientError::Refused(why) => tr!("Claude Code did not accept the server: {why}", why = why),
        ClientError::NotRemoved(why) => tr!("Claude Code could not remove the server: {why}", why = why),
        ClientError::ServerNotCopied { app, folder, why } => tr!(
            "could not keep a copy of Claude Code's {app} server in {folder} ({why}), so it was left as it is.",
            app = app,
            folder = folder.display(),
            why = why
        ),
        ClientError::NotReplaced { app, why, left_in } => {
            let before = match left_in {
                None => tr!("The {app} server it had is as it was.", app = app),
                Some(copy) => tr!("The {app} server it had could not be put back: it is in {file}.", app = app, file = copy.display()),
            };
            format!("{}\n{before}", client_error(why))
        }
        ClientError::Each(apps) => of_each(apps.iter().map(|(app, why)| (app.as_str(), why))),
    }
}

/// Why each of these couldn't be done, on a line of its own.
fn of_each<'a>(errors: impl Iterator<Item = (&'a str, &'a ClientError)>) -> String {
    errors.map(|(name, why)| format!("{name}: {}", client_error(why))).collect::<Vec<_>>().join("\n")
}

/// What is in a settings file that the hub can't change: these words follow the file's name.
fn unfit(why: &Unfit) -> String {
    match why {
        Unfit::Invalid { format: Format::Json, why } => tr!("is not plain JSON ({why})", why = why),
        Unfit::Invalid { format: Format::Jsonc, why } => tr!("is not valid JSON with comments ({why})", why = why),
        Unfit::Invalid { format: Format::Toml, why } => tr!("is not valid TOML ({why})", why = why),
        Unfit::NoObject => tr!("does not hold a JSON object"),
        Unfit::OtherUnderKey { format: Format::Json | Format::Jsonc, key } => tr!("has a `{key}` that is not an object", key = key),
        Unfit::OtherUnderKey { format: Format::Toml, key } => tr!("has a `{key}` that is not a table", key = key),
        Unfit::KeyTwice { key } => tr!("has `{key}` in it twice", key = key),
        Unfit::AppTwice { app, key } => tr!("has `{app}` twice in its `{key}`", app = app, key = key),
    }
}

/// Why an assistant can't be described to the hub, or be forgotten.
fn description_error(error: &DescriptionError) -> String {
    match error {
        DescriptionError::BadId(id) => tr!("`{id}` can't be an assistant's id: use lowercase letters, digits and dashes.", id = id),
        DescriptionError::AlreadyKnown(id) => tr!("The hub already knows `{id}`: add it in the Overview.", id = id),
        DescriptionError::BuiltIn(id) => tr!("The hub knows `{id}` by itself, so it can't be forgotten: it can only be turned off.", id = id),
        DescriptionError::NotFullPath(file) => tr!("Give the settings file as a full path, not `{file}`.", file = file),
        DescriptionError::NoFolder(file) => {
            tr!("The folder of {file} does not exist. Check where the assistant really keeps its settings.", file = file.display())
        }
        DescriptionError::HasComments(file) => {
            tr!("{file} is not plain JSON, but it can be read as JSON with comments: describe it as that.", file = file.display())
        }
        DescriptionError::OtherFormat { file, format } => {
            tr!("{file} could not be read as {format}, so the hub can't change it.", file = file.display(), format = format)
        }
    }
}

/// What an action did, though not all of it worked. `name` is its app's or its assistant's.
pub fn in_part(done: &Done, name: &str) -> String {
    match done {
        Done::TurnedOn { .. } => tr!("{name} is on, but could not be registered everywhere.", name = name),
        Done::TurnedOff => tr!("{name} is off, but some assistants may still have it.", name = name),
        Done::Removed { stopped: true, .. } => tr!("{name} is out of the hub, but some assistants may still have it.", name = name),
        Done::Removed { stopped: false, .. } => tr!("{name} is out of the hub, but its server may still run.", name = name),
        Done::Changed => tr!("The change is kept, but {name} couldn't restart.", name = name),
        Done::ClientOn => tr!("{client} is on, but your apps couldn't be added to it.", client = name),
        Done::ClientOff { stopped: true } => tr!("{client} is off, but it may still have your apps.", client = name),
        Done::ClientOff { stopped: false } => tr!("{client} is off, but some apps' servers may still run.", client = name),
        Done::DescribedAnew { .. } => tr!("{client} is described anew, but it may not have your apps yet.", client = name),
        Done::Forgotten { .. } => tr!("{client} is forgotten, but it may still have your apps.", client = name),
    }
}

/// What didn't work of an action, each on a line of its own.
pub fn problems(error: &ActionError) -> String {
    let mut lines = Vec::new();
    for (index, one) in error.problems.iter().enumerate() {
        if index > 0 && error.done.is_none() && matches!(one, Problem::Clients(_)) {
            lines.push(tr!("It could not be registered everywhere either."));
        }
        lines.push(problem(one));
    }
    lines.join("\n")
}

fn problem(problem: &Problem) -> String {
    match problem {
        Problem::Unknown(id) => tr!("`{id}` is not an app the hub knows.", id = id),
        Problem::UnknownClient(id) => tr!("`{id}` is not an AI assistant the hub knows.", id = id),
        Problem::NotAdded { id, live: false } => tr!("{id} has not been added yet: turn it on to add it.", id = id),
        Problem::NotAdded { id, live: true } => tr!("{id} has not been set up yet: turn it on to set it up.", id = id),
        Problem::NotInstalled { app } => tr!("{name} is not installed.", name = app),
        Problem::NoTool { app } => tr!(
            "{name} is not installed: its command-line tool was not found. If it is somewhere unusual, as a portable app is, add its folder in \"Where to look for apps\".",
            name = app
        ),
        Problem::Fetch(why) => fetch_error(why),
        Problem::BadId(id) => tr!("`{id}` can't be an app id: use lowercase letters, digits and dashes.", id = id),
        Problem::LiveId(id) => {
            tr!("`{id}` can't be an app id: names ending in {suffix} are for the apps' live servers.", id = id, suffix = LIVE_SUFFIX)
        }
        Problem::NoEngine { tool } => {
            tr!("{tool}'s help lists no `mcp` command, so it can't run as an MCP engine. Is it the app's command-line tool?", tool = tool)
        }
        Problem::OwnProfile { id } => tr!(
            "The hub knows how to start {id}, so it can't be started like another app. A build of your own is added under an id of its own, such as my-{id}.",
            id = id
        ),
        Problem::NoProfile { like } => tr!("The hub isn't sure how `{id}` is started, so no other app can be started like it.", id = like),
        Problem::NoPort { id } => tr!("{id} has no port: give it one in Details.", id = id),
        Problem::Port(conflict) | Problem::ControlPort(conflict) => port_conflict(conflict),
        Problem::NoClient => tr!("No AI assistant is on, so there is nowhere to add the app: add an assistant in the Overview first."),
        Problem::Clients(clients) => of_each(clients.iter().map(|(client, why)| (*client, why))),
        Problem::Client(why) => client_error(why),
        Problem::OldPlace(why) => tr!("your apps may still be where they were: {why}", why = client_error(why)),
        Problem::Description(why) => description_error(why),
        Problem::MayRun { app, port, by: Stranger::Silent } => {
            tr!("The {name} server may still run as it was: the program on port {port} does not answer.", name = app, port = port)
        }
        Problem::MayRun { app, port, by } => {
            tr!("The {name} server may still run as it was: port {port} is used {by}.", name = app, port = port, by = used_by(by))
        }
        Problem::EngineFailed { app, why } => tr!("The server is up, but the {name} engine does not start: {why}", name = app, why = why),
        Problem::NoServer(why) => no_start(why),
        Problem::Settings(why) => settings_error(why),
        Problem::Catalog(why) => catalog_error(why),
        Problem::Check(why) => check_error(why),
        Problem::Library(why) => close_error(why),
        Problem::NoFile(path) => tr!("There is no file at {path}.", path = path),
        Problem::NoFolder(path) => tr!("There is no folder at {path}.", path = path),
        Problem::NotLookedIn(folder) => tr!("The hub doesn't look for apps in {folder}.", folder = folder),
        Problem::AnyFile { app } => {
            tr!("The {name} engine can't be restricted to a folder: its command-line tool has no option for it.", name = app)
        }
        Problem::OneFolder { app } => {
            tr!("The {name} engine takes one folder only. Give it a folder that holds everything it should reach.", name = app)
        }
        Problem::SavesAnywhere { app } => {
            tr!("The {name} engine saves wherever it may use files: it has no folder of its own to save into.", name = app)
        }
        Problem::SavesElsewhere { app, folders } => {
            tr!("The {name} engine saves into one of the folders it may use: give one of {folders}.", name = app, folders = folders.join(", "))
        }
        Problem::NoLive { app, id } => tr!(
            "{name}'s command-line tool can't drive the open app: its `mcp` command has no option to attach to it. Its windowless engine (`{id}`) is all there is.",
            name = app,
            id = id
        ),
        Problem::NoControl { app, id } => tr!(
            "{name} has no control port: its tool finds the app's open window by itself, while the window lets AI agents use it. Turning {live} on is all it needs.",
            name = app,
            live = live_id(id)
        ),
    }
}

/// What uninstalling does step by step, a line each and the apps in one. `clients` are those the
/// apps are taken out of.
pub fn uninstall_steps(steps: &[Step], clients: &[&str]) -> Vec<String> {
    let turned_off = |step: &&Step| matches!(step, Step::TurnOff { .. });
    let set_up: Vec<&str> =
        steps.iter().filter_map(|step| if let Step::TurnOff { name, set_up: true, .. } = step { Some(name.as_str()) } else { None }).collect();
    let apps = if !set_up.is_empty() {
        Some(trn!(
            "Turn off {apps} and take it out of every AI assistant",
            "Turn off {apps} and take them out of every AI assistant",
            set_up.len(),
            apps = set_up.join(", ")
        ))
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
        Undone::TurnOff(error) => sentence(&problems(error)),
        Undone::Delete { path, why } => tr!("Could not delete {path}: {why}", path = path.display(), why = why),
        Undone::KeepSettings(why) => tr!("{why}: it may name custom apps still in an AI assistant", why = unreadable(why)),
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
    fn everyone() -> [Stranger; 6] {
        [Stranger::App(owned("wordcraft")), Stranger::Silent, Stranger::System, Stranger::OtherHub, Stranger::Earlier, Stranger::Program]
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

    fn broken() -> Unreadable {
        Unreadable { file: "D:/config.toml".into(), why: owned("line 3: a comma too many") }
    }

    fn settings_errors() -> [SettingsError; 5] {
        [
            SettingsError::Unreadable(broken()),
            SettingsError::Busy { lock: "D:/config.lock".into() },
            SettingsError::NoLock { lock: "D:/config.lock".into(), why: owned("access denied") },
            SettingsError::NotWritten { file: "D:/config.toml".into(), why: WriteError::ReadOnly("D:/config.toml".into()) },
            SettingsError::NotWritten { file: "D:/config.toml".into(), why: WriteError::System(owned("the disk is full")) },
        ]
    }

    fn download_errors() -> [DownloadError; 2] {
        [DownloadError::NoCurl, DownloadError::Failed { url: owned("https://example.com/a"), why: owned("no such host") }]
    }

    fn fetch_errors() -> Vec<FetchError> {
        let (app, asset, program) = (|| owned("PhotoCraft"), || owned("photocraft-cli-0.23.1.zip"), || owned("photocraft-cli"));
        let mut errors = vec![
            FetchError::ComesWithApp { app: app() },
            FetchError::NotInstalled { app: app() },
            FetchError::NotPublished { app: app() },
            FetchError::NoVersion { app: app() },
            FetchError::Busy { app: app() },
            FetchError::NotInRelease { app: app(), version: owned("0.23.1"), asset: asset() },
            FetchError::OtherSum { asset: asset() },
            FetchError::NoProgram { asset: asset(), program: program() },
            FetchError::NoDeveloper { app: app(), program: program() },
            FetchError::NotSigned { app: app(), asset: asset(), program: program() },
            FetchError::Disk { folder: "D:/tools".into(), why: owned("the disk is full") },
        ];
        errors.extend(download_errors().map(FetchError::Download));
        errors
    }

    /// Every way an assistant's settings can't be read or changed.
    fn client_errors() -> Vec<ClientError> {
        let (file, folder, why) = (|| "D:/mcp.json".into(), || "D:/backup".into(), || owned("access denied"));
        let (app, key) = (|| owned("photocraft"), || owned("mcpServers"));
        let refused = || Box::new(ClientError::Refused(owned("not allowed")));
        let mut errors = vec![
            ClientError::NotRead { file: file(), why: why() },
            ClientError::NotWritten { file: file(), why: WriteError::ReadOnly(file()) },
            ClientError::NotDeleted { file: file(), why: why() },
            ClientError::NotCopied { file: file(), folder: folder(), why: why() },
            ClientError::Busy { file: file(), lock: "D:/clients.lock".into() },
            ClientError::NoLock { lock: "D:/clients.lock".into(), why: why() },
            ClientError::AlwaysWritten { file: file() },
            ClientError::MayHave { file: file(), app: Some(app()) },
            ClientError::MayHave { file: file(), app: None },
            ClientError::UnknownFormat { client: "mine", format: owned("yaml") },
            ClientError::NoClaude,
            *refused(),
            ClientError::NotRemoved(owned("not allowed")),
            ClientError::ServerNotCopied { app: app(), folder: folder(), why: why() },
            ClientError::NotReplaced { app: app(), why: refused(), left_in: None },
            ClientError::NotReplaced { app: app(), why: refused(), left_in: Some("D:/copy.json".into()) },
            ClientError::Each(vec![(app(), ClientError::NoClaude), (owned("figcraft"), *refused())]),
        ];
        let formats = [Format::Json, Format::Jsonc, Format::Toml];
        let unfit = formats.into_iter().flat_map(|format| [Unfit::Invalid { format, why: owned("line 2") }, Unfit::OtherUnderKey { format, key: key() }]);
        let unfit = unfit.chain([Unfit::NoObject, Unfit::KeyTwice { key: key() }, Unfit::AppTwice { app: app(), key: key() }]);
        errors.extend(unfit.map(|why| ClientError::Unfit { file: file(), why }));
        errors
    }

    fn description_errors() -> [DescriptionError; 7] {
        let (id, file) = (|| owned("mine"), || "D:/mcp.json".into());
        [
            DescriptionError::BadId(id()),
            DescriptionError::AlreadyKnown(id()),
            DescriptionError::BuiltIn(id()),
            DescriptionError::NotFullPath(owned("mcp.json")),
            DescriptionError::NoFolder(file()),
            DescriptionError::HasComments(file()),
            DescriptionError::OtherFormat { file: file(), format: Format::Toml },
        ]
    }

    fn start_errors() -> [StartError; 5] {
        let ended = |why: Option<&str>| StartError::Ended { why: why.map(owned), log: "D:/x.log".into() };
        [
            StartError::PortUsed { port: 7801, by: Stranger::Program },
            StartError::NotStarted { program: "D:/crafthub.exe".into(), why: owned("access denied") },
            ended(Some("no tool")),
            ended(None),
            StartError::TooSlow { port: 7801, seconds: 25, log: "D:/x.log".into() },
        ]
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
            Step::DeleteHubFiles { home: "x".into(), keep_settings: Some(broken()) },
        ];
        let mut said = uninstall_steps(&steps, &[]);
        for (set_up, clients) in [(true, vec!["Codex"]), (false, vec!["Codex"]), (false, Vec::new())] {
            said.extend(uninstall_steps(&[turn_off(set_up), turn_off(set_up)], &clients));
        }
        said.extend(uninstall_steps(&[turn_off(true)], &[]));
        said.extend([undone(&Undone::Delete { path: "x".into(), why: owned("in use") }), undone(&Undone::KeepSettings(broken()))]);
        said.extend([None, Some(vec!["a".into(), "b".into()])].map(|programs| left_over(&LeftOver { folder: "x".into(), programs })));
        said
    }

    /// Every way an action can fail, but what another program says of it.
    fn problems_there_are() -> Vec<Problem> {
        let (id, app) = (|| owned("photocraft"), || owned("PhotoCraft"));
        let mut problems = vec![
            Problem::Unknown(id()),
            Problem::UnknownClient(owned("codexx")),
            Problem::NotAdded { id: id(), live: false },
            Problem::NotAdded { id: id(), live: true },
            Problem::NotInstalled { app: app() },
            Problem::BadId(owned("X Y")),
            Problem::LiveId(owned("x-live")),
            Problem::NoEngine { tool: owned("figcraft.exe") },
            Problem::OwnProfile { id: id() },
            Problem::NoProfile { like: owned("fork") },
            Problem::NoPort { id: id() },
            Problem::MayRun { app: app(), port: 7801, by: Stranger::Silent },
            Problem::MayRun { app: app(), port: 7801, by: Stranger::Earlier },
            Problem::NoClient,
            Problem::EngineFailed { app: app(), why: owned("no licence") },
            Problem::NoFile(owned("D:/x")),
            Problem::NoFolder(owned("D:/x")),
            Problem::NotLookedIn(owned("D:/x")),
            Problem::AnyFile { app: app() },
            Problem::OneFolder { app: app() },
            Problem::SavesAnywhere { app: app() },
            Problem::SavesElsewhere { app: app(), folders: vec![owned("D:/x"), owned("D:/y")] },
            Problem::NoLive { app: app(), id: id() },
            Problem::NoControl { app: app(), id: id() },
            Problem::Port(PortConflict::Reserved(80)),
            Problem::Port(PortConflict::Given { port: 7801, to: PortOwner::Server(ServerId { app: id(), live: true }) }),
            Problem::Port(PortConflict::Given { port: 7801, to: PortOwner::Desktop(id()) }),
        ];
        problems.extend(everyone().map(|by| Problem::Port(PortConflict::Used { port: 7801, by })));
        problems.push(Problem::NoTool { app: app() });
        problems.extend(fetch_errors().into_iter().map(Problem::Fetch));
        problems.extend(download_errors().map(|why| Problem::Catalog(UpdateError::Download(why))));
        let refusals = [Refusal::TooLarge, Refusal::NoSignature, Refusal::NotASignature, Refusal::OtherSignature, Refusal::NoApp];
        problems.extend(refusals.map(|why| Problem::Catalog(UpdateError::Refused(why))));
        problems.push(Problem::Catalog(UpdateError::NotWritten { file: "D:/catalog.toml".into(), why: WriteError::System(owned("the disk is full")) }));
        problems.extend(client_errors().into_iter().flat_map(|why| [Problem::Client(why.clone()), Problem::OldPlace(why)]));
        problems.extend(description_errors().map(Problem::Description));
        problems.extend(start_errors().map(Problem::NoServer));
        problems.extend(settings_errors().map(Problem::Settings));
        problems.extend(check_errors().into_iter().map(Problem::Check));
        let asked = CloseError::Server(CheckError::Unreachable { port: 7801 });
        let closing = [asked, CloseError::NoConnection, CloseError::NoAnswer, CloseError::Refused, CloseError::NotClosed(None)];
        problems.extend(closing.map(Problem::Library));
        problems
    }

    fn done_in_part() -> [Done; 10] {
        let app = || owned("PhotoCraft");
        [
            Done::TurnedOn { app: app() },
            Done::TurnedOff,
            Done::Removed { id: app(), stopped: true },
            Done::Removed { id: app(), stopped: false },
            Done::Changed,
            Done::ClientOn,
            Done::ClientOff { stopped: true },
            Done::ClientOff { stopped: false },
            Done::DescribedAnew { id: owned("mine") },
            Done::Forgotten { id: owned("mine") },
        ]
    }

    /// Everything the panel says for the hub's own types.
    fn everything() -> Vec<String> {
        let mut said: Vec<String> = tips().iter().map(state_tip).collect();
        said.extend(founds().iter().map(found));
        said.extend(check_errors().iter().flat_map(|why| [check_error(why), check_in_short(&why.clone().into(), Duration::from_secs(10))]));
        said.extend(uninstalling());
        said.extend(problems_there_are().iter().map(problem));
        said.extend(done_in_part().iter().map(|done| in_part(done, "PhotoCraft")));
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
            // One of them inside another.
            assert_eq!(
                undone(&Undone::KeepSettings(broken())),
                "D:/config.toml non si può leggere: line 3: a comma too many: potrebbe nominare app personalizzate ancora in un assistente AI"
            );
            let clients = vec![("Codex", ClientError::Unfit { file: "D:/config.toml".into(), why: Unfit::KeyTwice { key: owned("mcp_servers") } })];
            assert_eq!(
                problem(&Problem::Clients(clients)),
                "Codex: D:/config.toml contiene due volte `mcp_servers`, quindi è stato lasciato com'è. Correggilo, poi riprova."
            );
            let older = AppState { stale: true, tip: Some(StateTip::AppClosed), ..demo_state() };
            assert_eq!(tip(&older), "L'app è stata chiusa. La riapre il prossimo comando che ne ha bisogno.\nRiavviala per applicare le impostazioni attuali.");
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
        assert_eq!(close_error(&CloseError::NotClosed(Some(owned("no licence")))), "no licence");
        assert_eq!(undone(&Undone::Other(owned("the disk is full"))), "The disk is full");
        let clients = || Problem::Clients(vec![("Claude Code", ClientError::Refused(owned("not allowed"))), ("Codex", ClientError::NoClaude)]);
        let of_each = format!("Claude Code: Claude Code did not accept the server: not allowed\nCodex: {}", client_error(&ClientError::NoClaude));
        assert_eq!(problem(&clients()), of_each);
        let engine = || Problem::EngineFailed { app: owned("PhotoCraft"), why: owned("no licence") };
        assert_eq!(
            problems(&ActionError { done: None, problems: vec![engine(), clients()] }),
            format!("The server is up, but the PhotoCraft engine does not start: no licence\nIt could not be registered everywhere either.\n{of_each}")
        );
        assert_eq!(check_in_short(&engine().into(), Duration::ZERO), problem(&engine()), "a server that didn't start for the check");
    }

    /// What uninstalling will do, over its short form, which has it in the same way: "Spegnere", not
    /// "Spegni", as the one who does it is the hub.
    #[test]
    fn the_steps_of_uninstalling_read_as_the_list_they_explain() {
        let app = |name: &str| Step::TurnOff { id: name.to_lowercase(), name: owned(name), set_up: true };
        let one = uninstall_steps(&[app("PhotoCraft"), Step::DeleteApp("x".into())], &[]);
        assert_eq!(one, ["Turn off PhotoCraft and take it out of every AI assistant", "Delete x"]);
        crate::ui_tests::alone_in("words::tests::the_steps_of_uninstalling_read_as_the_list_they_explain", None, || {
            lang::choose("it");
            let settings = Step::DeleteHubFiles { home: "x".into(), keep_settings: Some(broken()) };
            assert_eq!(
                uninstall_steps(&[app("PhotoCraft"), app("FigCraft"), Step::DeleteApp("x".into()), settings], &[]),
                [
                    "Spegnere PhotoCraft, FigCraft e toglierle da tutti gli assistenti AI",
                    "Eliminare x",
                    "Eliminare x (token di accesso, log, backup, strumenti scaricati) e tenere config.toml, che non si può leggere",
                ]
            );
        });
    }

    #[test]
    fn a_state_with_older_settings_says_what_to_do_about_them() {
        let said = |stale: bool, tip: Option<StateTip>| super::tip(&AppState { stale, tip, ..demo_state() });
        assert_eq!(said(false, None), "");
        assert_eq!(said(false, Some(StateTip::StartsWithSession)), "No server is running: the next chat starts it.");
        assert_eq!(said(true, None), "Restart it to apply the current settings.");
        assert_eq!(
            said(true, Some(StateTip::InWindow { server: 41 })),
            "Server pid 41 · working in the app's window, which lets agents use it\nRestart it to apply the current settings."
        );
    }

    #[test]
    fn says_how_long_in_words() {
        assert_eq!([30, 5 * 60, 2 * 3600, 3 * 86_400].map(so_far), ["a minute", "5 minutes", "2 hours", "3 days"]);
        assert_eq!([600, 60, 90, 1].map(|seconds| limit(Duration::from_secs(seconds))), ["10 minutes", "1 minute", "90 seconds", "1 second"]);
    }
}
