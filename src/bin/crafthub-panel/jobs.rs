//! What the window asks the worker for. Each job says for itself what it is about, job by job: a
//! new one doesn't compile until all of it is said.

use crate::shared::Row;
use crafthub::config::Theme;
use crafthub::hub::{AddOptions, StateKind};

#[derive(Clone, Debug, PartialEq)]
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
    /// Opens the folder where people put the languages they add.
    OpenLanguageFolder,
    /// Keeps the panel's theme (none: the system's) in the hub's settings.
    SetTheme(Option<Theme>),
    SetUpNew,
    AllOn,
    AllOff,
    CheckAll,
    UpdateCatalog,
    /// Looks for the apps again, with the launcher's newest list of them.
    LookAgain,
    SetClient(&'static str, bool),
    /// Finds out what uninstalling would do.
    PlanUninstall,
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
            Job::SetClient(..) | Job::SetLanguage(_) | Job::OpenLanguageFolder | Job::SetTheme(_) | Job::PlanUninstall | Job::Uninstall => None,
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
            Job::SetClient(..) | Job::SetLanguage(_) | Job::OpenLanguageFolder | Job::SetTheme(_) | Job::PlanUninstall | Job::Uninstall => false,
        }
    }

    /// Whether it acts on this app: the one it is about or, for a job on every app, each one it
    /// changes something for.
    pub fn takes(&self, row: &Row) -> bool {
        match self {
            Job::SetUpNew => row.state.kind == StateKind::New,
            Job::AllOn => row.app.configured && row.app.installed(),
            Job::AllOff | Job::CheckAll => row.state.is_on(),
            Job::Add(id)
            | Job::Remove(id)
            | Job::TurnOn(id)
            | Job::TurnOff(id)
            | Job::Restart(id)
            | Job::SetPort(id, _)
            | Job::SetRoots(id, _, _)
            | Job::CloseLibrary(id)
            | Job::Diagnose(id)
            | Job::MoveAndTurnOn(id, _) => *id == row.app.id,
            Job::AddCustom { .. } | Job::UpdateCatalog | Job::LookAgain | Job::SetAppFolders(_) => false,
            Job::SetClient(..) | Job::SetLanguage(_) | Job::OpenLanguageFolder | Job::SetTheme(_) | Job::PlanUninstall | Job::Uninstall => false,
        }
    }

    /// What is going on while it runs. `name` is its app's or its assistant's; for a job on every
    /// app, the one's whose turn it is.
    pub fn doing(&self, name: &str) -> Option<Doing> {
        let both = |status: String, row: String| Some(Doing { status, row });
        let status = |status: String| Some(Doing { status, row: String::new() });
        match self {
            Job::Add(_) | Job::TurnOn(_) | Job::SetUpNew | Job::AllOn => both(tr!("Turning on {name}…", name = name), tr!("Turning on…")),
            Job::TurnOff(_) | Job::AllOff => both(tr!("Turning off {name}…", name = name), tr!("Turning off…")),
            Job::Remove(_) => both(tr!("Removing {name}…", name = name), tr!("Removing…")),
            Job::Restart(_) => both(tr!("Restarting {name}…", name = name), tr!("Restarting…")),
            Job::SetPort(_, port) | Job::MoveAndTurnOn(_, port) => both(tr!("Moving {name} to port {port}…", name = name, port = port), tr!("Moving…")),
            Job::SetRoots(..) => both(tr!("Changing the files {name} may use…", name = name), tr!("Changing…")),
            Job::CloseLibrary(_) => both(tr!("Releasing the library of {name}…", name = name), tr!("Releasing…")),
            Job::Diagnose(_) | Job::CheckAll => both(tr!("Checking {name}…", name = name), tr!("Checking…")),
            Job::AddCustom { .. } => status(tr!("Adding {name}…", name = name)),
            Job::SetClient(_, true) => status(tr!("Adding your apps to {client}…", client = name)),
            Job::SetClient(_, false) => status(tr!("Taking your apps out of {client}…", client = name)),
            Job::UpdateCatalog => status(tr!("Fetching the list of apps…")),
            Job::LookAgain => status(tr!("Looking for the apps…")),
            Job::SetAppFolders(_) => status(tr!("Looking for apps in these folders…")),
            Job::Uninstall => status(tr!("Uninstalling Craft MCP Hub…")),
            // Over at once.
            Job::SetLanguage(_) | Job::OpenLanguageFolder | Job::SetTheme(_) | Job::PlanUninstall => None,
        }
    }

    /// The sentence that says it was done for every app, though not all of it worked for each; none
    /// for a job that isn't on several.
    pub fn done_in_part(&self) -> Option<String> {
        match self {
            Job::SetUpNew | Job::AllOn => Some(tr!("Your apps are on, but could not be registered everywhere.")),
            Job::AllOff => Some(tr!("Your apps are off, but some assistants may still have them.")),
            Job::Add(_) | Job::AddCustom { .. } | Job::Remove(_) | Job::TurnOn(_) | Job::TurnOff(_) | Job::Restart(_) => None,
            Job::SetPort(..) | Job::SetRoots(..) | Job::CloseLibrary(_) | Job::Diagnose(_) | Job::MoveAndTurnOn(..) => None,
            Job::CheckAll | Job::UpdateCatalog | Job::LookAgain | Job::SetAppFolders(_) | Job::SetClient(..) => None,
            Job::SetLanguage(_) | Job::OpenLanguageFolder | Job::SetTheme(_) | Job::PlanUninstall | Job::Uninstall => None,
        }
    }

    /// The sentence that says it couldn't be done, with `name` as in [`Job::doing`]; none for a job
    /// that can only find things out.
    pub fn failed(&self, name: &str) -> Option<String> {
        Some(match self {
            Job::Add(_) | Job::TurnOn(_) | Job::MoveAndTurnOn(..) => tr!("{name} couldn't turn on.", name = name),
            Job::TurnOff(_) => tr!("{name} couldn't turn off.", name = name),
            Job::Remove(_) => tr!("{name} couldn't be removed.", name = name),
            Job::Restart(_) => tr!("{name} couldn't restart.", name = name),
            Job::SetPort(_, port) => tr!("{name} couldn't move to port {port}.", name = name, port = port),
            Job::SetRoots(..) => tr!("The files {name} may use couldn't be changed.", name = name),
            Job::CloseLibrary(_) => tr!("{name} couldn't release its library.", name = name),
            Job::AddCustom { .. } => tr!("{name} couldn't be added.", name = name),
            Job::SetUpNew => tr!("Not every new app could be set up."),
            Job::AllOn => tr!("Not every app could turn on."),
            Job::AllOff => tr!("Not every app could turn off."),
            Job::SetClient(_, true) => tr!("Your apps couldn't be added to {client}.", client = name),
            Job::SetClient(_, false) => tr!("Your apps couldn't be taken out of {client}.", client = name),
            Job::UpdateCatalog => tr!("The list of apps couldn't be fetched."),
            Job::SetAppFolders(_) => tr!("The folders couldn't be kept."),
            Job::SetLanguage(_) => tr!("The language couldn't be kept for next time."),
            Job::OpenLanguageFolder => tr!("The folder for the languages couldn't be opened."),
            Job::SetTheme(_) => tr!("The theme couldn't be kept for next time."),
            Job::Diagnose(_) | Job::CheckAll | Job::LookAgain | Job::PlanUninstall | Job::Uninstall => return None,
        })
    }
}

