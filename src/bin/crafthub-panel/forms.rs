//! What the person is filling in, in the windows for a custom app and for the files an app may use.

use crate::shared::Row;
use crate::text::sentence;
use crafthub::config::{valid_id, LIVE_SUFFIX};
use crafthub::hub::Origin;
use crafthub::profiles;
use crafthub::sync::lock;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

/// The custom-app window: the tool, and the names filled in from it.
#[derive(Default)]
pub struct CustomForm {
    pub cli: String,
    pub id: String,
    pub name: String,
    pub like: String,
    pub settings: String,
    /// More options are unfolded.
    pub more: bool,
    /// Whether the tool has an `mcp` command; `None` while that is being found out.
    pub recognized: Arc<Mutex<Option<bool>>>,
}

/// Why a custom app can't go by this id among these apps, said under its field; `None` when it can.
/// Under the id of another app it would take that app's place. One added before whose tool is gone
/// has its new tool this way.
pub fn refused_id(id: &str, rows: &[Row]) -> Option<String> {
    if !valid_id(id) {
        Some(tr!("lowercase letters, numbers and dashes"))
    } else if id.ends_with(LIVE_SUFFIX) {
        Some(tr!("names ending in {suffix} are for the apps' windows", suffix = LIVE_SUFFIX))
    } else {
        let other = rows.iter().find(|row| row.app.id == id && (row.app.origin != Origin::Custom || row.app.installed()))?;
        Some(tr!("{name} has this name already", name = other.app.name))
    }
}

impl CustomForm {
    /// Takes the tool at `path`, names the app after it, as no other of these apps is named (a fork
    /// often keeps the name of the tool it comes from), and finds out in the background whether the
    /// hub can run it.
    pub fn choose(&mut self, path: &Path, rows: &[Row]) {
        self.cli = path.to_string_lossy().into_owned();
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.id = stem.trim_end_matches("-cli").replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-");
        if valid_id(&self.id) && refused_id(&self.id, rows).is_some() {
            let numbered = (2..).map(|n| format!("{}-{n}", self.id)).find(|id| refused_id(id, rows).is_none());
            self.id = numbered.unwrap_or_default();
        }
        self.name = self.id.split('-').filter(|word| !word.is_empty()).map(sentence).collect::<Vec<_>>().join(" ");
        let recognized = Arc::new(Mutex::new(None));
        self.recognized = recognized.clone();
        let cli = vec![self.cli.clone()];
        thread::spawn(move || *lock(&recognized) = Some(profiles::has_mcp(&cli)));
    }

    /// Asks for the tool with the system's own file dialog.
    pub fn pick(&mut self, rows: &[Row]) {
        if let Some(file) = rfd::FileDialog::new().set_title(tr!("The app's command-line tool")).pick_file() {
            self.choose(&file, rows);
        }
    }
}

/// The window for choosing the files an app's engine may use.
pub struct RootEdit {
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
    /// Any file, rather than only the folders.
    pub any: bool,
    /// Whether the engine takes more than one folder.
    pub several: bool,
    /// Whether the engine saves into one folder only.
    pub single_save: bool,
    /// Whether any file is every drive: the engine has no file access at all without folders.
    pub every_drive: bool,
    /// For an engine that saves into one folder only: that folder. With folders, the first of them
    /// unless it is one of them.
    pub save: String,
    /// Whether the app is on, so it restarts to apply the change.
    pub running: bool,
}

impl RootEdit {
    /// Adds a folder, or puts it in place of the one folder an engine can have.
    pub fn add(&mut self, folder: String) {
        if !self.several {
            self.folders.clear();
        }
        if !self.folders.contains(&folder) {
            self.folders.push(folder);
        }
        self.any = false;
    }

    /// The folder it saves into, for an engine that saves into one folder only and is given one.
    pub fn saving(&self) -> Option<&str> {
        if !self.single_save {
            return None;
        }
        if self.any {
            return self.every_drive.then_some(self.save.as_str());
        }
        self.folders.iter().find(|folder| **folder == self.save).or(self.folders.first()).map(String::as_str)
    }
}
