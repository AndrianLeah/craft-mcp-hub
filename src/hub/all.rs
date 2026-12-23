//! Which apps `all` stands for, in each command that takes it. Settings that can't be read don't say
//! which apps have been added: that is an error then, never "there are none".

use super::*;

/// Every app that has been added and can be started: the ones `crafthub on all` turns on.
pub fn all_added() -> Result<Vec<App>, String> {
    Ok(all_added_even_gone()?.into_iter().filter(App::available).collect())
}

/// Every app that has been added, also one whose tool is gone: turning off reaches it.
pub fn all_added_even_gone() -> Result<Vec<App>, String> {
    config::ensure_writable()?;
    Ok(Hub::load().apps().into_iter().filter(|app| app.configured).collect())
}

/// Every app whose own server is running, or may be: restarting one that says nothing tells so.
pub fn all_running() -> Result<Vec<App>, String> {
    let running = |app: &App| runs(app).unwrap_or(true);
    Ok(all_added_even_gone()?.into_iter().filter(running).collect())
}

/// Every app that is on.
pub fn all_on() -> Result<Vec<App>, String> {
    config::ensure_writable()?;
    let hub = Hub::load();
    let registered = Snapshot::take(&hub.config);
    Ok(hub.apps().into_iter().filter(|app| is_on(app, &registered)).collect())
}