/// What the panel says while a job runs.
pub struct Doing {
    /// For the status line: "Turning on PhotoCraft…".
    pub status: String,
    /// For the app's row, next to a turning mark: "Turning on…". Empty for a job about no app.
    pub row: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// While a job is about an app, the app's row waits with a word for what is being done to it,
    /// and the job that turns an app on is about one.
    #[test]
    fn a_job_about_an_app_has_a_word_for_its_row() {
        let id = || "photocraft".to_string();
        let jobs = [
            Job::Add(id()),
            Job::Remove(id()),
            Job::TurnOn(id()),
            Job::TurnOff(id()),
            Job::Restart(id()),
            Job::SetPort(id(), 7801),
            Job::SetRoots(id(), Vec::new(), None),
            Job::CloseLibrary(id()),
            Job::Diagnose(id()),
            Job::MoveAndTurnOn(id(), 7801),
        ];
        for job in jobs {
            assert_eq!(job.about(), Some("photocraft"), "{job:?}");
            let doing = job.doing("PhotoCraft").expect("it takes a while");
            assert!(doing.status.contains("PhotoCraft") && !doing.row.is_empty(), "{job:?}: {} / {}", doing.status, doing.row);
        }
        for job in [Job::AddCustom { id: id(), options: AddOptions::default() }, Job::SetClient("codex", true), Job::LookAgain, Job::Uninstall] {
            assert!(job.about().is_none() && !job.turns_on(), "{job:?}");
            assert!(job.doing("").is_some_and(|doing| doing.row.is_empty()), "{job:?} has no row to say it in");
        }
    }
}
