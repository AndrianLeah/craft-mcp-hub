//! What the window asks the worker for. Each job says for itself what it is about, job by job: a
//! new one doesn't compile until all of it is said.

use crafthub::hub::AddOptions;

#[derive(Debug)]
pub enum Job {
    Add(String),
    AddCustom {
        id: String,
        options: AddOptions,
    },
    Remove(String),
    TurnOn(String),
    TurnOff(String),
    Restart(String),
    SetPort(String, u16),
    /// The folders an app may use (none: any file), and the one it saves into, for an app that
    /// saves into one folder only.
    SetRoots(String, Vec<String>, Option<String>),
    /// The folders the hub also looks in for apps: all of them, as the window leaves them.
    SetAppFolders(Vec<String>),
    CloseLibrary(String),
    Diagnose(String),
    /// Moves an app to a free port, then turns it on.
    MoveAndTurnOn(String, u16),
    /// Keeps the panel's language, by its code, in the hub's settings.
    SetLanguage(String),
    /// Keeps the panel's theme (`light`, `dark`, or none for the system's) in the hub's settings.
    SetTheme(Option<String>),
    SetUpNew,
    AllOn,
    AllOff,
    CheckAll,
    UpdateCatalog,
    /// Looks for the apps again, with the launcher's newest list of them.
    LookAgain,
    SetClient(&'static str, bool),
    Uninstall,
}

impl Job {
    /// The one app of the hub's it is about: its row waits meanwhile, and when it fails the window
    /// that says why offers that app's diagnosis.
    pub fn about(&self) -> Option<&str> {
        match self {
            Job::Add(id)
            | Job::Remove(id)
            | Job::TurnOn(id)
            | Job::TurnOff(id)
            | Job::Restart(id)
            | Job::SetPort(id, _)
            | Job::SetRoots(id, _, _)
            | Job::CloseLibrary(id)
            | Job::Diagnose(id)
            | Job::MoveAndTurnOn(id, _) => Some(id),
            // Not one of the hub's apps until it is added.
            Job::AddCustom { .. } => None,
            Job::SetUpNew | Job::AllOn | Job::AllOff | Job::CheckAll => None,
            Job::UpdateCatalog | Job::LookAgain | Job::SetAppFolders(_) => None,
            Job::SetClient(..) | Job::SetLanguage(_) | Job::SetTheme(_) | Job::Uninstall => None,
        }
    }

    /// Whether it turns that app on: when it can't because something has the app's port, a free one
    /// is offered.
    pub fn turns_on(&self) -> bool {
        match self {
            Job::Add(_) | Job::TurnOn(_) | Job::MoveAndTurnOn(..) => true,
            Job::Remove(_) | Job::TurnOff(_) | Job::Restart(_) | Job::SetPort(..) | Job::SetRoots(..) | Job::CloseLibrary(_) | Job::Diagnose(_) => false,
            Job::AddCustom { .. } => false,
            Job::SetUpNew | Job::AllOn | Job::AllOff | Job::CheckAll => false,
            Job::UpdateCatalog | Job::LookAgain | Job::SetAppFolders(_) => false,
            Job::SetClient(..) | Job::SetLanguage(_) | Job::SetTheme(_) | Job::Uninstall => false,
        }
    }
}
