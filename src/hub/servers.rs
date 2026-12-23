//! The apps' servers from outside: started, restarted, checked.

use super::*;

/// Starts the app's server (restarting one that runs with other settings) and waits for its engine.
pub(super) fn start_server(app: &App) -> Result<(), ActionError> {
    if !app.installed() {
        return Err(Problem::NotInstalled { app: app.name.clone() }.into());
    }
    // Its server would take any port, where nobody finds it.
    if app.port == 0 {
        return Err(Problem::NoPort { id: app.id.clone() }.into());
    }
    let _ = std::fs::remove_file(off_note(&app.id));
    if let Occupant::Ours(running) = control::occupant(&app.id, app.port) {
        if stale(app, &running) {
            // One that didn't is found on the port next.
            let _ = control::shutdown(&app.id, app.port);
        }
    }
    let mut status = control::ensure_server(&app.id, app.port, Duration::from_secs(25)).map_err(Problem::NoServer)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while status.engine.state == EngineState::Starting && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(250));
        match control::occupant(&app.id, app.port) {
            Occupant::Ours(now) => status = *now,
            _ => break,
        }
    }
    if status.engine.state == EngineState::Failed {
        return Err(Problem::EngineFailed { app: app.name.clone(), why: status.last_error }.into());
    }
    Ok(())
}

/// Restarts the app's server, which also closes any library it has open.
pub fn restart(id: &str) -> Result<(), ActionError> {
    // It would start again without its settings.
    config::ensure_writable()?;
    let app = known(id)?;
    if !app.configured {
        // Nothing is done to an app, or a live server, that the hub has no settings of.
        return Err(Problem::NotAdded { live: app.live.is_some(), id: app.id }.into());
    }
    stop_server(&app)?;
    start_server(&app)
}

/// Written as an app is turned off, for its chats in a client the hub can't take it out of (one set
/// up by hand): they start the server of an app that is on again when it goes.
fn off_note(id: &str) -> PathBuf {
    paths::run_dir().join(format!("{id}.off"))
}

pub(super) fn note_off(id: &str) {
    let _ = files::write_atomic(&off_note(id), b"");
}

/// When the app was last turned off, unless its server has been started for the person since.
pub fn turned_off_at(id: &str) -> Option<SystemTime> {
    std::fs::metadata(off_note(id)).and_then(|note| note.modified()).ok()
}

/// Stops the app's server, if it runs.
pub(super) fn stop_server(app: &App) -> Result<(), Problem> {
    if app.port == 0 {
        return Ok(());
    }
    control::shutdown(&app.id, app.port).map_err(|NoWord| Problem::MayRun { app: app.name.clone(), port: app.port })
}

/// Whether the app's server runs.
pub(super) fn runs(app: &App) -> Result<bool, Problem> {
    control::runs(&app.id, app.port).map_err(|NoWord| Problem::MayRun { app: app.name.clone(), port: app.port })
}

/// A full MCP round trip through the app's server. A registered app whose server is waiting for
/// a session is started first, so the check says whether it really comes up.
pub fn check(id: &str) -> Result<CheckOk, ActionError> {
    let app = known(id)?;
    let checked = match control::check(&app.id, app.port) {
        Err(CheckError::NotRunning { .. }) if app.installed() && app.configured => {
            start_server(&app)?;
            control::check(&app.id, app.port)
        }
        checked => checked,
    };
    Ok(checked?)
}

pub fn close_library(id: &str) -> Result<(), ActionError> {
    let app = known(id)?;
    Ok(control::close_library(&app.id, app.port).map_err(Problem::Library)?)
}
