//! What the hub does to apps: add, turn on and off, remove, and change their ports and folders, each a
//! step the command line and the panel share.

use super::*;

/// The app that a command or the panel names. ArtCraft may have renamed it since it was added, and
/// then it has two names: what is done to it goes by the one it has here, `app.id`.
pub(super) fn known(id: &str) -> Result<App, String> {
    Hub::load().app(id).ok_or_else(|| unknown(id))
}

pub(super) fn unknown(id: &str) -> String {
    format!("`{id}` is not an app the hub knows. `crafthub list` shows them; a custom build is added with `crafthub add {id} --cli <path>`.")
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

/// Adds an app to the hub: gives it a port and works out how to start it. It is not turned on; one
/// that was added already and is running goes on, on the port asked for.
pub fn add(id: &str, options: AddOptions) -> Result<App, String> {
    config::ensure_writable()?;
    if !valid_id(id) {
        return Err(format!("`{id}` can't be an app id: use lowercase letters, digits and dashes."));
    }
    if ServerId::parse(id).live {
        return Err(format!("`{id}` can't be an app id: names ending in {LIVE_SUFFIX} are for the apps' live servers (`crafthub on <app>{LIVE_SUFFIX}`)."));
    }
    let hub = Hub::load();
    let id = hub.own_id(id);
    let added = prepare(&hub, id, &options)?;
    // An app that has a port already is moved off it, last: its server would stay there otherwise,
    // beside the one of the new port.
    let had = hub.config.apps.get(id).map(|saved| saved.port).filter(|port| *port != 0);
    let move_to = options.port.filter(|port| had.is_some_and(|had| had != *port));
    if let Some(conflict) = move_to.and_then(|port| port_conflict(&hub.config, id, port)) {
        return Err(conflict.into());
    }

    config::update(|config| {
        // The app's settings as they are now, with only what was worked out here changed: a
        // download or a slow tool above may have taken minutes, and the panel or another command
        // may have changed its folders meanwhile.
        let mut saved = config.apps.get(id).or(hub.config.apps.get(id)).cloned().unwrap_or_default();
        if let Some(cli) = added.cli {
            saved.cli = cli;
        }
        saved.custom = added.custom;
        saved.name = options.name.or(saved.name);
        saved.desktop = added.desktop.or(saved.desktop);
        saved.start = added.start.unwrap_or(saved.start);
        saved.settings = if options.settings.is_empty() { saved.settings.or(added.settings) } else { Some(options.settings) };
        saved.port = match options.port.filter(|_| move_to.is_none()).or((saved.port != 0).then_some(saved.port)) {
            Some(port) => {
                if let Some(conflict) = port_conflict(config, id, port) {
                    return Err(conflict.into());
                }
                port
            }
            None => free_port(config, added.usual_port),
        };
        config.apps.insert(id.to_string(), saved);
        Ok(())
    })?;
    if let Some(port) = move_to {
        set_port(id, port)?;
    }
    known(id)
}

/// What was worked out about an app about to be added, or changed.
pub(super) struct Prepared {
    /// Its tool, when it is another one from now on.
    pub(super) cli: Option<Vec<String>>,
    pub(super) custom: bool,
    pub(super) desktop: Option<String>,
    /// How to start it, unless the hub's own profile says.
    pub(super) start: Option<Start>,
    /// Its settings folders, for one that has none yet.
    pub(super) settings: Option<Vec<String>>,
    /// The port it has when nothing else has it.
    pub(super) usual_port: Option<u16>,
}

/// Finds the app's tool, fetching it where the hub does, and works out how to start it.
pub(super) fn prepare(hub: &Hub, id: &str, options: &AddOptions) -> Result<Prepared, String> {
    let listed = hub.listed(id);
    let read = hub.config.apps.get(id).cloned().unwrap_or_default();
    let builtin = hub.builtin(id);
    let usual_port = builtin.and_then(|profile| profile.port);

    let given = match &options.cli {
        Some(path) if !Path::new(path).is_file() => return Err(format!("There is no file at {path}.")),
        // Kept as a full path: the server starts it from another folder.
        given => given.as_deref().map(|path| vec![absolute(path)]),
    };
    let cli = match (&given, listed) {
        (Some(cli), _) => cli.clone(),
        (None, _) if !read.cli.is_empty() => read.cli.clone(),
        (None, Some(listed)) => ensure_cli(listed)?,
        (None, None) => return Err(unknown(id)),
    };
    // A catalog app installed somewhere unusual keeps its own profile.
    let custom = if given.is_some() { listed.is_none() } else { read.custom };
    let desktop = match &options.desktop {
        Some(path) if !Path::new(path).is_file() => return Err(format!("There is no file at {path}.")),
        desktop => desktop.as_deref().map(absolute),
    };

    // A custom app, or one whose profile isn't verified, is started the way a known app is
    // (--like) or the way its own help suggests.
    let mut start = None;
    let mut settings = None;
    if started_as_saved(builtin, custom) {
        let profile = match &options.like {
            Some(like) => hub.builtin(like).filter(|p| !p.probe).ok_or_else(|| format!("`{like}` has no verified profile to copy."))?.clone(),
            None => profiles::probe(&cli)?,
        };
        start = Some(Start::of(&profile));
        if profile.library {
            let name = options.name.clone().or(read.name).or_else(|| listed.map(|listed| listed.name.clone()));
            settings = Some(vec![name.unwrap_or_else(|| id.to_string())]);
        }
    } else if options.like.is_some() {
        return Err(format!(
            "The hub knows how to start {id}, so it can't be started like another app. A build of your own is added under an id of its own: `crafthub add my-{id} --cli <path> --like {id}`."
        ));
    }
    Ok(Prepared { cli: given, custom, desktop, start, settings, usual_port: usual_port.filter(|_| !custom) })
}

/// Turns an app on: adds it if needed, registers it with the client, starts its server. For an
/// app's live server the app is added too (not turned on), and the live server given its ports.
pub fn turn_on(id: &str) -> Result<(), String> {
    config::ensure_writable()?;
    let app = known(id)?;
    let app = match &app.live {
        Some(live) => {
            set_up(&live.base)?;
            set_up_live(&live.base, None, None)?
        }
        None => set_up(&app.id)?,
    };
    let config = Config::load();
    if let Some(conflict) = port_conflict(&config, &app.id, app.port) {
        return Err(conflict.into());
    }
    let enabled = clients::enabled(&config);
    if enabled.is_empty() {
        return Err(no_client_hint());
    }
    let failures: Vec<String> = enabled.iter().filter_map(|client| client.register(&[&app.id]).err().map(|why| format!("{}: {why}", client.name))).collect();
    if failures.len() == enabled.len() {
        return Err(failures.join("\n"));
    }
    let started = start_server(&app);
    if failures.is_empty() {
        return started;
    }
    let failures = failures.join("\n");
    Err(match started {
        Ok(()) => format!("{} is on, but could not be registered everywhere.\n{failures}", app.name),
        Err(why) => format!("{why}\nIt could not be registered everywhere either.\n{failures}"),
    })
}

/// Makes sure an app can be started: its tool is there (fetched first, where the hub fetches it)
/// and it has been added. Returns it.
pub(super) fn set_up(id: &str) -> Result<App, String> {
    let mut app = known(id)?;
    if !app.installed() && app.fetchable {
        let hub = Hub::load();
        ensure_cli(hub.listed(id).ok_or_else(|| unknown(id))?)?;
        app = known(id)?;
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

/// Turns an app off: removes it from every client and stops its server.
pub fn turn_off(id: &str) -> Result<(), String> {
    let app = known(id)?;
    // Every client the hub knows, not only the enabled ones: nothing of ours is left behind.
    let failures: Vec<String> =
        clients::all().iter().filter_map(|client| client.unregister(&[&app.id]).err().map(|why| format!("{}: {why}", client.name))).collect();
    if app.port != 0 {
        control::shutdown(&app.id, app.port);
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

pub(super) fn edit(id: &str, change: impl FnOnce(&mut AppConfig)) -> Result<(), String> {
    config::update(|config| {
        change(config.apps.get_mut(id).ok_or_else(|| format!("{id} has not been added yet: `crafthub add {id}`."))?);
        Ok(())
    })
}

/// Moves an app's server to another port. Client sessions follow: they look the port up each time.
pub fn set_port(id: &str, port: u16) -> Result<(), String> {
    config::ensure_writable()?;
    let app = known(id)?;
    let id = app.id.as_str();
    if app.port == port && app.configured {
        return Ok(());
    }
    if let Some(conflict) = port_conflict(&Config::load(), id, port) {
        return Err(conflict.into());
    }
    let running = was_running(&app);
    if let Some(live) = &app.live {
        if running {
            control::shutdown(id, app.port);
        }
        set_up(&live.base)?;
        let moved = set_up_live(&live.base, Some(port), None)?;
        return if running { start_server(&moved) } else { Ok(()) };
    }
    if !app.configured {
        add(id, AddOptions { port: Some(port), ..Default::default() })?;
    } else {
        if running {
            control::shutdown(id, app.port);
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
    config::ensure_writable()?;
    // A live server opens the desktop app with its app's folders.
    if let Some(base) = live_base(id) {
        return set_roots(&base, dirs, save);
    }
    // Kept as full paths: the engine runs from another folder.
    let dirs: Vec<String> = dirs.iter().map(|dir| absolute(dir)).collect();
    let save = save.map(absolute);
    let (dirs, save) = (dirs.as_slice(), save.as_deref());
    let app = known(id)?;
    let id = app.id.as_str();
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
    let hub = Hub::load();
    let servers: Vec<App> = [hub.app(id), hub.app(&live_id(id)).filter(|live| live.configured)].into_iter().flatten().collect();
    edit(id, |saved| {
        saved.roots = Some(dirs.to_vec());
        saved.root = None;
        if let Some(save) = save {
            saved.save_root = Some(save.to_string());
        }
    })?;
    // The live server opens the desktop app with the new folders from now on. An app that is
    // already open keeps the ones it was opened with. Each is restarted, whatever happens to the
    // other: neither may go on with the folders of before.
    let hub = Hub::load();
    let mut failures = Vec::new();
    for before in servers.iter().filter(|app| was_running(app)) {
        let Some(now) = hub.app(&before.id) else { continue };
        // Said here: from outside, a drive chosen for it looks like one of every drive (see `stale`).
        if now.files() != before.files() {
            control::shutdown(&now.id, now.port);
        }
        failures.extend(start_server(&now).err());
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// Forgets an app: turns it and its live server off and drops its settings. For a live server,
/// only the live server is turned off and forgotten.
pub fn remove(id: &str) -> Result<(), String> {
    config::ensure_writable()?;
    // A client whose file can't be read doesn't keep the app in the hub: it is said afterwards.
    let mut left = Vec::new();
    let app = known(id)?;
    let id = app.id.as_str();
    if let Some(live) = &app.live {
        left.extend(turn_off(id).err());
        edit(&live.base, |saved| saved.live = None)?;
        return removed_but(id, &left);
    }
    if Hub::load().app(&live_id(id)).is_some_and(|live| live.configured) {
        left.extend(turn_off(&live_id(id)).err());
    }
    left.extend(turn_off(id).err());
    // What its live server kept: the control token it shares with the app, and its tools.
    let _ = std::fs::remove_file(live_token_file(id));
    let _ = std::fs::remove_file(live_cache_file(id));
    config::update(|config| {
        config.apps.remove(id);
        Ok(())
    })?;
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

/// Keeps the control panel's language, by its code.
pub fn set_language(code: &str) -> Result<(), String> {
    config::update(|config| {
        config.language = Some(code.to_string());
        Ok(())
    })
}

/// Keeps the control panel's theme: `light`, `dark` or, for `None`, the system's.
pub fn set_theme(theme: Option<&str>) -> Result<(), String> {
    config::update(|config| {
        config.theme = theme.map(str::to_string);
        Ok(())
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_ids_are_plain() {
        assert!(valid_id("chromaforge"));
        assert!(valid_id("craft-anything"));
        assert!(!valid_id("Chroma Forge"));
        assert!(!valid_id("-x"));
        assert!(!valid_id(""));
    }
}
