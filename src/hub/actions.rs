//! What the hub does to apps: add, turn on and off, restart, remove, and change their ports, folders
//! and AI clients, each a step the command line and the panel share.

use super::*;

pub(super) fn unknown(id: &str) -> String {
    format!("`{id}` is not an app the hub knows. `crafthub list` shows them; a custom build is added with `crafthub add {id} --cli <path>`.")
}

/// What each port the hub has given out is for: an app's server, a live server, or a desktop
/// app's control server (`figcraft-live control`).
pub(super) fn port_owners(config: &Config) -> Vec<(String, u16)> {
    let mut owners = Vec::new();
    for (id, app) in &config.apps {
        owners.push((id.clone(), app.port));
        if let Some(live) = app.live {
            owners.push((live_id(id), live.port));
            owners.push((format!("{} control", live_id(id)), live.control));
        }
    }
    owners
}

/// Why this port can't be given to `owner` (a server, or a live server's `<id> control`), from the
/// ports the hub has already given out; `None` when it can.
pub(super) fn port_taken(config: &Config, owner: &str, port: u16) -> Option<String> {
    if port < 1024 {
        return Some(format!("Port {port} is reserved by the system: use 1024 or higher."));
    }
    let (other, _) = port_owners(config).into_iter().find(|(other, given)| other != owner && *given == port)?;
    let what = match other.strip_suffix(" control") {
        Some(live) => format!("the desktop app of {live} (its control port)"),
        None => other,
    };
    Some(format!("Port {port} is already given to {what}."))
}

/// Why this app can't use the port, or `None` when it can.
pub fn port_conflict(config: &Config, id: &str, port: u16) -> Option<String> {
    if let Some(taken) = port_taken(config, id, port) {
        return Some(taken);
    }
    match control::status(port) {
        Probe::Down => None,
        Probe::Up(status) if status.app == id => None,
        Probe::Up(status) => Some(format!("Port {port} is already used by the hub server of {}.", status.app)),
        Probe::Foreign(who) => Some(format!("Port {port} is already used by {who}.")),
    }
}

/// A port for an app: the one it would prefer if no other app has it, else the first one from
/// 7830 that no app has, no known app uses by default and nothing is listening on.
pub fn free_port(config: &Config, preferred: Option<u16>) -> u16 {
    let given = config.ports();
    let taken = |port: u16| given.contains(&port);
    if let Some(port) = preferred.filter(|p| !taken(*p) && !control::port_in_use(*p)) {
        return port;
    }
    let reserved = profiles::reserved_ports();
    (profiles::FIRST_FREE_PORT..u16::MAX).find(|p| !taken(*p) && !reserved.contains(p) && !control::port_in_use(*p)).unwrap_or(profiles::FIRST_FREE_PORT)
}

#[derive(Debug, Default, Clone)]
pub struct AddOptions {
    /// The command-line tool of a custom app (or of a catalog app installed somewhere unusual).
    pub cli: Option<String>,
    /// The desktop app, for one that isn't next to its command-line tool.
    pub desktop: Option<String>,
    pub name: Option<String>,
    /// Start it like this known app instead of working it out from its help.
    pub like: Option<String>,
    pub port: Option<u16>,
    /// The app's settings folders, where its recent libraries are listed.
    pub settings: Vec<String>,
}

/// A path as a full one, against the current folder; as given when that can't be done.
pub(super) fn absolute(path: &str) -> String {
    std::path::absolute(path).map_or_else(|_| path.to_string(), |full| full.to_string_lossy().into_owned())
}

/// Whether `id` can be an app's id: lowercase letters, digits and dashes, not starting with a dash.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !id.starts_with('-')
}

