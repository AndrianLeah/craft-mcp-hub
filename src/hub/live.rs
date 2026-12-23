//! Live servers, which drive an app's desktop window: their ids, ports, control tokens and set-up.

use super::*;

/// The server name of an app's live server: `figcraft-live`.
pub fn live_id(base: &str) -> String {
    ServerId { app: base.to_string(), live: true }.to_string()
}

/// The control token a live server gives its desktop app and the tool in their environment: the
/// one in its file, or a new one, 64 hex characters, kept there (private) for the next time.
pub(super) fn live_token(base: &str) -> Option<String> {
    token_in(&live_token_file(base))
}

/// The token in `file`, or a new one written there when it holds none.
pub(super) fn token_in(file: &Path) -> Option<String> {
    let valid = |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
    if let Some(token) = std::fs::read_to_string(file).ok().map(|text| text.trim().to_string()).filter(|text| valid(text)) {
        return Some(token);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    crate::files::write_atomic(file, token.as_bytes()).ok()?;
    Some(token)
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
    let app = Hub::load().app(base).ok_or_else(|| unknown(base))?;
    if !app.drives_window() {
        return Err(cannot_go_live(&app));
    }
    let id = live_id(base);
    config::update(|config| {
        let saved = config.apps.get(base).ok_or_else(|| format!("{base} has not been added yet: `crafthub add {base}`."))?;
        let had = saved.live;
        let (preferred_port, preferred_control) = preferred_live_ports(saved.port);
        let port = match port.or(had.map(|live| live.port)) {
            Some(port) => port,
            None => free_port(config, preferred_port.filter(|port| !control::port_in_use(*port))),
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
            None => free_port(config, preferred_control),
        };
        if let Some(conflict) = port_taken(config, &PortOwner::Desktop(base.to_string()), control) {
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
/// not turned on.
pub fn set_control(id: &str, port: u16) -> Result<(), String> {
    config::ensure_writable()?;
    let base = live_base(id).unwrap_or_else(|| id.to_string());
    let app = Hub::load().app(&base).ok_or_else(|| unknown(&base))?;
    if !app.drives_window() {
        return Err(cannot_go_live(&app));
    }
    set_up(&base)?;
    let changed = set_up_live(&base, None, Some(port))?;
    if was_running(&changed) {
        start_server(&changed)?;
    }
    Ok(())
}
