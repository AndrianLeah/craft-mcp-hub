//! What the worker and the window share: the apps and the assistants as the worker last found them,
//! what it is doing, and what the last action came to.

use crafthub::doctor::{Check, Topic};
use crafthub::hub::{App, AppState};
use crafthub::uninstall;
use crafthub::update_check::Newer;
use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone)]
pub struct Row {
    pub app: App,
    pub state: AppState,
    /// For an app whose port another program has: a free one to move it to, as the hub picks them.
    pub free_port: Option<u16>,
    /// The app's live server has been set up: it has a row of its own.
    pub live_set_up: bool,
    /// The app's tool can drive its open window. Kept here because finding out may run the tool,
    /// which the worker does.
    pub can_go_live: bool,
}

/// What a check found: a few words for the row, and the whole answer for its tooltip.
#[derive(Clone)]
pub struct CheckResult {
    pub ok: bool,
    pub short: String,
    pub text: String,
    pub at: Instant,
}

/// An app's diagnosis in its window: the checks as they come in, and the full report once done.
#[derive(Clone)]
pub struct DiagnosisView {
    pub id: String,
    pub name: String,
    /// Whether the app is on: one that is off is expected to be in no client.
    pub on: bool,
    /// The checks to come, by topic and name, shown as waiting.
    pub planned: Vec<(Topic, String)>,
    pub checks: Vec<Check>,
    /// `None` while the checks run.
    pub report: Option<String>,
}

/// What went wrong, for its window.
#[derive(Clone)]
pub struct Failure {
    /// "PhotoCraft couldn't turn on".
    pub title: String,
    /// Why, and what is free when the fix is another port.
    pub text: String,
    /// The app it is about, for Diagnose.
    pub app: Option<String>,
    /// The fix, as the window's main button: its words, and the port it moves the app to.
    pub fix: Option<(String, u16)>,
}

/// Uninstalling, as its window shows it.
#[derive(Clone)]
pub struct Uninstalling {
    /// How many apps it turns off.
    pub apps: usize,
    /// The parts it has to do, and the one under way.
    pub stages: Vec<uninstall::Stage>,
    pub stage: Option<uninstall::Stage>,
    /// What was done, step by step, once it is over.
    pub done: Vec<(uninstall::Stage, String, Result<(), String>)>,
    /// What is left to do by hand.
    pub left_over: Option<String>,
    pub finished: bool,
}

/// An AI client the hub can register apps with, for the chips at the top.
#[derive(Clone)]
pub struct ClientRow {
    pub id: &'static str,
    pub name: &'static str,
    pub found: bool,
    pub enabled: bool,
    pub needs_restart: bool,
    /// Its settings file, with the home folder as `~`: where turning it on writes.
    pub file: String,
}

/// How the status line starts: a tick for what is done, a dot for a problem, or for news that is
/// neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Done,
    Problem,
    Plain,
}

/// Where the status line's link leads.
#[derive(Clone)]
pub enum Link {
    /// An app's diagnosis.
    Diagnose(String),
    /// Back to the window that said what went wrong.
    Error,
}

/// What the last action did, in the status line until the next one: a sentence for what happened,
/// one for what to do next, and a link when there is a problem.
#[derive(Clone)]
pub struct Note {
    pub tone: Tone,
    pub text: String,
    pub next: String,
    pub link: Option<(String, Link)>,
}

impl Note {
    pub fn done(text: impl Into<String>, next: impl Into<String>) -> Note {
        Note { tone: Tone::Done, text: text.into(), next: next.into(), link: None }
    }

    pub fn plain(text: impl Into<String>, next: impl Into<String>) -> Note {
        Note { tone: Tone::Plain, ..Note::done(text, next) }
    }

    pub fn problem(text: impl Into<String>, link: &str, to: Link) -> Note {
        Note { tone: Tone::Problem, text: text.into(), next: String::new(), link: Some((link.to_string(), to)) }
    }
}

/// What the worker is doing.
#[derive(Clone)]
pub struct Busy {
    /// For the status line: "Turning on PhotoCraft…".
    pub text: String,
    /// For the app's row, next to a spinner: "Turning on…".
    pub doing: String,
    /// The app it works on, whose row waits meanwhile.
    pub app: Option<String>,
    /// How far along an action on several apps is: this one of so many.
    pub step: Option<(usize, usize)>,
}

#[derive(Default)]
pub struct Shared {
    pub rows: Vec<Row>,
    /// Whether the apps have been looked for: until then the panel says it is looking.
    pub loaded: bool,
    pub clients: Vec<ClientRow>,
    /// What the last action did.
    pub note: Option<Note>,
    /// What the worker is doing right now. The row it works on waits, and so do the buttons that
    /// act on every app.
    pub busy: Option<Busy>,
    pub checks: HashMap<String, CheckResult>,
    pub diagnosis: Option<DiagnosisView>,
    /// What went wrong, for its window. The last such stays, for the status line's link back to it.
    pub failure: Option<Failure>,
    pub last_failure: Option<Failure>,
    /// Uninstalling, once it has begun: the panel then only says how far along it is, and closes.
    pub uninstalling: Option<Uninstalling>,
    /// A newer Craft MCP Hub on GitHub, once the check has found one.
    pub newer: Option<Newer>,
    /// The folders the hub also looks in for apps, as the settings have them.
    pub app_folders: Vec<String>,
}