/// Adds an app to the hub: gives it a port and works out how to start it. It is not turned on.
pub fn add(id: &str, options: AddOptions) -> Result<App, String> {
    Config::load().writable()?;
    if !valid_id(id) {
        return Err(format!("`{id}` can't be an app id: use lowercase letters, digits and dashes."));
    }
    if id.ends_with(LIVE_SUFFIX) {
        return Err(format!("`{id}` can't be an app id: names ending in {LIVE_SUFFIX} are for the apps' live servers (`crafthub on <app>{LIVE_SUFFIX}`)."));
    }
    let hub = Hub::load();
    let listed = hub.catalog.get(id).cloned();
    let mut saved = hub.config.apps.get(id).cloned().unwrap_or_default();
    let mut profile = profiles::builtin(id).cloned().unwrap_or_default();

    let cli = match &options.cli {
        Some(path) => {
            if !Path::new(path).is_file() {
                return Err(format!("There is no file at {path}."));
            }
            // Kept as a full path: the server starts it from another folder.
            saved.cli = vec![absolute(path)];
            // A catalog app installed somewhere unusual keeps its own profile.
            saved.custom = listed.is_none();
            saved.cli.clone()
        }
        None if !saved.cli.is_empty() => saved.cli.clone(),
        None => match &listed {
            Some(listed) => ensure_cli(listed)?,
            None => return Err(unknown(id)),
        },
    };
    if let Some(name) = options.name {
        saved.name = Some(name);
    }
    if let Some(desktop) = options.desktop {
        if !Path::new(&desktop).is_file() {
            return Err(format!("There is no file at {desktop}."));
        }
        saved.desktop = Some(absolute(&desktop));
    }

    // A custom app, or one whose profile isn't verified, is started the way a known app is
    // (--like) or the way its own help suggests.
    if let Some(like) = &options.like {
        let model = profiles::builtin(like).filter(|p| !p.probe).ok_or_else(|| format!("`{like}` has no verified profile to copy."))?;
        profile = model.clone();
        profile.settings.clear();
    } else if saved.custom || profile.probe {
        let default_port = profile.port;
        profile = profiles::probe(&cli)?;
        profile.port = default_port;
    }
    if saved.custom || options.like.is_some() || profiles::builtin(id).is_none_or(|p| p.probe) {
        saved.args = Some(profile.args.clone());
        saved.library = Some(profile.library);
        saved.root_flags = Some(profile.root_flags.clone());
        saved.multi_root = Some(profile.multi_root);
        saved.root_required = Some(profile.root_required);
        saved.any_args = (!profile.any_args.is_empty()).then(|| profile.any_args.clone());
        saved.attach = profile.live.clone();
        if profile.library {
            let name = saved.name.clone().or_else(|| listed.as_ref().map(|l| l.name.clone())).unwrap_or_else(|| id.to_string());
            let folders = if options.settings.is_empty() { saved.settings.clone().unwrap_or_else(|| vec![name]) } else { options.settings.clone() };
            saved.settings = Some(folders);
        }
    }

    // The settings as they are now, under the lock: a download above may have taken minutes, and
    // the panel or another command may have changed them meanwhile.
    let _lock = config::lock()?;
    let mut config = Config::load();
    let wanted = options.port.or((saved.port != 0).then_some(saved.port));
    saved.port = match wanted {
        Some(port) => {
            if let Some(conflict) = port_conflict(&config, id, port) {
                return Err(conflict);
            }
            port
        }
        None => free_port(&config, if saved.custom { None } else { profile.port }),
    };
    config.apps.insert(id.to_string(), saved);
    config.save()?;
    Hub::load().app(id).ok_or_else(|| unknown(id))
}

/// The app's command-line tool: the one installed, else (macOS) the one the hub fetches for it.
pub(super) fn ensure_cli(listed: &CatalogApp) -> Result<Vec<String>, String> {
    if let Some(cli) = discover::find_cli(listed, &Config::load().app_folders) {
        return Ok(cli);
    }
    if discover::cli_fetchable(listed) {
        return fetch::fetch_cli(listed).map(|program| vec![program.to_string_lossy().into_owned()]);
    }
    Err(format!(
        "{} is not installed (its command-line tool was not found). If it is somewhere unusual, as a portable app is, add its folder with `crafthub app-folders add <folder>`, or pass --cli <path>.",
        listed.name
    ))
}

/// Fetches the tool again when the launcher has updated the desktop app since it was fetched, and
/// stops the server running the old one. A failure keeps the tool there is.
pub(super) fn refresh_fetched(app: &App) {
    let hub = Hub::load();
    let Some(listed) = hub.catalog.get(&app.id) else { return };
    if fetch::outdated(listed) && fetch::fetch_cli(listed).is_ok() && app.port != 0 {
        if let Probe::Up(running) = control::status(app.port) {
            if running.app == app.id {
                control::shutdown(app.port, &app.id);
            }
        }
    }
}

/// An app's name and what happened when its tool was fetched.
pub type Fetched = (String, Result<String, String>);

