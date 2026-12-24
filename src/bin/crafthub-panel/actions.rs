//! What the worker asks the hub for, all in one place: the tests put a hub there that answers as
//! they say, and touches nothing.

use crate::lang;
use crate::shared::{Removal, Shared};
use crafthub::config::{Config, Theme};
use crafthub::control::CheckOk;
use crafthub::doctor::{self, Check, Diagnosis};
use crafthub::hub::{self, ActionError, AddOptions, App, Hub, Problem};
use crafthub::sync::lock;
use crafthub::uninstall::{self, LeftOver, Stage, Undone};
use crafthub::{catalog, clients, discover};
use std::process::Command;
use std::sync::Mutex;

/// What was done of a part of uninstalling: the step, and why it couldn't be done.
pub type Removed = (Stage, String, Result<(), Undone>);

pub trait Actions {
    /// Finds out how the apps and the assistants are now.
    fn refresh(&self, shared: &Mutex<Shared>);
    fn turn_on(&self, id: &str) -> Result<(), ActionError>;
    fn turn_off(&self, id: &str) -> Result<(), ActionError>;
    fn restart(&self, id: &str) -> Result<(), ActionError>;
    fn remove(&self, id: &str) -> Result<(), ActionError>;
    fn close_library(&self, id: &str) -> Result<(), ActionError>;
    fn set_port(&self, id: &str, port: u16) -> Result<(), ActionError>;
    /// A port to move an app to, when something else has its own.
    fn free_port(&self) -> u16;
    fn set_roots(&self, id: &str, folders: &[String], save: Option<&str>) -> Result<(), ActionError>;
    fn add(&self, id: &str, options: AddOptions) -> Result<App, ActionError>;
    fn check(&self, id: &str) -> Result<CheckOk, ActionError>;
    /// Returns how many apps the client has now.
    fn enable_client(&self, id: &str) -> Result<usize, ActionError>;
    fn disable_client(&self, id: &str) -> Result<(), ActionError>;
    /// Fetches the launcher's list, and has the apps looked for anew. Returns how many it has.
    fn update_catalog(&self) -> Result<usize, ActionError>;
    /// Returns the apps found there.
    fn set_app_folders(&self, folders: &[String]) -> Result<Vec<String>, ActionError>;
    /// Keeps the panel's language for next time, by its code.
    fn set_language(&self, code: &str) -> Result<(), ActionError>;
    /// Keeps the panel's theme for next time; `None` is the system's.
    fn set_theme(&self, theme: Option<Theme>) -> Result<(), ActionError>;
    fn diagnose(&self, id: &str, progress: &mut dyn FnMut(&[Check])) -> Diagnosis;
    /// Opens the folder for the languages people add, made if need be, in the system's file manager.
    /// Why it couldn't is in the words of the system.
    fn open_language_folder(&self) -> Result<(), String>;
    /// Finds out what uninstalling would do.
    fn removal(&self) -> Removal;
    /// Returns what was done, and what is left to do by hand.
    fn uninstall(&self, progress: &mut dyn FnMut(Stage)) -> (Vec<Removed>, Vec<LeftOver>);
}

/// The hub on this computer.
pub struct ThisHub;

impl Actions for ThisHub {
    fn refresh(&self, shared: &Mutex<Shared>) {
        crate::worker::refresh(shared);
        let languages = lang::available();
        lock(shared).languages = languages;
    }

    fn turn_on(&self, id: &str) -> Result<(), ActionError> {
        hub::turn_on(id)
    }

    fn turn_off(&self, id: &str) -> Result<(), ActionError> {
        hub::turn_off(id)
    }

    fn restart(&self, id: &str) -> Result<(), ActionError> {
        hub::restart(id)
    }

    fn remove(&self, id: &str) -> Result<(), ActionError> {
        hub::remove(id)
    }

    fn close_library(&self, id: &str) -> Result<(), ActionError> {
        hub::close_library(id)
    }

    fn set_port(&self, id: &str, port: u16) -> Result<(), ActionError> {
        hub::set_port(id, port)
    }

    fn free_port(&self) -> u16 {
        hub::free_port(&Config::load(), None)
    }

    fn set_roots(&self, id: &str, folders: &[String], save: Option<&str>) -> Result<(), ActionError> {
        hub::set_roots(id, folders, save)
    }

    fn add(&self, id: &str, options: AddOptions) -> Result<App, ActionError> {
        hub::add(id, options)
    }

    fn check(&self, id: &str) -> Result<CheckOk, ActionError> {
        hub::check(id)
    }

    fn enable_client(&self, id: &str) -> Result<usize, ActionError> {
        hub::enable_client(id).map(|apps| apps.len())
    }

    fn disable_client(&self, id: &str) -> Result<(), ActionError> {
        hub::disable_client(id)
    }

    fn update_catalog(&self) -> Result<usize, ActionError> {
        let listed = catalog::update().map_err(Problem::Catalog);
        discover::forget_all();
        clients::forget_claude();
        Ok(listed?)
    }

    fn set_app_folders(&self, folders: &[String]) -> Result<Vec<String>, ActionError> {
        hub::set_app_folders(folders)
    }

    fn set_language(&self, code: &str) -> Result<(), ActionError> {
        Ok(hub::set_language(code)?)
    }

    fn set_theme(&self, theme: Option<Theme>) -> Result<(), ActionError> {
        Ok(hub::set_theme(theme)?)
    }

    fn diagnose(&self, id: &str, progress: &mut dyn FnMut(&[Check])) -> Diagnosis {
        doctor::diagnose(id, progress)
    }

    fn open_language_folder(&self) -> Result<(), String> {
        let folder = lang::folder();
        std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        let opener = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        Command::new(opener).arg(&folder).spawn().map(drop).map_err(|error| format!("{opener}: {error}"))
    }

    fn removal(&self) -> Removal {
        let apps = Hub::load().apps();
        Removal { summary: uninstall::summary(&apps), steps: uninstall::steps(&apps) }
    }

    fn uninstall(&self, progress: &mut dyn FnMut(Stage)) -> (Vec<Removed>, Vec<LeftOver>) {
        let uninstalled = uninstall::run(progress);
        (uninstalled.done, uninstalled.left_over)
    }
}
