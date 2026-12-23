//! The apps' servers from outside: started, restarted, checked.

use super::*;

/// Starts the app's server (restarting one that runs with other settings) and waits for its engine.
pub(super) fn start_server(app: &App) -> Result<(), String> {
    if !app.installed() {
        return Err(format!("{} is not installed.", app.name));
    }
    // Its server would take any port, where nobody finds it.
    if app.port == 0 {
        return Err(format!("{0} has no port: `crafthub port {0} <port>` gives it one.", app.id));
    }
    if let Occupant::Ours(running) = control::occupant(&app.id, app.port) {
        if stale(app, &running) {
            control::shutdown(&app.id, app.port);
        }
    }
    let mut status = control::ensure_server(&app.id, app.port, Duration::from_secs(25))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while status.engine.state == EngineState::Starting && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(250));
        match control::occupant(&app.id, app.port) {
            Occupant::Ours(now) => status = *now,
            _ => break,
        }
    }
    if status.engine.state == EngineState::Failed {
        return Err(format!("The server is up, but the {} engine does not start: {}", app.name, status.last_error));
    }
    Ok(())
}

/// Restarts the app's server, which also closes any library it has open.
pub fn restart(id: &str) -> Result<(), String> {
    let app = known(id)?;
    if !app.configured {
        return Err(not_added(&app));
    }
    control::shutdown(&app.id, app.port);
    start_server(&app)
}

/// Why nothing is done to an app, or a live server, that the hub has no settings of.
fn not_added(app: &App) -> String {
    match app.live {
        Some(_) => format!("{0} has not been set up yet: `crafthub on {0}`.", app.id),
        None => format!("{0} has not been added yet: `crafthub add {0}`.", app.id),
    }
}

pub(super) fn was_running(app: &App) -> bool {
    matches!(control::occupant(&app.id, app.port), Occupant::Ours(_))
}

/// A full MCP round trip through the app's server. A registered app whose server is waiting for
/// a session is started first, so the check says whether it really comes up.
pub fn check(id: &str) -> Result<CheckOk, CheckError> {
    let app = known(id)?;
    match control::check(&app.id, app.port) {
        Err(CheckError::NotRunning { .. }) if app.installed() && app.configured => {
            start_server(&app)?;
            control::check(&app.id, app.port)
        }
        checked => checked,
    }
}

pub fn close_library(id: &str) -> Result<(), String> {
    let app = known(id)?;
    control::close_library(&app.id, app.port)
}
