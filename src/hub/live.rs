//! Live servers, which drive an app's desktop window: their ids, ports, control tokens and set-up.

use super::*;

/// The server name of an app's live server: `figcraft-live`.
pub fn live_id(base: &str) -> String {
    ServerId { app: base.to_string(), live: true }.to_string()
}

/// The control token a live server gives its desktop app and the tool in their environment: the
/// one in its file, or a new one, 64 hex characters, kept there (private) for the next time.
pub(super) fn live_token(base: &str) -> Option<String> {
    crate::token::load_or_create(&live_token_file(base)).ok()
}

/// Where a live server keeps the control token of its desktop app (the app makes it when missing).
pub(super) fn live_token_file(base: &str) -> PathBuf {
    paths::live_dir().join(format!("{base}.token"))
}

/// Where a live server keeps what its engine answered last time, to list the tools while the
/// desktop app is closed.
pub fn live_cache_file(base: &str) -> PathBuf {
    paths::live_dir().join(format!("{base}.json"))
}

/// The ports an app's live server would prefer: its own, and its desktop app's control port.
pub(super) fn preferred_live_ports(base_port: u16) -> (Option<u16>, Option<u16>) {
    let usable = |port: u16| (port >= 1024).then_some(port);
    (base_port.checked_add(100).and_then(usable), base_port.checked_sub(100).and_then(usable))
}

/// Gives an app's live server its ports, keeping the ones it has unless others are asked for. The
/// app must have been added. Returns the live server.
pub(super) fn set_up_live(base: &str, port: Option<u16>, control: Option<u16>) -> Result<App, String> {
    // Asked before the settings are locked: the answer may have to wait for the tool's help.
    let app = known(base)?;
    if !app.drives_window() {
        return Err(cannot_go_live(&app));
    }
    let id = live_id(base);
    config::update(|config| {
        let saved = config.apps.get(base).ok_or_else(|| format!("{base} has not been added yet: `crafthub add {base}`."))?;
        let had = saved.live;
        let desktop = PortOwner::Desktop(base.to_string());
        let (preferred_port, preferred_control) = preferred_live_ports(saved.port);
        let port = match port.or(had.map(|live| live.port)) {
            Some(port) => port,
            None => free_port(config, preferred_port),
        };
        if let Some(conflict) = port_taken(config, &PortOwner::Server(ServerId { app: base.to_string(), live: true }), port) {
            return Err(conflict.into());
        }
        // Given out before the control port is chosen, so that the two can't be the same.
        let keep = |config: &mut Config, live: LiveConfig| {
            if let Some(saved) = config.apps.get_mut(base) {
                saved.live = Some(live);
            }
        };
        keep(config, LiveConfig { port, control: had.map_or(0, |live| live.control) });
        let control = match control.or(had.map(|live| live.control)) {
            Some(control) => control,
            // The desktop app may already be open on that port: being in use doesn't rule it out.
            None => preferred_control.filter(|port| port_taken(config, &desktop, *port).is_none()).unwrap_or_else(|| free_port(config, None)),
        };
        if let Some(conflict) = port_taken(config, &desktop, control) {
            return Err(conflict.into());
        }
        keep(config, LiveConfig { port, control });
        Ok(())
    })?;
    Hub::load().app(&id).ok_or_else(|| unknown(&id))
}

/// Why an app has no live server.
pub(super) fn cannot_go_live(app: &App) -> String {
    format!(
        "{}'s command-line tool can't drive the open app: its `mcp` command has no option to attach to it. Its windowless engine (`{}`) is all there is.",
        app.name, app.id
    )
}

/// What sessions of an app's windowless server are told about its live server, once it is set up.
pub fn live_note(id: &str, name: &str) -> Option<String> {
    Config::load().apps.get(id)?.live?;
    Some(format!(
        "The user can also have this work in {name} open on their screen, to watch it and correct it by hand: \
         save it to a file, then open that file with the tools of the `{live}` server, which drives the app.",
        live = live_id(id)
    ))
}

/// The app a live server belongs to, for the name of one (`figcraft-live`: `figcraft`).
pub fn live_base(id: &str) -> Option<String> {
    Hub::load().app(id)?.live.map(|live| live.base)
}

/// Sets the port of the desktop app's control server, which the live server opens it with and
/// attaches to. `id` is the app or its live server. The live server is set up if it wasn't, but
/// not turned on. An app whose window the tool finds by itself has no such port.
pub fn set_control(id: &str, port: u16) -> Result<(), String> {
    config::ensure_writable()?;
    let app = known(&live_base(id).unwrap_or_else(|| id.to_string()))?;
    if !app.drives_window() {
        return Err(cannot_go_live(&app));
    }
    if app.agent_link() {
        return Err(format!(
            "{} has no control port: its tool finds the app's open window by itself, while the window lets AI agents use it. `crafthub on {}` is all it needs.",
            app.name,
            live_id(&app.id)
        ));
    }
    set_up(&app.id)?;
    let changed = set_up_live(&app.id, None, Some(port))?;
    if was_running(&changed) {
        start_server(&changed)?;
    }
    Ok(())
}
