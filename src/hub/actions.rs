//! What the hub does to apps: add, turn on and off, remove, and change their ports and folders, each a
//! step the command line and the panel share.

use super::*;

/// The app that a command or the panel names. ArtCraft may have renamed it since it was added, and
/// then it has two names: what is done to it goes by the one it has here, `app.id`.
pub fn known(id: &str) -> Result<App, ActionError> {
    let hub = Hub::load();
    if let Some(app) = hub.app(id) {
        return Ok(app);
    }
    // An app of one's own is known from the settings only.
    hub.config.writable()?;
    Err(Problem::Unknown(id.to_string()).into())
}

pub(super) fn unknown(id: &str) -> String {
    format!("`{id}` is not an app the hub knows. `crafthub list` shows them; a custom build is added with `crafthub add {id} --cli <path>`.")
}

#[derive(Debug, Default, Clone, PartialEq)]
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

/// Whether `id` can be an app's id: lowercase letters, digits and dashes, not starting with a dash.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !id.starts_with('-')
}

/// Adds an app to the hub: gives it a port and works out how to start it. It is not turned on; one
/// that was added already and is running goes on, on the port asked for.
pub fn add(id: &str, options: AddOptions) -> Result<App, ActionError> {
    config::ensure_writable()?;
    if !valid_id(id) {
        return Err(Problem::BadId(id.to_string()).into());
    }
    if ServerId::parse(id).live {
        return Err(Problem::LiveId(id.to_string()).into());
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

    config::update_or::<_, ActionError>(|config| {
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

/// The program at this path, which is kept in full: it is started from another folder.
fn program_at(typed: &str) -> Result<String, Problem> {
    let path = paths::full(typed);
    if Path::new(&path).is_file() {
        Ok(path)
    } else {
        Err(Problem::NoFile(path))
    }
}

/// Finds the app's tool, fetching it where the hub does, and works out how to start it.
pub(super) fn prepare(hub: &Hub, id: &str, options: &AddOptions) -> Result<Prepared, ActionError> {
    let listed = hub.listed(id);
    let read = hub.config.apps.get(id).cloned().unwrap_or_default();
    let builtin = hub.builtin(id);
    let usual_port = builtin.and_then(|profile| profile.port);

    let given = options.cli.as_deref().map(program_at).transpose()?.map(|program| vec![program]);
    let cli = match (&given, listed) {
        (Some(cli), _) => cli.clone(),
        (None, _) if !read.cli.is_empty() => read.cli.clone(),
        (None, Some(listed)) => ensure_cli(listed)?,
        (None, None) => return Err(Problem::Unknown(id.to_string()).into()),
    };
    // A catalog app installed somewhere unusual keeps its own profile.
    let custom = if given.is_some() { listed.is_none() } else { read.custom };
    let desktop = options.desktop.as_deref().map(program_at).transpose()?;

    // A custom app, or one whose profile isn't verified, is started the way a known app is
    // (--like) or the way its own help suggests.
    let mut start = None;
    let mut settings = None;
    if started_as_saved(builtin, custom) {
        let profile = match &options.like {
            Some(like) => hub.builtin(like).filter(|p| !p.probe).ok_or_else(|| Problem::NoProfile { like: like.clone() })?.clone(),
            None => profiles::probe(&cli).ok_or_else(|| {
                let program = cli.first().map(Path::new);
                Problem::NoEngine { tool: program.map(paths::file_name).unwrap_or_default() }
            })?,
        };
        start = Some(Start::of(&profile));
        if profile.library {
            let name = options.name.clone().or(read.name).or_else(|| listed.map(|listed| listed.name.clone()));
            settings = Some(vec![name.unwrap_or_else(|| id.to_string())]);
        }
    } else if options.like.is_some() {
        return Err(Problem::OwnProfile { id: id.to_string() }.into());
    }
    Ok(Prepared { cli: given, custom, desktop, start, settings, usual_port: usual_port.filter(|_| !custom) })
}

/// Turns an app on: adds it if needed, registers it with the client, starts its server. For an
/// app's live server the app is added too (not turned on), and the live server given its ports.
pub fn turn_on(id: &str) -> Result<(), ActionError> {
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
        return Err(Problem::NoClient.into());
    }
    let left_out: Vec<_> = enabled.iter().filter_map(|client| Some((client.name, client.register(&[&app.id]).err()?))).collect();
    if left_out.len() == enabled.len() {
        return Err(Problem::Clients(left_out).into());
    }
    let mut problems = start_server(&app).err().map_or_else(Vec::new, |error| error.problems);
    let done = problems.is_empty().then(|| Done::TurnedOn { app: app.name.clone() });
    if !left_out.is_empty() {
        problems.push(Problem::Clients(left_out));
    }
    outcome(done, problems)
}

/// Makes sure an app can be started: its tool is there (fetched first, where the hub fetches it)
/// and it has been added. Returns it.
pub(super) fn set_up(id: &str) -> Result<App, ActionError> {
    let mut app = known(id)?;
    if !app.installed() && app.fetchable {
        let hub = Hub::load();
        ensure_cli(hub.listed(id).ok_or_else(|| Problem::Unknown(id.to_string()))?)?;
        app = known(id)?;
    } else if app.installed() {
        refresh_fetched(&app);
    }
    if !app.installed() {
        return Err(Problem::NotInstalled { app: app.name }.into());
    }
    if !app.configured {
        app = add(id, AddOptions::default())?;
    }
    Ok(app)
}

/// Turns an app off: removes it from every client and stops its server. It isn't off while that may
/// run.
pub fn turn_off(id: &str) -> Result<(), ActionError> {
    let app = known(id)?;
    // Every client the hub knows, not only the enabled ones: nothing of ours is left behind.
    let left_in: Vec<_> = clients::all().iter().filter_map(|client| Some((client.name, client.unregister(&[&app.id]).err()?))).collect();
    let mut problems = if left_in.is_empty() { Vec::new() } else { vec![Problem::Clients(left_in)] };
    note_off(&app.id);
    let stopped = stop_server(&app);
    let done = stopped.is_ok().then_some(Done::TurnedOff);
    problems.extend(stopped.err());
    outcome(done, problems)
}

pub(super) fn edit(id: &str, change: impl FnOnce(&mut AppConfig)) -> Result<(), ActionError> {
    config::update_or(|config| {
        change(config.apps.get_mut(id).ok_or_else(|| Problem::NotAdded { id: id.to_string(), live: false })?);
        Ok(())
    })
}

/// Moves an app's server to another port. Client sessions follow: they look the port up each time.
pub fn set_port(id: &str, port: u16) -> Result<(), ActionError> {
    config::ensure_writable()?;
    let app = known(id)?;
    let id = app.id.as_str();
    if app.port == port && app.configured {
        return Ok(());
    }
    if let Some(conflict) = port_conflict(&Config::load(), id, port) {
        return Err(conflict.into());
    }
    // (What says nothing there may well be why the app is moved.)
    let running = runs(&app).unwrap_or(false);
    let start = |moved: &App| start_server(moved).map_err(|error| error.after(Done::Changed));
    if let Some(live) = &app.live {
        if running {
            stop_server(&app)?;
        }
        set_up(&live.base)?;
        let moved = set_up_live(&live.base, Some(port), None)?;
        return if running { start(&moved) } else { Ok(()) };
    }
    if !app.configured {
        add(id, AddOptions { port: Some(port), ..Default::default() })?;
    } else {
        if running {
            stop_server(&app)?;
        }
        edit(id, |saved| saved.port = port)?;
    }
    match Hub::load().app(id) {
        Some(moved) if running => start(&moved),
        _ => Ok(()),
    }
}

/// Sets the folders an app's engine may read and write; an empty list lets it use any file. For
/// an engine that saves into one folder only, `save` is that folder (`None` keeps the one chosen
/// before): one of the folders, or with any file, any folder.
pub fn set_roots(id: &str, dirs: &[String], save: Option<&str>) -> Result<(), ActionError> {
    config::ensure_writable()?;
    // A live server opens the desktop app with its app's folders.
    if let Some(base) = live_base(id) {
        return set_roots(&base, dirs, save);
    }
    // Kept as full paths: the engine runs from another folder. The one it saves into is one of the
    // others, written the same way.
    let dirs: Vec<String> = dirs.iter().map(|dir| paths::full(dir)).collect();
    let save = save.map(paths::full).map(|save| dirs.iter().find(|dir| paths::same_path(dir, &save)).cloned().unwrap_or(save));
    let (dirs, save) = (dirs.as_slice(), save.as_deref());
    let app = known(id)?;
    let id = app.id.as_str();
    if !app.confinable() {
        return Err(Problem::AnyFile { app: app.name.clone() }.into());
    }
    if dirs.len() > 1 && !app.profile.multi_root {
        return Err(Problem::OneFolder { app: app.name.clone() }.into());
    }
    if let Some(missing) = dirs.iter().map(String::as_str).chain(save).find(|dir| !Path::new(dir).is_dir()) {
        return Err(Problem::NoFolder(missing.to_string()).into());
    }
    if let Some(save) = save {
        if !app.profile.single_write_root {
            return Err(Problem::SavesAnywhere { app: app.name.clone() }.into());
        }
        if !dirs.is_empty() && !dirs.iter().any(|dir| dir == save) {
            return Err(Problem::SavesElsewhere { app: app.name.clone(), folders: dirs.to_vec() }.into());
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
    let mut problems = Vec::new();
    for before in &servers {
        let Some(now) = hub.app(&before.id) else { continue };
        let restarted = runs(before).map_err(ActionError::from).and_then(|running| {
            // Said here: from outside, a drive chosen for it looks like one of every drive (see `stale`).
            if running && now.files() != before.files() {
                stop_server(&now)?;
            }
            if running {
                start_server(&now)
            } else {
                Ok(())
            }
        });
        problems.extend(restarted.err().into_iter().flat_map(|error| error.problems));
    }
    outcome(Some(Done::Changed), problems)
}

/// Forgets an app: turns it and its live server off and drops its settings. For a live server,
/// only the live server is turned off and forgotten.
pub fn remove(id: &str) -> Result<(), ActionError> {
    config::ensure_writable()?;
    // A client whose file can't be read doesn't keep the app in the hub: it is said afterwards.
    let mut left = Vec::new();
    let app = known(id)?;
    let id = app.id.as_str();
    if let Some(live) = &app.live {
        left.extend(turn_off(id).err());
        edit(&live.base, |saved| saved.live = None)?;
        return removed_but(id, left);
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
    removed_but(id, left)
}

/// Removed, but some clients' files couldn't be read, so they may still have it, or its server may run.
fn removed_but(id: &str, left: Vec<ActionError>) -> Result<(), ActionError> {
    let problems: Vec<Problem> = left.into_iter().flat_map(|error| error.problems).collect();
    let stopped = !problems.iter().any(|problem| matches!(problem, Problem::MayRun { .. }));
    outcome(Some(Done::Removed { id: id.to_string(), stopped }), problems)
}

/// Keeps the control panel's language, by its code.
pub fn set_language(code: &str) -> Result<(), SettingsError> {
    config::update(|config| {
        config.language = Some(code.to_string());
        Ok(())
    })
}

/// Keeps the control panel's theme; `None` is the system's.
pub fn set_theme(theme: Option<Theme>) -> Result<(), SettingsError> {
    config::update(|config| {
        config.theme = theme;
        Ok(())
    })
}

/// Adds and turns on every installed app that isn't in the hub yet.
pub fn setup() -> Vec<(App, Result<(), ActionError>)> {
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
