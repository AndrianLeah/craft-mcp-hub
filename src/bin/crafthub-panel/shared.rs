//! What the worker and the window share: the apps and the assistants as the worker last found them,
//! what it is doing, and what the last action came to.

use crate::actions::Removed;
use crate::jobs::{Doing, Job};
use crate::lang::Language;
use crate::model::Badge;
use crafthub::config::LIVE_SUFFIX;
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
    /// What the checks to come are about, shown as waiting.
    pub planned: Vec<Topic>,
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
    /// The job was done all the same, and only part of it didn't work: what is left needs the person.
    pub in_part: bool,
    /// The app it is about, for Diagnose.
    pub app: Option<String>,
    /// The fix, as the window's main button: its words, and the port it moves the app to.
    pub fix: Option<(String, u16)>,
    /// The job that couldn't be done, or not all of it.
    pub job: Option<Job>,
}

impl Failure {
    /// The mark over it: red, or amber when the job was done and what is left needs the person.
    pub fn badge(&self) -> Badge {
        if self.in_part {
            Badge::Notice
        } else {
            Badge::Problem
        }
    }
}

/// What uninstalling would do: in short, and step by step.
#[derive(Clone)]
pub struct Removal {
    pub summary: uninstall::Summary,
    pub steps: Vec<uninstall::Step>,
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
    pub done: Vec<Removed>,
    /// What is left to do by hand.
    pub left_over: Option<uninstall::LeftOver>,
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
    /// The same file, never cut short, when what is in it can't be read: whether it has the apps
    /// isn't known then.
    pub unread: Option<String>,
}

/// How many times in a row an AI client's settings can't be read before that is a problem: they
/// can't for an instant whenever the client writes them.
pub const PATIENCE: u32 = 3;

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

/// What the last action did: a sentence for what happened, one for what to do next, and a link when
/// there is a problem.
#[derive(Clone)]
pub struct Note {
    /// When it was said: the same words said again are news again.
    pub at: Instant,
    pub tone: Tone,
    pub text: String,
    pub next: String,
    pub link: Option<(String, Link)>,
}

impl Note {
    pub fn done(text: impl Into<String>, next: impl Into<String>) -> Note {
        Note { at: Instant::now(), tone: Tone::Done, text: text.into(), next: next.into(), link: None }
    }

    pub fn plain(text: impl Into<String>, next: impl Into<String>) -> Note {
        Note { tone: Tone::Plain, ..Note::done(text, next) }
    }

    pub fn problem(text: impl Into<String>, link: &str, to: Link) -> Note {
        Note { tone: Tone::Problem, link: Some((link.to_string(), to)), ..Note::done(text, "") }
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
    /// The AI clients whose settings couldn't be read the last times, and how many times in a row.
    pub missed: HashMap<&'static str, u32>,
    /// What the last action did.
    pub note: Option<Note>,
    /// The jobs asked for and not over, the one under way first: the same one isn't asked for
    /// twice meanwhile.
    pub asked: Vec<Job>,
    /// What the worker is doing, or is about to: what starts a job waits meanwhile.
    pub busy: Option<Busy>,
    pub checks: HashMap<String, CheckResult>,
    pub diagnosis: Option<DiagnosisView>,
    /// What went wrong, for its window. The last such stays, for the status line's link back to it.
    pub failure: Option<Failure>,
    pub last_failure: Option<Failure>,
    /// What uninstalling would do, once the worker has found out.
    pub removal: Option<Removal>,
    /// Uninstalling, once it has begun: the panel then only says how far along it is, and closes.
    pub uninstalling: Option<Uninstalling>,
    /// A newer Craft MCP Hub on GitHub, once the check has found one.
    pub newer: Option<Newer>,
    /// The languages the panel can be in, and those whose file is broken.
    pub languages: Vec<Language>,
    /// The folders the hub also looks in for apps, as the settings have them.
    pub app_folders: Vec<String>,
}

impl Shared {
    /// A job was asked for: what starts one waits from now on, before the worker gets to it. One
    /// that is over at once is waited for by nothing: each choice is kept, and the last one stays.
    pub fn ask(&mut self, job: Job) {
        if job.doing("").is_some() {
            self.asked.push(job);
            if self.busy.is_none() {
                self.busy = self.next();
            }
        }
    }

    /// A job is over: the next one asked for has its turn.
    pub fn over(&mut self, job: &Job) {
        self.asked.retain(|asked| asked != job);
        self.busy = self.next();
    }

    /// Shows a note, from now on.
    pub fn say(&mut self, note: Note) {
        self.note = Some(Note { at: Instant::now(), ..note });
    }

    /// A job couldn't be done, or not all of it: a note says so, and the window that says why opens.
    pub fn failed(&mut self, said: String, failure: Failure) {
        self.say(Note::problem(said, &tr!("See why"), Link::Error));
        self.last_failure = Some(failure.clone());
        self.failure = Some(failure);
    }

    /// What the first job asked for is about to do.
    fn next(&self) -> Option<Busy> {
        let job = self.asked.first()?;
        let apps: Vec<&Row> = self.rows.iter().filter(|row| job.takes(row)).collect();
        let app = job.about().map(str::to_string).or_else(|| apps.first().map(|row| row.app.id.clone()));
        let name = app.as_ref().map_or_else(|| self.subject(job), |app| self.name(app));
        let Doing { status, row } = job.doing(&name)?;
        Some(Busy { text: status, doing: row, app, step: (apps.len() > 1).then_some((1, apps.len())) })
    }

    /// The name of what a job is about, its app or its assistant; empty for the others. An app to
    /// add goes by the name typed for it.
    pub fn subject(&self, job: &Job) -> String {
        match job {
            Job::AddCustom { id, options } => options.name.as_ref().unwrap_or(id).clone(),
            Job::SetClient(id, _) => self.clients.iter().find(|client| client.id == *id).map_or(*id, |client| client.name).to_string(),
            job => job.about().map(|id| self.name(id)).unwrap_or_default(),
        }
    }

    /// An app's name. A live server that isn't set up yet has no row: it is called after its app,
    /// as the hub will.
    pub fn name(&self, id: &str) -> String {
        let shown = |id: &str| self.rows.iter().find(|row| row.app.id == id).map(|row| row.app.name.clone());
        let live = || Some(format!("{} Live", shown(id.strip_suffix(LIVE_SUFFIX)?)?));
        shown(id).or_else(live).unwrap_or_else(|| id.to_string())
    }
}