/// Fetches the command-line tool of every app whose desktop app is installed without one, and
/// updates the ones fetched for an older version. Returns each app's outcome.
pub fn fetch_tools(only: Option<&str>) -> Result<Vec<Fetched>, String> {
    let hub = Hub::load();
    let apps: Vec<&CatalogApp> = match only {
        Some(id) => vec![hub.catalog.get(id).ok_or_else(|| unknown(id))?],
        None => hub.catalog.apps.iter().filter(|a| discover::mac_bundle(a).is_some()).collect(),
    };
    Ok(apps
        .into_iter()
        .filter_map(|listed| {
            let found = discover::find_cli(listed, &hub.config.app_folders);
            let fetched_here = found.as_ref().and_then(|cli| cli.first()).is_some_and(|p| Path::new(p).starts_with(paths::tools_dir()));
            let outcome = if found.is_some() && !(fetched_here && fetch::outdated(listed)) {
                only?;
                Ok(format!("already installed ({})", found.unwrap_or_default().join(" ")))
            } else {
                fetch::fetch_cli(listed).map(|program| format!("fetched {} ({})", fetch::fetched_version(listed).unwrap_or_default(), program.display()))
            };
            Some((listed.name.clone(), outcome))
        })
        .collect())
}

/// Brings the command-line tool the hub fetched for the app up to the desktop app's version, or
/// fetches it when it has gone missing. `Ok(true)` when a new tool was put in place, `Ok(false)` when
/// there was nothing to do (including an app whose tool the hub didn't fetch).
pub fn update_tool(id: &str) -> Result<bool, String> {
    let hub = Hub::load();
    let Some(listed) = hub.catalog.get(id) else { return Ok(false) };
    // A tool the user chose by path is theirs to update.
    if hub.config.apps.get(id).is_some_and(|saved| !saved.cli.is_empty()) {
        return Ok(false);
    }
    let found = discover::find_cli(listed, &hub.config.app_folders);
    let fetched_here = found.as_ref().and_then(|cli| cli.first()).is_some_and(|p| Path::new(p).starts_with(paths::tools_dir()));
    let needed = match &found {
        None => discover::cli_fetchable(listed),
        Some(_) => fetched_here && fetch::outdated(listed),
    };
    if !needed {
        return Ok(false);
    }
    fetch::fetch_cli(listed).map(|_| true)
}

/// Starts the app's server (restarting one that runs with other settings) and waits for its engine.
pub(super) fn start_server(app: &App) -> Result<(), String> {
    if app.engine_command().is_none() {
        return Err(format!("{} is not installed.", app.name));
    }
    if let Probe::Up(running) = control::status(app.port) {
        if running.app == app.id && stale(app, &running) {
            control::shutdown(app.port, &app.id);
        }
    }
    let mut status = control::ensure_server(&app.id, app.port, Duration::from_secs(25))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while status.engine.state == "starting" && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(250));
        match control::status(app.port) {
            Probe::Up(now) => status = *now,
            _ => break,
        }
    }
    if status.engine.state == "failed" {
        return Err(format!("The server is up, but the {} engine does not start: {}", app.name, status.last_error));
    }
    Ok(())
}

/// Turns an app on: adds it if needed, registers it with the client, starts its server. For an
/// app's live server the app is added too (not turned on), and the live server given its ports.
pub fn turn_on(id: &str) -> Result<(), String> {
    Config::load().writable()?;
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    let app = match &app.live {
        Some(live) => {
            let base = live.base.clone();
            set_up(&base)?;
            set_up_live(&base, None, None)?
        }
        None => set_up(id)?,
    };
    let config = Config::load();
    if let Some(conflict) = port_conflict(&config, id, app.port) {
        return Err(conflict);
    }
    let enabled = clients::enabled(&config);
    if enabled.is_empty() {
        return Err(no_client_hint());
    }
    let failures: Vec<String> = enabled.iter().filter_map(|client| client.register(id).err().map(|why| format!("{}: {why}", client.name))).collect();
    if failures.len() == enabled.len() {
        return Err(failures.join("\n"));
    }
    start_server(&app)?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("{} is on, but could not be registered everywhere.\n{}", app.name, failures.join("\n")))
    }
}

