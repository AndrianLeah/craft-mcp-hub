//! The folders the hub also looks in for apps: portable apps, or apps installed somewhere unusual.

use super::*;

/// The names of the apps of the catalog whose command-line tool is in these folders, or in the
/// folders in them.
pub fn apps_in(folders: &[String]) -> Vec<String> {
    let hub = Hub::load();
    let ids = discover::apps_under(folders, &hub.catalog.apps);
    hub.catalog.apps.iter().filter(|app| ids.contains(&app.id)).map(|app| app.name.clone()).collect()
}

/// Sets the folders the hub also looks in for apps (portable apps, apps installed somewhere
/// unusual), kept as full paths. A folder that isn't there any more can stay or go, but a new one
/// must be there. Returns the names of the apps found in them.
pub fn set_app_folders(folders: &[String]) -> Result<Vec<String>, String> {
    keep_app_folders(folders).map(|kept| apps_in(&kept))
}

/// Saves the folders, and returns them as they were kept.
fn keep_app_folders(folders: &[String]) -> Result<Vec<String>, String> {
    Config::load().writable()?;
    let saved = Config::load().app_folders;
    let mut kept: Vec<String> = Vec::new();
    for folder in folders {
        let full = if saved.iter().any(|old| old == folder) { folder.clone() } else { absolute(folder) };
        if !saved.iter().any(|old| paths::same_path(old, &full)) && !Path::new(&full).is_dir() {
            return Err(format!("There is no folder at {full}."));
        }
        if !kept.iter().any(|other| paths::same_path(other, &full)) {
            kept.push(full);
        }
    }
    {
        let _lock = config::lock()?;
        let mut config = Config::load();
        config.app_folders = kept.clone();
        config.save()?;
    }
    discover::forget_all();
    Ok(kept)
}

/// Adds a folder the hub also looks in for apps. Returns the names of the apps found in it.
pub fn add_app_folder(folder: &str) -> Result<Vec<String>, String> {
    let full = absolute(folder);
    if !Path::new(&full).is_dir() {
        return Err(format!("There is no folder at {full}."));
    }
    let mut folders = Config::load().app_folders;
    folders.push(full.clone());
    keep_app_folders(&folders)?;
    Ok(apps_in(&[full]))
}

/// Stops looking for apps in a folder, as written or as a full path.
pub fn remove_app_folder(folder: &str) -> Result<(), String> {
    let full = absolute(folder);
    let folders = Config::load().app_folders;
    let kept: Vec<String> = folders.iter().filter(|saved| !paths::same_path(saved, folder) && !paths::same_path(saved, &full)).cloned().collect();
    if kept.len() == folders.len() {
        return Err(format!("The hub doesn't look for apps in {folder}: `crafthub app-folders` lists the folders it looks in."));
    }
    keep_app_folders(&kept).map(|_| ())
}
