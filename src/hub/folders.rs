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
    change_app_folders(|_| Ok(folders.to_vec())).map(|kept| apps_in(&kept))
}

/// Changes the folders the hub also looks in for apps, from the ones it looks in now. Returns them
/// as they are kept.
fn change_app_folders(change: impl FnOnce(&[String]) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    let kept = config::update(|config| {
        let saved = &config.app_folders;
        let mut kept: Vec<String> = Vec::new();
        for folder in change(saved)? {
            let full = if saved.contains(&folder) { folder } else { absolute(&folder) };
            if !saved.iter().any(|old| paths::same_path(old, &full)) && !Path::new(&full).is_dir() {
                return Err(format!("There is no folder at {full}."));
            }
            if !kept.iter().any(|other| paths::same_path(other, &full)) {
                kept.push(full);
            }
        }
        config.app_folders = kept.clone();
        Ok(kept)
    })?;
    discover::forget_all();
    Ok(kept)
}

/// Adds a folder the hub also looks in for apps. Returns the names of the apps found in it.
pub fn add_app_folder(folder: &str) -> Result<Vec<String>, String> {
    let full = absolute(folder);
    if !Path::new(&full).is_dir() {
        return Err(format!("There is no folder at {full}."));
    }
    change_app_folders(|saved| Ok([saved, std::slice::from_ref(&full)].concat()))?;
    Ok(apps_in(&[full]))
}

/// Stops looking for apps in a folder, as written or as a full path.
pub fn remove_app_folder(folder: &str) -> Result<(), String> {
    let full = absolute(folder);
    change_app_folders(|saved| {
        let kept: Vec<String> = saved.iter().filter(|saved| !paths::same_path(saved, folder) && !paths::same_path(saved, &full)).cloned().collect();
        if kept.len() == saved.len() {
            return Err(format!("The hub doesn't look for apps in {folder}: `crafthub app-folders` lists the folders it looks in."));
        }
        Ok(kept)
    })
    .map(|_| ())
}
