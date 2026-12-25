//! `crafthub`: the command-line tool, the shared server, and the bridge AI clients launch.

use clap::{Parser, Subcommand};
use crafthub::clients::{Client, Format, Snapshot};
use crafthub::config::{self, Config};
use crafthub::hub::{self, AddOptions, App, Hub, Origin, StateKind};
use crafthub::{access, catalog, clients, doctor, guide, linuxapp, macapp, paths, proc, shim, token, uninstall, update_check};
use serde_json::json;
use std::fmt::Display;

#[derive(Parser)]
#[command(
    name = "crafthub",
    version,
    about = "Unofficial MCP hub for the ArtCraft app suite: one shared, windowless MCP server per app, for every AI client session."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show every app: installed or not, added or not, and what its server is doing
    #[command(alias = "status")]
    List {
        /// Only this app
        app: Option<String>,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Add and turn on every installed app that isn't in the hub yet
    Setup,
    /// Add one app: a newly installed one, or a custom build or fork with --cli
    Add {
        /// The app's id, e.g. `photocraft`; any name you like for a custom app
        id: String,
        /// The app's command-line tool, for a custom build or fork
        #[arg(long)]
        cli: Option<String>,
        /// The desktop app, for its live server, when it isn't next to the command-line tool
        #[arg(long = "app")]
        desktop: Option<String>,
        /// Display name
        #[arg(long)]
        name: Option<String>,
        /// Start it the way this known app is started, instead of working it out from its --help
        #[arg(long)]
        like: Option<String>,
        /// Port for its server (default: the app's usual port, or the next free one)
        #[arg(long)]
        port: Option<u16>,
        /// The app's settings folder, where its recent libraries are listed (repeatable)
        #[arg(long = "settings")]
        settings: Vec<String>,
        /// Only add it, don't turn it on
        #[arg(long)]
        off: bool,
    },
    /// Turn an app off and forget its settings
    Remove { id: String },
    /// Turn an app on: register it with the AI client and start its server (`all` for every added
    /// app). `<app>-live` is the app's live server, which drives the desktop app open on your screen
    On { app: String },
    /// Turn an app off: remove it from the AI client and stop its server (`all` for every added app)
    Off { app: String },
    /// Move an app's server to another port
    Port { id: String, port: u16 },
    /// Set the control port the live server opens the desktop app with (`<app> --control PORT`) and
    /// attaches to: give the app the same one when you open it yourself. An app whose window lets AI
    /// agents use it (its Preferences › AI agents) needs none
    Control {
        /// The app, or its live server
        id: String,
        port: u16,
    },
    /// Show or set the folders an app's engine may read and write
    Root {
        id: String,
        /// The folders (several for the engines that take more than one)
        dirs: Vec<String>,
        /// Lift the restriction: the engine may use any file you can (the default)
        #[arg(long)]
        anywhere: bool,
        /// For an engine that saves into one folder only (PhotoCraft): that folder, one of the
        /// folders given, or with any file, any folder
        #[arg(long, value_name = "FOLDER")]
        save: Option<String>,
    },
    /// Show the folders the hub also looks in for apps (portable apps, or apps installed somewhere
    /// unusual), with the apps in each, or add or remove one
    AppFolders {
        #[command(subcommand)]
        action: Option<FolderAction>,
    },
    /// Test an app's server with a full MCP round trip (`all`, the default, for every app that is on)
    Check { app: Option<String> },
    /// Check everything between the AI client and an app's engine, and say what to do
    Doctor { id: String },
    /// Restart an app's server (`all` for every server that is running, as after an update)
    Restart { id: String },
    /// Close the library an app has open, so the desktop app can open it
    CloseLibrary { id: String },
    /// Show where the app catalog comes from, or fetch the current one
    Catalog {
        /// Download the current catalog from getartcraft.com
        #[arg(long)]
        update: bool,
    },
    /// Show the AI clients the hub can register apps with, or enable or disable one
    Clients {
        #[command(subcommand)]
        action: Option<ClientAction>,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// For AI agents: how to set the hub up for yourself (ask your AI to run this)
    Guide,
    /// Print the MCP servers to paste into a client's settings by hand
    Snippet {
        /// One app (default: every app that is on)
        app: Option<String>,
        /// `json` for an mcpServers object, `toml` for [mcp_servers.<app>] tables
        #[arg(long, value_enum, ignore_case = true, default_value_t = Format::Json)]
        format: Format,
    },
    /// Open the control panel window
    Panel,
    /// Fetch the command-line tools of the apps installed without one (macOS: the ArtCraft launcher
    /// installs only the desktop apps), and update the ones fetched for an older version
    Tools {
        /// Only this app
        app: Option<String>,
    },
    /// Check GitHub for a newer version of Craft MCP Hub
    UpdateCheck,
    /// Take the hub off this computer: turn every app off, take it out of the AI clients, and delete
    /// the app, the programs and ~/.crafthub (the ArtCraft apps stay)
    Uninstall {
        /// Don't ask first
        #[arg(long, short)]
        yes: bool,
    },
    /// Put Craft MCP Hub in the Applications folder, so it is in Launchpad and Spotlight (macOS), or
    /// in the desktop's app menu (Linux)
    InstallApp {
        /// Also point the crafthub and crafthub-panel programs in this folder at the app's (macOS)
        #[arg(long)]
        link: Option<std::path::PathBuf>,
    },
    /// Bridge an AI client session to an app's shared server (this is what AI clients run)
    Connect { id: String },
    /// Run an app's shared server (started automatically; you don't need to run it yourself)
    #[command(hide = true)]
    Serve { id: String },
}

#[derive(Subcommand)]
enum FolderAction {
    /// Look for apps in this folder too, and in the folders inside it
    Add { folder: String },
    /// Stop looking for apps in this folder
    Remove { folder: String },
}

#[derive(Subcommand)]
enum ClientAction {
    /// Register the apps that are on with this client, and new ones from now on
    On { client: String },
    /// Take the hub's servers out of this client
    Off { client: String },
    /// Describe a client the hub doesn't know, so it can register apps with it too
    Add {
        /// A short id for the client, e.g. `windsurf`
        id: String,
        /// The client's MCP settings file, as a full path
        #[arg(long)]
        file: String,
        /// Display name
        #[arg(long)]
        name: Option<String>,
        /// The file's format. For any other, paste into it what `crafthub snippet` prints
        #[arg(long, value_enum, ignore_case = true, default_value_t = Format::Json)]
        format: Format,
        /// The object or table holding the servers (default: mcpServers for json, mcp_servers for toml)
        #[arg(long)]
        key: Option<String>,
        /// Its JSON entries carry "type": "stdio"
        #[arg(long)]
        typed: bool,
        /// It reads its settings only when it starts
        #[arg(long)]
        restart: bool,
    },
    /// Forget a client that was added with `clients add`
    Remove { id: String },
}

fn main() {
    let command = Cli::parse().command;
    if let Some(why) = access::refused() {
        eprintln!("{why}");
        proc::exit(1);
    }
    // When it can't, the servers' logs say why (see `server::run`).
    let _ = access::close_home();
    let ok = match command {
        Command::List { app, json } => list(app.as_deref(), json),
        Command::Setup => setup(),
        Command::Add { id, cli, desktop, name, like, port, settings, off } => add(&id, AddOptions { cli, desktop, name, like, port, settings }, off),
        Command::Remove { id } => done(hub::remove(&id), &format!("{id}: removed")),
        Command::On { app } => turn_on(&app),
        Command::Off { app } => turn_off(&app),
        Command::Port { id, port } => done(hub::set_port(&id, port), &format!("{id}: port {port}")),
        Command::Control { id, port } => control_port(&id, port),
        Command::Root { id, dirs, anywhere, save } => root(&id, dirs, anywhere, save),
        Command::AppFolders { action } => app_folders(action),
        Command::Check { app } => check(app.as_deref().unwrap_or("all")),
        Command::Doctor { id } => {
            warn_unreadable(&Config::load());
            report(hub::known(&id).map(|app| doctor::report(&app.id)))
        }
        Command::Restart { id } if id == "all" => restart_running(),
        Command::Restart { id } => done(hub::restart(&id), &format!("{id}: restarted")),
        Command::CloseLibrary { id } => done(hub::close_library(&id), &format!("{id}: library closed")),
        Command::Catalog { update } => show_catalog(update),
        Command::Clients { action: None, json } => list_clients(json),
        Command::Clients { action: Some(ClientAction::On { client }), .. } => set_client(&client, true),
        Command::Clients { action: Some(ClientAction::Off { client }), .. } => set_client(&client, false),
        Command::Clients { action: Some(ClientAction::Add { id, file, name, format, key, typed, restart }), .. } => {
            let options = hub::ClientOptions { name, file, format, key, typed, restart };
            report(hub::add_client(&id, options).map(|registered| match registered.as_deref() {
                None => format!("{id}: added. `crafthub clients on {id}` registers the apps that are on with it."),
                Some([]) => format!("{id}: described anew."),
                Some(apps) => format!("{id}: described anew, registered {} in it.", apps.join(", ")),
            }))
        }
        Command::Clients { action: Some(ClientAction::Remove { id }), .. } => done(hub::remove_client(&id), &format!("{id}: removed.")),
        Command::Guide => {
            warn_unreadable(&Config::load());
            print!("{}", guide::text());
            true
        }
        Command::Snippet { app, format } => snippet(app, format),
        Command::Panel => panel(),
        Command::Tools { app } => tools(app.as_deref()),
        Command::Uninstall { yes } => uninstall_hub(yes),
        Command::UpdateCheck => update_check_now(),
        Command::InstallApp { link } => install_app(link.as_deref()),
        Command::Connect { id } => {
            // Without the token no server would take the session, and say why.
            if let Err(why) = token::load() {
                eprintln!("crafthub {id}: {why}");
                proc::exit(1);
            }
            proc::exit(shim::run(&id));
        }
        Command::Serve { id } => proc::exit(hub::serve(&id)),
    };
    proc::exit(if ok { 0 } else { 1 })
}

fn done(outcome: Result<(), impl Display>, message: &str) -> bool {
    report(outcome.map(|()| message.to_string()))
}

/// Says how it went: what was done on stdout, or why not on stderr. Returns whether it worked.
fn report(outcome: Result<String, impl Display>) -> bool {
    match outcome {
        Ok(said) => {
            println!("{said}");
            true
        }
        Err(why) => {
            eprintln!("{why}");
            false
        }
    }
}

/// Says why there are no settings to show, for the commands that only show them, when their file
/// can't be read.
fn warn_unreadable(config: &Config) {
    if let Some(why) = &config.unreadable {
        eprintln!("Warning: {why}. Until it is fixed the hub shows no settings, and saves none.");
    }
}

/// The apps `which` names: one, by its id, or with `all` those that `all` finds.
fn targets(which: &str, all: fn() -> Result<Vec<App>, String>) -> Result<Vec<String>, String> {
    if which == "all" {
        Ok(all()?.into_iter().map(|app| app.id).collect())
    } else {
        Ok(vec![which.to_string()])
    }
}

fn turn_on(which: &str) -> bool {
    each(targets(which, hub::all_added), NONE_ADDED, "on", hub::turn_on)
}

fn turn_off(which: &str) -> bool {
    each(targets(which, hub::all_added_even_gone), NONE_ADDED, "off", hub::turn_off)
}

const NONE_ADDED: &str = "No apps have been added yet: `crafthub setup` adds every installed one.";

/// Restarts every server that is running. After an update they are still the previous version;
/// an app that is on with no server running needs nothing, its next session starts the new one.
fn restart_running() -> bool {
    each(targets("all", hub::all_running), "No server is running.", "restarted", hub::restart)
}

/// Does the same to each of these apps, and says how each went, or `none` when there are none.
fn each(ids: Result<Vec<String>, String>, none: &str, word: &str, action: fn(&str) -> Result<(), hub::ActionError>) -> bool {
    let ids = match ids {
        Ok(ids) => ids,
        Err(why) => {
            eprintln!("{why}");
            return false;
        }
    };
    if ids.is_empty() {
        println!("{none}");
    }
    let mut ok = true;
    for id in ids {
        match action(&id) {
            Ok(()) => println!("{id:<16} {word}"),
            Err(why) => {
                println!("{id:<16} FAILED: {why}");
                ok = false;
            }
        }
    }
    ok
}

/// Names in a sentence: "PhotoCraft", "PhotoCraft and FigCraft", "PhotoCraft, FigCraft and WordCraft".
fn in_words(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What a folder named for apps holds, in a few words.
fn apps_found(found: &[String]) -> String {
    if found.is_empty() {
        "no ArtCraft app in it or in the folders inside it".to_string()
    } else {
        in_words(found)
    }
}

fn app_folders(action: Option<FolderAction>) -> bool {
    match action {
        Some(FolderAction::Add { folder }) => report(hub::add_app_folder(&folder).map(|found| {
            let full = paths::full(&folder);
            let mut said = format!("{full}: the hub looks for apps there too. Found: {}.", apps_found(&found));
            if !found.is_empty() {
                said.push_str("\n`crafthub setup` adds and turns on the ones that aren't in the hub yet.");
            }
            said
        })),
        Some(FolderAction::Remove { folder }) => done(hub::remove_app_folder(&folder), &format!("{folder}: no longer looked in for apps")),
        None => {
            let config = Config::load();
            warn_unreadable(&config);
            let folders = config.app_folders;
            if folders.is_empty() {
                println!("The hub looks for apps where they are installed. For portable apps, or apps somewhere unusual:");
                println!("  crafthub app-folders add <folder>    (it looks in the folders inside it too)");
                return true;
            }
            println!("Besides where apps are installed, the hub looks for them in:");
            for folder in &folders {
                let there = if std::path::Path::new(folder).is_dir() {
                    apps_found(&hub::apps_in(std::slice::from_ref(folder)))
                } else {
                    "the folder isn't there".to_string()
                };
                println!("  {folder}  ({there})");
            }
            true
        }
    }
}

fn origin(app: &App) -> &'static str {
    match app.origin {
        Origin::Official => "official",
        Origin::Community => "community",
        Origin::Custom => "custom",
    }
}

fn list(only: Option<&str>, as_json: bool) -> bool {
    let hub = Hub::load();
    warn_unreadable(&hub.config);
    let unknown = hub.config.unknown(None);
    if !unknown.is_empty() {
        eprintln!("Warning: config.toml has settings this version doesn't know, which do nothing: {}.", unknown.join(", "));
    }
    // By its name in ArtCraft's list too, when that has changed since it was added.
    let only = only.map(|id| hub.app(id).map_or_else(|| id.to_string(), |app| app.id));
    let apps: Vec<App> = hub.apps().into_iter().filter(|app| only.as_ref().is_none_or(|id| app.id == *id)).collect();
    if apps.is_empty() {
        eprintln!("No such app. `crafthub list` shows every app the hub knows.");
        return false;
    }
    let registered = Snapshot::take(&hub.config);
    let states = hub::states(&apps, &registered);
    let rows: Vec<(App, hub::AppState)> = apps.into_iter().zip(states).collect();
    if as_json {
        let items: Vec<_> = rows
            .iter()
            .map(|(app, state)| {
                json!({
                    "id": app.id, "name": app.name, "origin": origin(app), "installed": app.installed(), "added": app.configured,
                    "port": app.port, "state": state.kind.label(), "detail": state.detail, "library": state.library,
                    "missingIn": state.partial, "files": app.files().map(|files| files.folders),
                    "savesInto": app.files().and_then(|files| files.save), "engine": app.engine_command(), "server": state.status,
                    "liveOf": app.live.as_ref().map(|live| &live.base), "control": app.live.as_ref().map(|live| live.control),
                    "opensApp": app.desktop_command(), "canGoLive": app.can_go_live(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&items).unwrap_or_default());
        return true;
    }
    let client_names: Vec<&str> = registered.clients().map(|client| client.name).collect();
    if client_names.is_empty() {
        println!("AI clients: none enabled (`crafthub clients` lists them)\n");
    } else {
        println!("AI clients: {}\n", client_names.join(", "));
    }
    if !hub.config.app_folders.is_empty() {
        println!("Also looks for apps in: {}\n", hub.config.app_folders.join(", "));
    }
    println!("{:<16} {:<6} {:<14} DETAIL", "APP", "PORT", "STATE");
    for (app, state) in &rows {
        let port = if app.port == 0 || state.kind == StateKind::NotInstalled { "-".to_string() } else { app.port.to_string() };
        let mut detail = state.detail.clone();
        if let Some(library) = &state.library {
            detail = format!("{detail} · library: {library}");
        }
        if state.stale {
            detail = format!("{detail} · restart to apply settings");
        }
        if let Some(missing) = &state.partial {
            detail = format!("{detail} · {missing}: `crafthub on {}` registers it there", app.id);
        }
        if app.origin != Origin::Official {
            detail = format!("{detail} [{}]", origin(app));
        }
        println!("{:<16} {:<6} {:<14} {}", app.id, port, state.kind.label().to_lowercase(), detail.trim_start_matches(" · ").trim());
    }
    let new = rows.iter().filter(|(_, s)| s.kind == StateKind::New).count();
    if new > 0 {
        println!("\n{new} installed app(s) not added yet: `crafthub setup` adds and turns them on.");
    }
    // `crafthub on` can't register an app with Claude Code without its program: say what can.
    if registered.clients().any(|client| client.id == clients::CLAUDE_CODE) && !clients::claude_found() {
        println!("\n{}.", clients::NO_CLAUDE);
    }
    // The apps whose tool can also drive their open desktop app, and don't do it yet.
    let set_up: Vec<&str> = rows.iter().filter_map(|(app, _)| app.live.as_ref().map(|live| live.base.as_str())).collect();
    let can: Vec<&str> =
        rows.iter().filter(|(app, _)| app.can_go_live() && app.installed() && !set_up.contains(&app.id.as_str())).map(|(app, _)| app.id.as_str()).collect();
    if only.is_none() && !can.is_empty() {
        println!("\nAlso with the app open on your screen, to watch and correct the work: {}.", can.join(", "));
        println!("`crafthub on <app>-live` adds that server next to the windowless one.");
    }
    // What the last check found; `list` itself never goes online.
    if let Some(newer) = update_check::known_newer() {
        println!("\nCraft MCP Hub {} is available (this is {}): {}", newer.version, crafthub::VERSION, newer.url);
    }
    true
}

fn update_check_now() -> bool {
    if update_check::disabled() {
        println!("The update check is turned off (CRAFTHUB_NO_UPDATE_CHECK).");
        return true;
    }
    report(match update_check::newer(true) {
        Ok(Some(newer)) => Ok(format!(
            "Craft MCP Hub {} is available (this is {}).\nWhat's new: {}\nTo update, run the install command again:\n  {}",
            newer.version,
            crafthub::VERSION,
            newer.url,
            update_check::how_to_update()
        )),
        Ok(None) => Ok(format!("Craft MCP Hub {} is the latest version.", crafthub::VERSION)),
        Err(why) => Err(format!("Could not check for a newer version: {why}")),
    })
}

fn setup() -> bool {
    if let Err(why) = config::ensure_writable() {
        eprintln!("{why}");
        return false;
    }
    let enabled = clients::enabled(&Config::load());
    if enabled.is_empty() {
        eprintln!("{}", hub::no_client_hint());
        return false;
    }
    let results = hub::setup();
    if results.is_empty() {
        println!("Nothing new: every installed app is already in the hub. (`crafthub list` shows them, `crafthub on all` turns them on.)");
        return true;
    }
    let mut ok = true;
    for (app, outcome) in &results {
        let port = Hub::load().app(&app.id).map_or(app.port, |a| a.port);
        match outcome {
            Ok(()) => println!("{:<16} on, port {port}", app.id),
            Err(why) => {
                println!("{:<16} FAILED: {why}", app.id);
                ok = false;
            }
        }
    }
    let ids: Vec<&str> = results.iter().map(|(app, _)| app.id.as_str()).collect();
    if let Some(said) = where_to_use(&ids, "them") {
        println!("\n{said}");
    }
    ok
}

/// The enabled clients that have at least one of these apps, and what to do there to use them; `None`
/// when no client has.
fn where_to_use(ids: &[&str], them: &str) -> Option<String> {
    let registered = Snapshot::take(&Config::load());
    let have: Vec<&str> = ids.iter().flat_map(|id| registered.of(id).ours).map(|client| client.id).collect();
    let clients: Vec<&Client> = registered.clients().filter(|client| have.contains(&client.id)).collect();
    (!clients.is_empty()).then(|| format!("Registered in {}. {}", client_names(&clients), to_use(&clients, them)))
}

fn client_names(clients: &[&Client]) -> String {
    in_words(&clients.iter().map(|client| client.name.to_string()).collect::<Vec<_>>())
}

/// What to do in the clients where apps were just registered: some read their servers only when they
/// start.
fn to_use(clients: &[&Client], them: &str) -> String {
    let (restart, open): (Vec<&Client>, Vec<&Client>) = clients.iter().partition(|client| client.needs_restart);
    let restart_them = client_names(&restart);
    match (open.is_empty(), restart.is_empty()) {
        (true, _) => format!("Restart {restart_them} to load {them}."),
        (false, true) => format!("Open a new session there to use {them}."),
        (false, false) => format!("Open a new session there to use {them}; restart {restart_them} first."),
    }
}

/// `crafthub root`: show or set the folders an app's engine may read and write, and for one that
/// saves into one folder only, that folder.
fn root(id: &str, dirs: Vec<String>, anywhere: bool, save: Option<String>) -> bool {
    if anywhere && !dirs.is_empty() {
        eprintln!("Give folders or --anywhere, not both.");
        return false;
    }
    // Changing them: settings that can't be read are the reason, not a custom app missing from them.
    let changes = !dirs.is_empty() || anywhere || save.is_some();
    if changes {
        if let Err(why) = config::ensure_writable() {
            eprintln!("{why}");
            return false;
        }
    }
    warn_unreadable(&Config::load());
    // A live server works with its app's folders: those are what is changed, and said.
    let app = match hub::known(id).and_then(|app| if changes { hub::known(app.base_id()) } else { Ok(app) }) {
        Ok(app) => app,
        Err(why) => {
            eprintln!("{why}");
            return false;
        }
    };
    let id = app.id.as_str();
    let shown = |app: &App| match app.files() {
        None => format!("{}: this engine can't be restricted to a folder (its command-line tool has no option for it).", app.id),
        Some(files) => format!("{}: {}.", app.id, files.describe()),
    };
    if !changes {
        println!("{}", shown(&app));
        return true;
    }
    // A save folder alone keeps the folders as they are.
    let dirs = if dirs.is_empty() && !anywhere { app.files().map(|files| files.folders).unwrap_or_default() } else { dirs };
    if let Err(problem) = hub::set_roots(id, &dirs, save.as_deref()) {
        eprintln!("{problem}");
        return false;
    }
    match Hub::load().app(id) {
        Some(app) => println!("{}", shown(&app)),
        None => println!("{id}: done."),
    }
    true
}

/// `crafthub control`: the port of the desktop app's control server, for the app's live server.
fn control_port(id: &str, port: u16) -> bool {
    if !done(hub::set_control(id, port), &format!("{id}: the live server opens the app with --control {port} and attaches to it there.")) {
        return false;
    }
    let base = hub::live_base(id).unwrap_or_else(|| id.to_string());
    if let Some(live) = Hub::load().app(&hub::live_id(&base)).filter(|live| !live.configured || !clients::registered_anywhere(&live.id)) {
        println!("It isn't on yet: `crafthub on {}` turns it on.", live.id);
    }
    true
}

/// `crafthub snippet`: the servers as text, for a client whose settings the hub can't edit.
fn snippet(app: Option<String>, format: Format) -> bool {
    match servers_to_paste(app, format) {
        Ok(text) => {
            print!("{text}");
            true
        }
        Err(why) => {
            eprintln!("{why}");
            false
        }
    }
}

fn servers_to_paste(app: Option<String>, format: Format) -> Result<String, String> {
    let apps: Vec<String> = match app {
        Some(app) => {
            warn_unreadable(&Config::load());
            vec![hub::known(&app)?.id]
        }
        None => {
            let on = hub::all_on()?;
            // Nothing is on yet: every app that has been added, so there is something to paste.
            let apps = if on.is_empty() { hub::all_added()? } else { on };
            apps.into_iter().map(|app| app.id).collect()
        }
    };
    if apps.is_empty() {
        return Err(NONE_ADDED.to_string());
    }
    clients::snippet(&apps, format).map_err(|why| why.to_string())
}

/// `crafthub clients`: the AI clients the hub knows, which are on this computer, which are enabled.
fn list_clients(as_json: bool) -> bool {
    let config = Config::load();
    warn_unreadable(&config);
    let enabled = clients::enabled(&config);
    let is_enabled = |id: &str| enabled.iter().any(|e| e.id == id);
    if as_json {
        let items: Vec<_> = clients::all_in(&config)
            .iter()
            .map(|client| {
                json!({
                    "id": client.id, "name": client.name, "builtIn": clients::is_built_in(client.id), "found": client.detected(),
                    "enabled": is_enabled(client.id), "settings": client.settings_file(), "needsRestart": client.needs_restart,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&items).unwrap_or_default());
        return true;
    }
    println!("{:<16} {:<20} {:<10} {:<8} SETTINGS", "CLIENT", "NAME", "FOUND", "ENABLED");
    for client in clients::all_in(&config) {
        let found = if client.detected() { "yes" } else { "-" };
        println!(
            "{:<16} {:<20} {:<10} {:<8} {}",
            client.id,
            client.name,
            found,
            if is_enabled(client.id) { "yes" } else { "-" },
            client.settings_file().display()
        );
    }
    if is_enabled(clients::CLAUDE_CODE) && !clients::claude_found() {
        println!("\n{}.", clients::NO_CLAUDE);
    }
    for problem in clients::all_in(&config).iter().filter_map(|client| client.problem()) {
        println!("\n{problem}");
    }
    println!("\n`crafthub clients on <client>` registers the apps that are on with it; `off` takes them out again.");
    println!("A client that isn't listed: `crafthub clients add <id> --file <its MCP settings file>` (see `crafthub guide`).");
    true
}

fn set_client(id: &str, on: bool) -> bool {
    let name = clients::get(id).map_or(id, |client| client.name);
    if !on {
        return done(hub::disable_client(id), &format!("{name}: disabled, the hub's servers were taken out of it."));
    }
    let found = clients::get(id).is_none_or(|client| client.detected());
    report(hub::enable_client(id).map(|apps| {
        let absent = if found { String::new() } else { format!("\n{name} was not found on this computer: it is ready for when it is installed.") };
        if apps.is_empty() {
            format!("{name}: enabled. No app is on yet: `crafthub on <app>` registers one.{absent}")
        } else {
            let to_use = clients::get(id).map(|client| to_use(&[client], "them")).unwrap_or_default();
            format!("{name}: enabled, registered {}. {to_use}{absent}", apps.join(", "))
        }
    }))
}

fn add(id: &str, options: AddOptions, stay_off: bool) -> bool {
    let app = match hub::add(id, options) {
        Ok(app) => app,
        Err(why) => {
            eprintln!("{why}");
            return false;
        }
    };
    println!("{}: added on port {}", app.id, app.port);
    println!("  engine: {}", crafthub::proc::display_command(&app.engine_command().unwrap_or_default()));
    if app.profile.library {
        println!("  libraries: opened by the AI client (library_list, library_open); recent ones read from {}", app.profile.settings.join(", "));
    }
    if stay_off {
        return true;
    }
    report(hub::turn_on(id).map(|()| format!("{id}: on. {}", where_to_use(&[&app.id], "it").unwrap_or_default())))
}

fn check(which: &str) -> bool {
    let ids = match targets(which, hub::all_on) {
        Ok(ids) => ids,
        Err(why) => {
            eprintln!("{why}");
            return false;
        }
    };
    if ids.is_empty() {
        println!("No app is on.");
    }
    let mut ok = true;
    for id in ids {
        match hub::check(&id) {
            Ok(result) => println!("{id:<16} OK      {} tools in {} ms ({})", result.tools, result.millis, result.server),
            Err(why) => {
                println!("{id:<16} FAILED  {why}");
                ok = false;
            }
        }
    }
    ok
}

fn show_catalog(update: bool) -> bool {
    if update {
        match catalog::update() {
            Ok(count) => println!("Downloaded the catalog and checked its signature: {count} apps."),
            Err(why) => {
                eprintln!("{why}");
                return false;
            }
        }
    }
    let catalog = catalog::load();
    println!("{} apps, from {}", catalog.apps.len(), catalog.source);
    for skipped in &catalog.skipped {
        println!("{skipped}");
    }
    if !catalog.skipped.is_empty() && !catalog.signed {
        println!("`crafthub catalog --update` downloads a signed copy.");
    }
    for app in &catalog.apps {
        println!("  {:<16} {:<16} {}", app.id, app.name, app.tagline);
    }
    true
}

/// The macOS app in Applications, or the entry in the Linux desktop's app menu.
fn install_app(link: Option<&std::path::Path>) -> bool {
    let installed = if cfg!(target_os = "linux") {
        match link {
            Some(_) => Err("--link is for the macOS app: on Linux the programs stay where they are.".to_string()),
            None => linuxapp::install().map(|entry| format!("Installed {} (in the app menu as \"{}\").", entry.display(), crafthub::APP_NAME)),
        }
    } else {
        macapp::install(link).map(|bundle| format!("Installed {} (in Launchpad and Spotlight as \"{}\").", bundle.display(), crafthub::APP_NAME))
    };
    report(installed)
}

fn uninstall_hub(yes: bool) -> bool {
    use std::io::{BufRead, IsTerminal, Write};
    let plan = uninstall::plan(&Hub::load().apps());
    if plan.is_empty() {
        println!("Craft MCP Hub is not installed here: there is nothing to remove.");
        return true;
    }
    println!("Uninstalling Craft MCP Hub will:");
    for step in &plan {
        println!("  - {step}");
    }
    println!("The ArtCraft apps themselves are not touched.");
    if !yes {
        if !std::io::stdin().is_terminal() {
            eprintln!("Run `crafthub uninstall --yes` to uninstall without being asked.");
            return false;
        }
        print!("Uninstall? [y/N] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        let _ = std::io::stdin().lock().read_line(&mut answer);
        if !matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
            println!("Nothing was changed.");
            return true;
        }
    }
    let mut ok = true;
    let uninstalled = uninstall::run(|_| {});
    for (_, what, outcome) in uninstalled.done {
        match outcome {
            Ok(()) => println!("{what}"),
            Err(why) => {
                ok = false;
                eprintln!("{why}");
            }
        }
    }
    let to_do: Vec<String> = uninstalled.left_over.iter().map(ToString::to_string).collect();
    if !to_do.is_empty() {
        println!("\nAlmost done. {}", to_do.join("\n"));
    } else if ok {
        println!("\nCraft MCP Hub is uninstalled.");
    } else {
        eprintln!("\nUninstalled, except for what is listed above.");
    }
    ok
}

/// Fetches the command-line tools the hub can fetch, and says what happened to each.
fn tools(only: Option<&str>) -> bool {
    let outcomes = match hub::fetch_tools(only) {
        Ok(outcomes) => outcomes,
        Err(why) => {
            eprintln!("{why}");
            return false;
        }
    };
    if outcomes.is_empty() {
        println!("Nothing to fetch: every installed app has its command-line tool.");
        return true;
    }
    let mut ok = true;
    for (name, outcome) in outcomes {
        match outcome {
            Ok(what) => println!("{name}: {what}"),
            Err(why) => {
                ok = false;
                eprintln!("{name}: {why}");
            }
        }
    }
    ok
}

fn panel() -> bool {
    // On macOS the app, when installed, so the panel has its name and icon in the Dock.
    let exe = paths::panel_exe();
    if cfg!(target_os = "macos") && macapp::open(&exe) {
        return true;
    }
    if !exe.is_file() {
        eprintln!("The control panel ({}) is not installed next to crafthub.", exe.display());
        return false;
    }
    match std::process::Command::new(&exe).spawn() {
        Ok(_) => true,
        Err(e) => {
            eprintln!("Could not open the control panel: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;
    use clap::CommandFactory;

    const TECHNICAL: &str = include_str!("../../TECHNICAL.md");

    /// A command line as the documents write it, with something in place of what is in angle brackets.
    fn filled_in(line: &str) -> Vec<String> {
        let mut words = String::new();
        let mut rest = line;
        while let Some((before, after)) = rest.split_once('<') {
            let (name, after) = after.split_once('>').unwrap_or_else(|| panic!("{line}"));
            words.push_str(before);
            words.push_str(match name {
                "port" => "7801",
                "command" => "list",
                _ => "something",
            });
            rest = after.trim_start_matches('…');
        }
        words.push_str(rest);
        // What is in quotes is one word.
        let parts = words.split('"').enumerate();
        parts.flat_map(|(n, part)| if n % 2 == 1 { vec![part.to_string()] } else { part.split_whitespace().map(str::to_string).collect() }).collect()
    }

    fn accepts(line: &str) {
        match Cli::try_parse_from(filled_in(line)).map(|_| ()) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::DisplayHelp => {}
            Err(e) => panic!("`{line}`: {e}"),
        }
    }

    /// The lines of a text that are commands to run as they are, without what is said after them.
    fn commands(text: &str) -> Vec<&str> {
        let lines = text.lines().map(str::trim_start).filter(|line| line.starts_with("crafthub "));
        lines.map(|line| line.split("  ").next().unwrap_or(line)).map(|line| line.split(" #").next().unwrap_or(line).trim()).collect()
    }

    /// An AI agent runs the guide's commands as they are written, and a person the documents'.
    #[test]
    fn every_command_the_guide_and_the_documents_give_is_accepted() {
        let guide = guide::text_for(&guide::Here::default());
        let guided = commands(&guide);
        assert!(guided.len() > 10, "{guided:?}");
        // Also the ones in a sentence.
        let said: Vec<&str> = guide.split('`').skip(1).step_by(2).filter(|said| said.starts_with("crafthub ")).collect();
        assert!(said.len() > 10, "{said:?}");
        let documented = [commands(TECHNICAL), commands(include_str!("../../README.md"))].concat();
        assert!(documented.len() > 10, "{documented:?}");
        guided.into_iter().chain(said).chain(documented).for_each(accepts);
    }

    /// Each is told of in TECHNICAL.md, in the table of commands or where it belongs.
    #[test]
    fn every_command_is_in_the_documents() {
        Cli::command().debug_assert();
        let cli = Cli::command();
        let missing: Vec<&str> = cli
            .get_subcommands()
            .filter(|command| !command.is_hide_set())
            .map(|command| command.get_name())
            .filter(|name| !TECHNICAL.contains(&format!("`crafthub {name}")))
            .collect();
        assert_eq!(missing, Vec::<&str>::new(), "not in TECHNICAL.md");
    }
}
