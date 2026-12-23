//! The apps' command-line tools: finding them, and fetching those the hub fetches (macOS).

use super::*;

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
    let Some(listed) = hub.listed(&app.id) else { return };
    if fetch::outdated(listed) && fetch::fetch_cli(listed).is_ok() && app.port != 0 {
        control::shutdown(&app.id, app.port);
    }
}

/// An app's name and what happened when its tool was fetched.
pub type Fetched = (String, Result<String, String>);

/// Fetches the command-line tool of every app whose desktop app is installed without one, and
/// updates the ones fetched for an older version. Returns each app's outcome.
pub fn fetch_tools(only: Option<&str>) -> Result<Vec<Fetched>, String> {
    let hub = Hub::load();
    let apps: Vec<&CatalogApp> = match only {
        Some(id) => vec![hub.listed(id).ok_or_else(|| unknown(id))?],
        None => hub.catalog.apps.iter().filter(|a| discover::mac_bundle(a).is_some()).collect(),
    };
    Ok(apps
        .into_iter()
        .filter_map(|listed| {
            let found = discover::find_cli(listed, &hub.config.app_folders);
            let fetched_here = found.as_deref().is_some_and(fetch::is_ours);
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
    let Some(listed) = hub.listed(id) else { return Ok(false) };
    // A tool the user chose by path is theirs to update.
    if hub.config.apps.get(id).is_some_and(|saved| !saved.cli.is_empty()) {
        return Ok(false);
    }
    let found = discover::find_cli(listed, &hub.config.app_folders);
    let fetched_here = found.as_deref().is_some_and(fetch::is_ours);
    let needed = match &found {
        None => discover::cli_fetchable(listed),
        Some(_) => fetched_here && fetch::outdated(listed),
    };
    if !needed {
        return Ok(false);
    }
    fetch::fetch_cli(listed).map(|_| true)
}
