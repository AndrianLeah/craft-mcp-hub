//! What the worker asks the hub for, all in one place: the tests put a hub there that answers as
//! they say, and touches nothing.

use crate::shared::Shared;
use crafthub::catalog;
use crafthub::control::CheckOk;
use crafthub::doctor::{self, Check, Diagnosis};
use crafthub::hub::{self, AddOptions, App};
use crafthub::uninstall::{self, Stage};
use std::sync::Mutex;

/// What was done of a part of uninstalling: the step, and why it couldn't be done.
pub type Removed = (Stage, String, Result<(), String>);

pub trait Actions {
    /// Finds out how the apps and the assistants are now.
    fn refresh(&self, shared: &Mutex<Shared>);
    fn turn_on(&self, id: &str) -> Result<(), String>;
    fn turn_off(&self, id: &str) -> Result<(), String>;
    fn restart(&self, id: &str) -> Result<(), String>;
    fn remove(&self, id: &str) -> Result<(), String>;
    fn close_library(&self, id: &str) -> Result<(), String>;
    fn set_port(&self, id: &str, port: u16) -> Result<(), String>;
    fn set_roots(&self, id: &str, folders: &[String], save: Option<&str>) -> Result<(), String>;
    fn add(&self, id: &str, options: AddOptions) -> Result<App, String>;
    fn check(&self, id: &str) -> Result<CheckOk, String>;
    /// Returns how many apps the client has now.
    fn enable_client(&self, id: &str) -> Result<usize, String>;
    fn disable_client(&self, id: &str) -> Result<(), String>;
    /// Returns how many apps the launcher's list has.
    fn update_catalog(&self) -> Result<usize, String>;
    /// Returns the apps found there.
    fn set_app_folders(&self, folders: &[String]) -> Result<Vec<String>, String>;
    fn diagnose(&self, id: &str, progress: &mut dyn FnMut(&[Check])) -> Diagnosis;
    /// Returns what was done, and what is left to do by hand.
    fn uninstall(&self, progress: &mut dyn FnMut(Stage)) -> (Vec<Removed>, Option<String>);
}

/// The hub on this computer.
pub struct ThisHub;

impl Actions for ThisHub {
    fn refresh(&self, shared: &Mutex<Shared>) {
        crate::worker::refresh(shared);
    }

    fn turn_on(&self, id: &str) -> Result<(), String> {
        hub::turn_on(id)
    }

    fn turn_off(&self, id: &str) -> Result<(), String> {
        hub::turn_off(id)
    }

    fn restart(&self, id: &str) -> Result<(), String> {
        hub::restart(id)
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        hub::remove(id)
    }

    fn close_library(&self, id: &str) -> Result<(), String> {
        hub::close_library(id)
    }

    fn set_port(&self, id: &str, port: u16) -> Result<(), String> {
        hub::set_port(id, port)
    }

    fn set_roots(&self, id: &str, folders: &[String], save: Option<&str>) -> Result<(), String> {
        hub::set_roots(id, folders, save)
    }

    fn add(&self, id: &str, options: AddOptions) -> Result<App, String> {
        hub::add(id, options)
    }

    fn check(&self, id: &str) -> Result<CheckOk, String> {
        hub::check(id)
    }

    fn enable_client(&self, id: &str) -> Result<usize, String> {
        hub::enable_client(id).map(|apps| apps.len())
    }

    fn disable_client(&self, id: &str) -> Result<(), String> {
        hub::disable_client(id)
    }

    fn update_catalog(&self) -> Result<usize, String> {
        catalog::update()
    }

    fn set_app_folders(&self, folders: &[String]) -> Result<Vec<String>, String> {
        hub::set_app_folders(folders)
    }

    fn diagnose(&self, id: &str, progress: &mut dyn FnMut(&[Check])) -> Diagnosis {
        doctor::diagnose(id, progress)
    }

    fn uninstall(&self, progress: &mut dyn FnMut(Stage)) -> (Vec<Removed>, Option<String>) {
        (uninstall::run_with(progress), uninstall::left_over())
    }
}
