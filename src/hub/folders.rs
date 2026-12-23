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
pub fn set_app_folders(folders: &[String]) -> Result<Vec<String>, ActionError> {
    config::ensure_writable()?;
    let saved = Config::load().app_folders;
    let mut kept: Vec<String> = Vec::new();
    for folder in folders {
        let full = if saved.contains(folder) { folder.clone() } else { paths::full(folder) };
        if !holds(&saved, &full) {
            must_be_there(&full)?;
        }
        if !holds(&kept, &full) {
            kept.push(full);
        }
    }
    change_app_folders(|folders| {
        folders.clone_from(&kept);
        Ok(())
    })?;
    Ok(apps_in(&kept))
}

/// Whether a folder is one of these, however it is written.
fn holds(folders: &[String], folder: &str) -> bool {
    folders.iter().any(|other| paths::same_path(other, folder))
}

fn must_be_there(folder: &str) -> Result<(), Problem> {
    if Path::new(folder).is_dir() {
        Ok(())
    } else {
        Err(Problem::NoFolder(folder.to_string()))
    }
}

/// Changes the folders the hub also looks in for apps, from the ones it looks in now. `change`
/// doesn't look at the disk: a folder on a drive that doesn't answer would keep the settings locked.
fn change_app_folders(change: impl FnOnce(&mut Vec<String>) -> Result<(), ActionError>) -> Result<(), ActionError> {
    config::update_or(|config| change(&mut config.app_folders))?;
    discover::forget_all();
    Ok(())
}

/// Adds a folder the hub also looks in for apps. Returns the names of the apps found in it.
pub fn add_app_folder(folder: &str) -> Result<Vec<String>, ActionError> {
    let full = paths::full(folder);
    must_be_there(&full)?;
    change_app_folders(|folders| {
        if !holds(folders, &full) {
            folders.push(full.clone());
        }
        Ok(())
    })?;
    Ok(apps_in(&[full]))
}

/// Stops looking for apps in a folder, as written or as a full path.
pub fn remove_app_folder(folder: &str) -> Result<(), ActionError> {
    let full = paths::full(folder);
    change_app_folders(|folders| {
        let before = folders.len();
        folders.retain(|saved| !paths::same_path(saved, folder) && !paths::same_path(saved, &full));
        if folders.len() == before {
            return Err(format!("The hub doesn't look for apps in {folder}: `crafthub app-folders` lists the folders it looks in.").into());
        }
        Ok(())
    })
}
