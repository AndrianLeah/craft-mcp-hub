//! What the person is filling in, in the windows for a custom app and for the files an app may use.

use crate::text::sentence;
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

impl CustomForm {
    /// Takes the tool at `path`, names the app after it, and finds out in the background whether
    /// the hub can run it.
    pub fn choose(&mut self, path: &Path) {
        self.cli = path.to_string_lossy().into_owned();
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.id = stem.trim_end_matches("-cli").replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-");
        self.name = self.id.split('-').filter(|word| !word.is_empty()).map(sentence).collect::<Vec<_>>().join(" ");
        let recognized = Arc::new(Mutex::new(None));
        self.recognized = recognized.clone();
        let cli = vec![self.cli.clone()];
        thread::spawn(move || *lock(&recognized) = Some(profiles::has_mcp(&cli)));
    }

    /// Asks for the tool with the system's own file dialog.
    pub fn pick(&mut self) {
        if let Some(file) = rfd::FileDialog::new().set_title(tr!("The app's command-line tool")).pick_file() {
            self.choose(&file);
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