/// Makes sure an app can be started: its tool is there (fetched first, where the hub fetches it)
/// and it has been added. Returns it.
pub(super) fn set_up(id: &str) -> Result<App, String> {
    let mut app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if !app.installed() && app.fetchable {
        let hub = Hub::load();
        ensure_cli(hub.catalog.get(id).ok_or_else(|| unknown(id))?)?;
        app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    } else if app.installed() {
        refresh_fetched(&app);
    }
    if !app.installed() {
        return Err(format!("{} is not installed.", app.name));
    }
    if !app.configured {
        app = add(id, AddOptions::default())?;
    }
    Ok(app)
}

/// What to tell someone who turns an app on while no AI client is enabled.
pub fn no_client_hint() -> String {
    let found: Vec<&str> = clients::all().iter().filter(|client| client.detected()).map(|client| client.id).collect();
    let found = if found.is_empty() {
        "none of the clients the hub knows was found on this computer".to_string()
    } else {
        format!("found on this computer: {}", found.join(", "))
    };
    format!("No AI client is enabled, so there is nowhere to register the app. Enable one with `crafthub clients on <client>` ({found}).")
}

/// Turns an app off: removes it from every client and stops its server.
pub fn turn_off(id: &str) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    // Every client the hub knows, not only the enabled ones: nothing of ours is left behind.
    let failures: Vec<String> = clients::all().iter().filter_map(|client| client.unregister(id).err().map(|why| format!("{}: {why}", client.name))).collect();
    if app.port != 0 {
        control::shutdown(app.port, id);
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// Starts registering apps with a client, beginning with the ones that are on. Returns their ids.
pub fn enable_client(id: &str) -> Result<Vec<String>, String> {
    Config::load().writable()?;
    let client = clients::get(id).ok_or_else(|| unknown_client(id))?;
    let on: Vec<String> = Hub::load().apps().into_iter().filter(|app| clients::registered_anywhere(&app.id)).map(|app| app.id).collect();
    {
        let _lock = config::lock()?;
        let mut config = Config::load();
        let mut ids: Vec<String> = clients::enabled(&config).iter().map(|c| c.id.to_string()).collect();
        if !ids.iter().any(|enabled| enabled == id) {
            ids.push(id.to_string());
        }
        config.clients = Some(ids);
        config.save()?;
    }
    let failures: Vec<String> = on.iter().filter_map(|app| client.register(app).err().map(|why| format!("{app}: {why}"))).collect();
    if failures.is_empty() {
        Ok(on)
    } else {
        Err(failures.join("\n"))
    }
}

/// Stops registering apps with a client and takes ours out of it. Servers of apps that are then
/// registered nowhere are stopped.
pub fn disable_client(id: &str) -> Result<(), String> {
    Config::load().writable()?;
    let client = clients::get(id).ok_or_else(|| unknown_client(id))?;
    let hub = Hub::load();
    let apps = hub.apps();
    let failures: Vec<String> = apps.iter().filter_map(|app| client.unregister(&app.id).err().map(|why| format!("{}: {why}", app.id))).collect();
    {
        let _lock = config::lock()?;
        let mut config = Config::load();
        config.clients = Some(clients::enabled(&config).iter().map(|c| c.id.to_string()).filter(|enabled| enabled != id).collect());
        config.save()?;
    }
    for app in apps.iter().filter(|app| app.port != 0 && !clients::registered_anywhere(&app.id)) {
        control::shutdown(app.port, &app.id);
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// How an AI client the hub doesn't know keeps its MCP servers.
#[derive(Debug, Default, Clone)]
pub struct ClientOptions {
    pub name: Option<String>,
    /// The client's settings file, as a full path (`~/` is the home folder).
    pub file: String,
    /// `json` (the default) or `toml`.
    pub format: Option<String>,
    /// The object or table holding the servers.
    pub key: Option<String>,
    pub typed: bool,
    pub restart: bool,
}

/// Describes an AI client to the hub, so it can register apps with it like the built-in ones.
/// The client is not enabled yet.
pub fn add_client(id: &str, options: ClientOptions) -> Result<(), String> {
    Config::load().writable()?;
    if !valid_id(id) {
        return Err(format!("`{id}` can't be a client id: use lowercase letters, digits and dashes."));
    }
    if clients::is_built_in(id) {
        return Err(format!("The hub already knows `{id}`: enable it with `crafthub clients on {id}`."));
    }
    let format = options.format.unwrap_or_else(|| "json".to_string()).to_lowercase();
    if !matches!(format.as_str(), "json" | "toml") {
        return Err(format!("`{format}` is not a format the hub can edit: use json or toml, or add the servers by hand from `crafthub snippet`."));
    }
    let file = match options.file.strip_prefix("~/").or_else(|| options.file.strip_prefix("~\\")) {
        Some(rest) => paths::home_dir().join(rest),
        None => PathBuf::from(&options.file),
    };
    if !file.is_absolute() {
        return Err(format!("Give the settings file as a full path, not `{}`.", options.file));
    }
    if !file.parent().is_some_and(Path::is_dir) {
        return Err(format!("The folder of {} does not exist. Check where the client really keeps its MCP settings.", file.display()));
    }
    let described = CustomClient {
        name: options.name.unwrap_or_default(),
        file: file.to_string_lossy().into_owned(),
        format: format.clone(),
        key: options.key.unwrap_or_default(),
        typed: options.typed,
        restart: options.restart,
    };
    let _lock = config::lock()?;
    let mut config = Config::load();
    config.custom_clients.insert(id.to_string(), described);
    // It must be a file the hub can read, or registering the first app would fail later.
    let readable = clients::all_in(&config).into_iter().find(|client| client.id == id).is_some_and(|client| client.registered().is_some());
    if !readable {
        return Err(format!(
            "{} could not be read as {format}, so the hub can't edit it. Add the servers by hand instead: `crafthub snippet` prints them.",
            file.display()
        ));
    }
    config.save()
}

/// Forgets a client that was described to the hub, taking the hub's servers out of it first.
pub fn remove_client(id: &str) -> Result<(), String> {
    Config::load().writable()?;
    if clients::is_built_in(id) {
        return Err(format!("`{id}` is built in and can't be removed: `crafthub clients off {id}` disables it."));
    }
    if !Config::load().custom_clients.contains_key(id) {
        return Err(unknown_client(id));
    }
    disable_client(id)?;
    let _lock = config::lock()?;
    let mut config = Config::load();
    config.custom_clients.remove(id);
    config.save()
}

pub(super) fn unknown_client(id: &str) -> String {
    let known: Vec<&str> = clients::all().iter().map(|client| client.id).collect();
    format!(
        "`{id}` is not an AI client the hub knows. It knows: {}. Another one is described with `crafthub clients add` (see `crafthub guide`).",
        known.join(", ")
    )
}

/// Restarts the app's server, which also closes any library it has open.
pub fn restart(id: &str) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    control::shutdown(app.port, id);
    start_server(&app)
}

pub(super) fn was_running(app: &App) -> bool {
    matches!(control::status(app.port), Probe::Up(status) if status.app == app.id)
}

pub(super) fn edit(id: &str, change: impl FnOnce(&mut AppConfig)) -> Result<(), String> {
    let _lock = config::lock()?;
    let mut config = Config::load();
    let saved = config.apps.get_mut(id).ok_or_else(|| format!("{id} has not been added yet: `crafthub add {id}`."))?;
    change(saved);
    config.save()
}

/// Moves an app's server to another port. Client sessions follow: they look the port up each time.
pub fn set_port(id: &str, port: u16) -> Result<(), String> {
    Config::load().writable()?;
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if app.port == port && app.configured {
        return Ok(());
    }
    if let Some(conflict) = port_conflict(&Config::load(), id, port) {
        return Err(conflict);
    }
    let running = was_running(&app);
    if let Some(live) = &app.live {
        if running {
            control::shutdown(app.port, id);
        }
        set_up(&live.base)?;
        let moved = set_up_live(&live.base, Some(port), None)?;
        return if running { start_server(&moved) } else { Ok(()) };
    }
    if !app.configured {
        add(id, AddOptions { port: Some(port), ..Default::default() })?;
    } else {
        if running {
            control::shutdown(app.port, id);
        }
        edit(id, |saved| saved.port = port)?;
    }
    match Hub::load().app(id) {
        Some(moved) if running => start_server(&moved),
        _ => Ok(()),
    }
}

/// Sets the folders an app's engine may read and write; an empty list lets it use any file. For
/// an engine that saves into one folder only, `save` is that folder (`None` keeps the one chosen
/// before): one of the folders, or with any file, any folder.
pub fn set_roots(id: &str, dirs: &[String], save: Option<&str>) -> Result<(), String> {
    Config::load().writable()?;
    // A live server opens the desktop app with its app's folders.
    if let Some(base) = live_base(id) {
        return set_roots(&base, dirs, save);
    }
    // Kept as full paths: the engine runs from another folder.
    let dirs: Vec<String> = dirs.iter().map(|dir| absolute(dir)).collect();
    let save = save.map(absolute);
    let (dirs, save) = (dirs.as_slice(), save.as_deref());
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if !app.confinable() {
        return Err(format!("The {} engine can't be restricted to a folder: its command-line tool has no option for it.", app.name));
    }
    if dirs.len() > 1 && !app.profile.multi_root {
        return Err(format!("The {} engine takes one folder only. Give it a folder that holds everything it should reach.", app.name));
    }
    if let Some(missing) = dirs.iter().map(String::as_str).chain(save).find(|dir| !Path::new(dir).is_dir()) {
        return Err(format!("There is no folder at {missing}."));
    }
    if let Some(save) = save {
        if !app.profile.single_write_root {
            return Err(format!("The {} engine saves wherever it may use files: it has no folder of its own to save into.", app.name));
        }
        if !dirs.is_empty() && !dirs.iter().any(|dir| dir == save) {
            return Err(format!("The {} engine saves into one of the folders it may use: give one of {}.", app.name, dirs.join(", ")));
        }
    }
    if !app.configured {
        add(id, AddOptions::default())?;
    }
    edit(id, |saved| {
        saved.roots = Some(dirs.to_vec());
        saved.root = None;
        if let Some(save) = save {
            saved.save_root = Some(save.to_string());
        }
    })?;
    let hub = Hub::load();
    // The live server opens the desktop app with the new folders from now on. An app that is
    // already open keeps the ones it was opened with.
    if let Some(live) = hub.app(&live_id(id)).filter(|live| live.configured && was_running(live)) {
        start_server(&live)?;
    }
    match hub.app(id) {
        Some(changed) if was_running(&changed) => start_server(&changed),
        _ => Ok(()),
    }
}

/// Forgets an app: turns it and its live server off and drops its settings. For a live server,
/// only the live server is turned off and forgotten.
pub fn remove(id: &str) -> Result<(), String> {
    Config::load().writable()?;
    // A client whose file can't be read doesn't keep the app in the hub: it is said afterwards.
    let mut left = Vec::new();
    if let Some(base) = live_base(id) {
        left.extend(turn_off(id).err());
        edit(&base, |saved| saved.live = None)?;
        return removed_but(id, &left);
    }
    Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if Hub::load().app(&live_id(id)).is_some_and(|live| live.configured) {
        left.extend(turn_off(&live_id(id)).err());
    }
    left.extend(turn_off(id).err());
    // What its live server kept: the control token it shares with the app, and its tools.
    let _ = std::fs::remove_file(live_token_file(id));
    let _ = std::fs::remove_file(live_cache_file(id));
    let _lock = config::lock()?;
    let mut config = Config::load();
    config.apps.remove(id);
    config.save()?;
    removed_but(id, &left)
}

/// Removed, but some clients' files couldn't be read, so they may still have it.
pub(super) fn removed_but(id: &str, left: &[String]) -> Result<(), String> {
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!("{id} is removed from the hub, but it may still be in these clients:\n{}", left.join("\n")))
    }
}

/// A full MCP round trip through the app's server. A registered app whose server is waiting for
/// a session is started first, so the check says whether it really comes up.
pub fn check(id: &str) -> Result<CheckOk, String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    if matches!(control::status(app.port), Probe::Down) && app.installed() && app.configured {
        start_server(&app)?;
    }
    control::check(app.port)
}

pub fn close_library(id: &str) -> Result<(), String> {
    let app = Hub::load().app(id).ok_or_else(|| unknown(id))?;
    control::close_library(app.port)
}

/// Adds and turns on every installed app that isn't in the hub yet.
pub fn setup() -> Vec<(App, Result<(), String>)> {
    let new: Vec<App> = Hub::load().apps().into_iter().filter(|app| app.available() && !app.configured).collect();
    new.into_iter()
        .map(|app| {
            let outcome = turn_on(&app.id);
            (app, outcome)
        })
        .collect()
}
