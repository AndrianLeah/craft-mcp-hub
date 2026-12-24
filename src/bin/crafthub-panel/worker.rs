//! The worker thread: it refreshes what the apps are doing every couple of seconds and runs the
//! actions the buttons ask for, one at a time, so the window never waits on anything.

use crate::actions::Actions;
use crate::jobs::{Doing, Job};
use crate::shared::{Busy, CheckResult, ClientRow, Failure, Link, Note, Row, Shared, PATIENCE};
use crate::text::{and_list, apps, from_home, home_as_tilde};
use crate::{model, words};
use crafthub::clients::{self, Snapshot};
use crafthub::control::StartError;
use crafthub::hub::{self, ActionError, AddOptions, App, Done, Hub, PortConflict, Problem, StateKind};
use crafthub::sync::lock;
use crafthub::uninstall::{Stage, Undone};
use eframe::egui;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Why a job wasn't done, or not all of it.
pub enum Wrong {
    /// What went wrong with the one thing it does.
    One(ActionError),
    /// What went wrong with each of several apps, by name.
    Each(Vec<(String, ActionError)>),
    /// The custom app is added, by this id, but it couldn't be turned on.
    Added { id: String, error: ActionError },
    /// It asked something of the system, not of the hub, which says this.
    System(String),
}

impl From<ActionError> for Wrong {
    fn from(error: ActionError) -> Wrong {
        Wrong::One(error)
    }
}

impl Wrong {
    /// What to say of the job: a sentence for the note, and the window that says why. `name` is its
    /// app's or its assistant's, and `free_port` finds a port to move an app to.
    pub fn told(&self, job: &Job, name: &str, free_port: impl FnOnce() -> u16) -> (String, Failure) {
        let in_part = |error: &ActionError, name: &str| error.done.as_ref().map(|done| words::in_part(done, name));
        // A job that did its work, and only part of it didn't, isn't said to have failed.
        let done = match self {
            Wrong::One(error) => in_part(error, name),
            Wrong::Each(errors) if errors.iter().all(|(_, error)| error.done.is_some()) => job.done_in_part(),
            Wrong::Each(_) | Wrong::System(_) => None,
            Wrong::Added { error, .. } => in_part(error, name).or_else(|| Some(tr!("{name} is added, but couldn't turn on.", name = name))),
        };
        let why = match self {
            Wrong::One(error) | Wrong::Added { error, .. } => words::problems(error),
            Wrong::System(why) => why.clone(),
            Wrong::Each(errors) => {
                let of_each = |(name, error): &(String, ActionError)| match in_part(error, name) {
                    Some(done) => format!("{done}\n{}", words::problems(error)),
                    None => format!("{name}: {}", words::problems(error)),
                };
                errors.iter().map(of_each).collect::<Vec<_>>().join("\n\n")
            }
        };
        let in_part = done.is_some();
        let said = done.or_else(|| job.failed(name)).unwrap_or_else(|| tr!("Something went wrong in the hub."));
        let app = match self {
            // What is out of the hub has no diagnosis.
            Wrong::One(ActionError { done: Some(Done::Removed { .. }), .. }) | Wrong::Each(_) => None,
            Wrong::One(_) | Wrong::System(_) => job.about().map(str::to_string),
            Wrong::Added { id, .. } => Some(id.clone()),
        };
        let mut failure = Failure { in_part, app, ..Failure::of(job, &said, why) };
        // A free port is offered to the app that was to be turned on.
        let turning_on = match self {
            Wrong::One(error) => job.turns_on().then_some(error),
            Wrong::Each(_) | Wrong::System(_) => None,
            Wrong::Added { error, .. } => Some(error),
        };
        let taken = |problem: &Problem| match problem {
            Problem::Port(conflict) => Some(conflict.clone()),
            // Taken after it was looked at: as its server started.
            Problem::NoServer(StartError::PortUsed { port, by }) => Some(PortConflict::Used { port: *port, by: by.clone() }),
            _ => None,
        };
        if let Some(conflict) = turning_on.and_then(|error| error.problems.iter().find_map(taken)) {
            failure.offer_free_port(&conflict, free_port);
        }
        (said, failure)
    }
}

impl Failure {
    /// What went wrong with a job: what is said of it, and why.
    fn of(job: &Job, said: &str, why: String) -> Failure {
        let title = said.trim_end_matches('.').to_string();
        Failure { title, text: why, in_part: false, app: job.about().map(str::to_string), fix: None, job: Some(job.clone()) }
    }

    /// For an app that couldn't turn on because of its port: offers a free one, when something else
    /// has it.
    fn offer_free_port(&mut self, conflict: &PortConflict, free_port: impl FnOnce() -> u16) {
        match conflict {
            PortConflict::Reserved(_) => return,
            PortConflict::Given { .. } | PortConflict::Used { .. } => {}
        }
        let free = free_port();
        let why = words::port_conflict(conflict);
        self.text = tr!("{why}, so its server can't start there. Port {free} is free.", why = why.trim_end_matches('.'), free = free);
        self.fix = Some((tr!("Use port {port} and turn on", port = free), free));
    }
}

/// Finds out how the apps and the assistants are now, for the window.
pub fn refresh(shared: &Mutex<Shared>) {
    let hub = Hub::load();
    let registered = Snapshot::take(&hub.config);
    // Clients rewrite their settings often: when none can be read this instant, keep what we have,
    // unless it has been so for a while.
    let unread = {
        let mut shared = lock(shared);
        shared.missed = registered.unread().map(|client| (client.id, shared.missed.get(client.id).map_or(1, |times| times + 1))).collect();
        if registered.unreadable() && shared.missed.values().any(|times| *times < PATIENCE) {
            return;
        }
        shared.missed.iter().filter(|(_, times)| **times >= PATIENCE).map(|(id, _)| *id).collect::<Vec<_>>()
    };
    let apps = hub.apps();
    let states = hub::states(&apps, &registered);
    let rows: Vec<Row> = apps
        .into_iter()
        .zip(states)
        .map(|(app, state)| {
            let free_port = (state.kind == StateKind::PortBusy).then(|| hub::free_port(&hub.config, None));
            let live_set_up = hub.config.apps.get(&app.id).is_some_and(|saved| saved.live.is_some());
            let can_go_live = app.known_to_go_live().unwrap_or(false);
            Row { app, state, free_port, live_set_up, can_go_live }
        })
        .collect();
    let to_ask: Vec<App> = rows.iter().filter(|row| row.app.known_to_go_live().is_none()).map(|row| row.app.clone()).collect();
    let enabled: Vec<&str> = registered.clients().map(|client| client.id).collect();
    let client_rows: Vec<ClientRow> = clients::all()
        .iter()
        .map(|client| ClientRow {
            id: client.id,
            name: client.name,
            found: client.detected(),
            enabled: enabled.contains(&client.id),
            needs_restart: client.needs_restart,
            file: home_as_tilde(&client.settings_file()),
            unread: unread.contains(&client.id).then(|| from_home(&client.settings_file())),
        })
        .collect();
    {
        let mut shared = lock(shared);
        shared.rows = rows;
        shared.clients = client_rows;
        shared.app_folders = hub.config.app_folders.clone();
        shared.loaded = true;
    }
    // The tools whose help hasn't been read yet (once for each version) are run for it here, with
    // the apps already on the screen: one that hangs takes its time limit.
    if !to_ask.is_empty() {
        hub::read_tools(&to_ask);
        for row in &mut lock(shared).rows {
            row.can_go_live = row.app.known_to_go_live().unwrap_or(false);
        }
    }
}

pub fn worker(shared: Arc<Mutex<Shared>>, jobs: Receiver<Job>, ctx: egui::Context, hub: &dyn Actions) {
    let look = || {
        hub.refresh(&shared);
        ctx.request_repaint();
    };
    look();
    loop {
        match jobs.recv_timeout(Duration::from_secs(2)) {
            Ok(job) => {
                if let Err(panic) = catch_unwind(AssertUnwindSafe(|| run(&job, &shared, &ctx, hub))) {
                    broke(&job, &shared, panic.as_ref());
                    ctx.request_repaint();
                }
                // There is no hub any more: looking at the apps again would make its folder anew.
                if job == Job::Uninstall {
                    break;
                }
            }
            // A job looks at the apps itself once it is done.
            Err(RecvTimeoutError::Timeout) => look(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// A fault in the panel or in the hub stopped a job half-way: the window says so, nothing waits
/// for it any more, and the next job runs.
fn broke(job: &Job, shared: &Mutex<Shared>, panic: &(dyn std::any::Any + Send)) {
    let why = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|why| why.to_string())).unwrap_or_default();
    let mut state = lock(shared);
    let said = job.failed(&state.subject(job)).unwrap_or_else(|| tr!("Something went wrong in the hub."));
    state.over(job);
    if let Some(uninstalling) = state.uninstalling.as_mut().filter(|_| *job == Job::Uninstall) {
        // Its window says it.
        let stage = uninstalling.stage.take().unwrap_or(Stage::Apps);
        uninstalling.done.push((stage, String::new(), Err(Undone::Other(why))));
        uninstalling.finished = true;
        return;
    }
    if matches!(job, Job::Diagnose(_)) {
        state.diagnosis = None;
    }
    let failure = Failure::of(job, &said, why);
    state.failed(said, failure);
}

/// What a job came to: the note that says so, if it has one, or why it couldn't be done.
type Outcome = Result<Option<Note>, Wrong>;

/// Does a job, and leaves what it came to for the window: a note, and the window that says why when
/// it couldn't be done, or not all of it.
fn run(job: &Job, shared: &Mutex<Shared>, ctx: &egui::Context, hub: &dyn Actions) {
    let work = Work { shared, ctx, hub };
    let name = lock(shared).subject(job);
    let Some(outcome) = work.carry_out(job, &name) else {
        lock(shared).over(job);
        ctx.request_repaint();
        return;
    };
    hub.refresh(shared);
    let failure = outcome.as_ref().err().map(|wrong| wrong.told(job, &name, || hub.free_port()));
    let mut state = lock(shared);
    // A diagnosis closed and opened again meanwhile wasn't asked for anew, as this wasn't over: the
    // one open now still waits for its answer.
    if matches!(job, Job::Diagnose(id) if state.diagnosis.as_ref().is_some_and(|view| view.id == *id && view.report.is_none())) {
        drop(state);
        return run(job, shared, ctx, hub);
    }
    state.over(job);
    if let Some((said, failure)) = failure {
        state.failed(said, failure);
    } else if let Ok(Some(note)) = outcome {
        state.say(note);
    }
    drop(state);
    ctx.request_repaint();
}

/// What to do with apps just turned on, one or more.
fn start_a_chat(apps: usize) -> String {
    trn!("Start a new chat to use it.", "Start a new chat to use them.", apps)
}

/// A job under way: what the window shows of it, and the window to draw again.
struct Work<'a> {
    shared: &'a Mutex<Shared>,
    ctx: &'a egui::Context,
    hub: &'a dyn Actions,
}

impl Work<'_> {
    /// Does the job; `name` is its app's or its assistant's. None when there is nothing more to say
    /// about it.
    fn carry_out(&self, job: &Job, name: &str) -> Option<Outcome> {
        Some(match job {
            Job::Add(id) | Job::TurnOn(id) => {
                self.on_app(job, name, || self.hub.turn_on(id), || Note::done(tr!("{name} is on.", name = name), start_a_chat(1)))
            }
            Job::TurnOff(id) => self.on_app(job, name, || self.hub.turn_off(id), || Note::done(tr!("{name} is off.", name = name), "")),
            Job::Restart(id) => self.on_app(job, name, || self.hub.restart(id), || Note::done(tr!("{name} restarted.", name = name), "")),
            Job::Remove(id) => self.on_app(job, name, || self.hub.remove(id), || Note::done(tr!("{name} is out of the hub.", name = name), "")),
            Job::CloseLibrary(id) => {
                let done = || Note::done(tr!("{name} released its library.", name = name), tr!("The desktop app can open it now."));
                self.on_app(job, name, || self.hub.close_library(id), done)
            }
            Job::SetPort(id, port) => {
                let done = || Note::done(tr!("{name} is on port {port} now.", name = name, port = port), tr!("Open chats follow it by themselves."));
                self.on_app(job, name, || self.hub.set_port(id, *port), done)
            }
            Job::MoveAndTurnOn(id, port) => {
                let turn_on = || {
                    self.hub.set_port(id, *port)?;
                    self.says(&Job::TurnOn(id.clone()), Some(id), name, None);
                    self.hub.turn_on(id)
                };
                self.on_app(job, name, turn_on, || Note::done(tr!("{name} is on, on port {port}.", name = name, port = port), start_a_chat(1)))
            }
            Job::SetRoots(id, folders, save) => {
                self.on_app(job, name, || self.hub.set_roots(id, folders, save.as_deref()), || files_note(name, folders, save.as_deref()))
            }
            Job::AddCustom { id, options } => self.add_custom(job, id, options, name),
            Job::SetUpNew => self.on_each(job, |id| self.hub.turn_on(id), |n| Note::done(trn!("1 new app is on.", "{n} new apps are on.", n), start_a_chat(n))),
            Job::AllOn => self.on_each(
                job,
                |id| self.hub.turn_on(id),
                |n| match n {
                    0 => Note::plain(tr!("There is no app to turn on yet."), tr!("Add one first.")),
                    n => Note::done(trn!("1 app is on.", "{n} apps are on.", n), start_a_chat(n)),
                },
            ),
            Job::AllOff => self.on_each(
                job,
                |id| self.hub.turn_off(id),
                |n| match n {
                    0 => Note::plain(tr!("No app was on."), ""),
                    n => Note::done(trn!("1 app is off.", "{n} apps are off.", n), ""),
                },
            ),
            Job::CheckAll => Ok(Some(self.check_all(job))),
            Job::UpdateCatalog => {
                self.says(job, None, name, None);
                let updated = self.hub.update_catalog();
                updated.map(|n| Some(Note::done(tr!("The list of apps is up to date."), trn!("It has 1 app.", "It has {n} apps.", n)))).map_err(Wrong::One)
            }
            Job::LookAgain => Ok(Some(self.look_again(job))),
            Job::SetAppFolders(folders) => self.look_in(job, folders),
            Job::SetClient(id, true) => self.fill_client(job, id, name),
            Job::SetClient(id, false) => {
                self.says(job, None, name, None);
                let off = self.hub.disable_client(id);
                off.map(|()| Some(Note::done(tr!("{client} no longer has your apps.", client = name), ""))).map_err(Wrong::One)
            }
            Job::SetLanguage(code) => self.hub.set_language(code).map(|()| None).map_err(Wrong::One),
            Job::OpenLanguageFolder => self.hub.open_language_folder().map(|()| None).map_err(Wrong::System),
            Job::SetTheme(theme) => self.hub.set_theme(*theme).map(|()| None).map_err(Wrong::One),
            // These have a window of their own, which says it all.
            Job::Diagnose(id) => {
                self.diagnose(job, id, name);
                Ok(None)
            }
            Job::PlanUninstall => {
                let removal = self.hub.removal();
                lock(self.shared).removal = Some(removal);
                return None;
            }
            Job::Uninstall => {
                self.uninstall(job);
                return None;
            }
        })
    }

    /// An app's name, as the panel shows it.
    fn name(&self, id: &str) -> String {
        lock(self.shared).name(id)
    }

    /// Says what is going on: in the status line, and next to a turning mark in the row of the app
    /// it is about.
    fn says(&self, job: &Job, app: Option<&str>, name: &str, step: Option<(usize, usize)>) {
        let Some(Doing { status, row }) = job.doing(name) else { return };
        let mut shared = lock(self.shared);
        // What a check found about it may not be so any more.
        if let Some(app) = app {
            shared.checks.remove(app);
        }
        shared.busy = Some(Busy { text: status, doing: row, app: app.map(str::to_string), step });
        drop(shared);
        self.ctx.request_repaint();
    }

    /// A job on the one app it is about.
    fn on_app(&self, job: &Job, name: &str, act: impl FnOnce() -> Result<(), ActionError>, done: impl FnOnce() -> Note) -> Outcome {
        self.says(job, job.about(), name, None);
        act().map(|()| Some(done())).map_err(Wrong::One)
    }

    /// A job on several apps, one after the other, saying what it does with each; fails with what
    /// went wrong, app by app.
    fn on_each(&self, job: &Job, act: impl Fn(&str) -> Result<(), ActionError>, done: impl FnOnce(usize) -> Note) -> Outcome {
        let ids = self.ids(job);
        let mut errors = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            let name = self.name(id);
            self.says(job, Some(id), &name, step(index, ids.len()));
            if let Err(error) = act(id) {
                errors.push((name, error));
            }
        }
        if errors.is_empty() {
            Ok(Some(done(ids.len())))
        } else {
            Err(Wrong::Each(errors))
        }
    }

    /// The apps a job on every app acts on.
    fn ids(&self, job: &Job) -> Vec<String> {
        lock(self.shared).rows.iter().filter(|row| job.takes(row)).map(|row| row.app.id.clone()).collect()
    }

    fn add_custom(&self, job: &Job, id: &str, options: &AddOptions, name: &str) -> Outcome {
        self.says(job, None, name, None);
        let app = self.hub.add(id, options.clone())?;
        self.hub.turn_on(&app.id).map_err(|error| Wrong::Added { id: app.id.clone(), error })?;
        Ok(Some(Note::done(tr!("{name} is on, on port {port}.", name = app.name, port = app.port), start_a_chat(1))))
    }

    /// A round trip through every app that is on, each answer kept for its card.
    fn check_all(&self, job: &Job) -> Note {
        let ids = self.ids(job);
        let mut failing = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            self.says(job, Some(id), &self.name(id), step(index, ids.len()));
            let started = Instant::now();
            let result = match self.hub.check(id) {
                Ok(ok) => {
                    let short = tr!("{tools} tools, {ms} ms", tools = ok.tools, ms = ok.millis);
                    let text = tr!("{tools} tools in {ms} ms", tools = ok.tools, ms = ok.millis);
                    CheckResult { ok: true, short, text, at: Instant::now() }
                }
                Err(error) => {
                    failing.push(id.clone());
                    CheckResult { ok: false, short: words::check_in_short(&error, started.elapsed()), text: words::problems(&error), at: Instant::now() }
                }
            };
            lock(self.shared).checks.insert(id.clone(), result);
        }
        let see = tr!("See what's wrong");
        match (ids.len(), failing.as_slice()) {
            (0, _) => Note::plain(tr!("No app is on."), tr!("Turn one on first.")),
            (n, []) => Note::done(trn!("The app that is on answers.", "All {n} apps that are on answer.", n), ""),
            (_, [one]) => Note::problem(tr!("{name} doesn't answer.", name = self.name(one)), &see, Link::Diagnose(one.clone())),
            (_, [first, ..]) => {
                let apps = names(&failing.iter().map(|id| self.name(id)).collect::<Vec<_>>());
                Note::problem(tr!("{apps} don't answer.", apps = apps), &see, Link::Diagnose(first.clone()))
            }
        }
    }

    fn look_again(&self, job: &Job) -> Note {
        self.says(job, None, "", None);
        // The launcher's newest list first, in case an app joined it; offline, the one there is.
        let _ = self.hub.update_catalog();
        self.hub.refresh(self.shared);
        let found = lock(self.shared).rows.iter().filter(|row| model::present(row)).count();
        match found {
            0 => Note::plain(tr!("No ArtCraft app found yet."), tr!("Install one with the ArtCraft launcher, then look again.")),
            n => Note::done(tr!("Found {apps}.", apps = apps(n)), ""),
        }
    }

    fn look_in(&self, job: &Job, folders: &[String]) -> Outcome {
        self.says(job, None, "", None);
        let found = self.hub.set_app_folders(folders)?;
        Ok(Some(match found.as_slice() {
            _ if folders.is_empty() => Note::done(tr!("The hub looks for apps where they are installed."), ""),
            [] => Note::plain(
                tr!("No ArtCraft app is in these folders yet."),
                tr!("Choose the folder your apps are in: for portable apps, the one you chose in the ArtCraft launcher."),
            ),
            found => Note::done(tr!("Found {apps} there.", apps = names(found)), ""),
        }))
    }

    /// Adds the apps that are on to an assistant.
    fn fill_client(&self, job: &Job, id: &'static str, client: &str) -> Outcome {
        self.says(job, None, client, None);
        let apps = self.hub.enable_client(id)?;
        let restart = clients::get(id).is_some_and(|client| client.needs_restart);
        if apps == 0 {
            return Ok(Some(Note::done(tr!("{client} is on.", client = client), tr!("Turn an app on to add it there."))));
        }
        let next = if restart {
            trn!("Restart {client} to load it.", "Restart {client} to load them.", apps, client = client)
        } else {
            trn!("Start a new chat in {client} to use it.", "Start a new chat in {client} to use them.", apps, client = client)
        };
        Ok(Some(Note::done(trn!("{client} has your app now.", "{client} has your {n} apps now.", apps, client = client), next)))
    }

    /// Runs an app's checks into its window, unless it was closed before its turn came: there is
    /// nothing to check for then.
    fn diagnose(&self, job: &Job, id: &str, name: &str) {
        {
            let mut state = lock(self.shared);
            // Opened before the apps were loaded, the window had only the app's id.
            let on = state.rows.iter().any(|row| row.app.id == id && row.state.is_on());
            let Some(view) = state.diagnosis.as_mut().filter(|view| view.id == id) else { return };
            (view.name, view.on) = (name.to_string(), on);
        }
        self.says(job, Some(id), name, None);
        let found = self.hub.diagnose(id, &mut |checks| {
            if let Some(view) = lock(self.shared).diagnosis.as_mut().filter(|view| view.id == id) {
                view.checks = checks.to_vec();
            }
            self.ctx.request_repaint();
        });
        if let Some(view) = lock(self.shared).diagnosis.as_mut().filter(|view| view.id == id) {
            (view.checks, view.report) = (found.checks, Some(found.report));
        }
    }

    /// Uninstalls the hub, saying in its window how far along it is. Nothing is looked for after it:
    /// there is no hub any more.
    fn uninstall(&self, job: &Job) {
        self.says(job, None, "", None);
        let (done, left_over) = self.hub.uninstall(&mut |stage| {
            if let Some(uninstalling) = lock(self.shared).uninstalling.as_mut() {
                uninstalling.stage = Some(stage);
            }
            self.ctx.request_repaint();
        });
        let mut state = lock(self.shared);
        if let Some(uninstalling) = state.uninstalling.as_mut() {
            (uninstalling.done, uninstalling.left_over, uninstalling.stage, uninstalling.finished) = (done, left_over, None, true);
        }
        drop(state);
        self.ctx.request_repaint();
    }
}

/// Which of several apps this is, when there are several.
fn step(index: usize, of: usize) -> Option<(usize, usize)> {
    (of > 1).then_some((index + 1, of))
}

/// What the files an app may use are now.
fn files_note(name: &str, folders: &[String], save: Option<&str>) -> Note {
    let only = names(folders);
    let text = match (folders.len(), save) {
        (0, None) => tr!("{name} may use any file you can open.", name = name),
        (0, Some(save)) => tr!("{name} may use any file you can open, and saves into {folder}.", name = name, folder = save),
        (2.., Some(save)) => tr!("{name} may use only {folders}, and saves into {folder}.", name = name, folders = only, folder = save),
        _ => tr!("{name} may use only {folders}.", name = name, folders = only),
    };
    Note::done(text, "")
}

/// Names kept as they are, in a sentence.
fn names(names: &[String]) -> String {
    and_list(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{Removed, ThisHub};
    use crate::demo::{self, Scene};
    use crate::model::Badge;
    use crate::shared::{DiagnosisView, Removal, Tone};
    use crate::testing::Folder;
    use crafthub::clients::ClientError;
    use crafthub::config::{Config, PortOwner, Theme};
    use crafthub::control::{CheckError, CheckOk, Stranger};
    use crafthub::doctor::{Check, Diagnosis};
    use crafthub::paths;
    use crafthub::uninstall::LeftOver;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;

    /// Runs `check` in a test program of its own on a hub of its own, where no AI client is enabled:
    /// this computer's hub, apps, AI clients and servers are left alone.
    fn in_a_scratch_hub(test: &str, check: impl FnOnce()) {
        let path = format!("worker::tests::{test}");
        if crate::ui_tests::running_alone(&path) {
            check();
            return;
        }
        let scratch = Folder::new(test);
        std::fs::create_dir(scratch.join("hub")).unwrap();
        std::fs::write(scratch.join("hub").join("config.toml"), "clients = []\n").unwrap();
        crate::ui_tests::alone_in(&path, Some(&scratch), || {});
    }

    #[allow(clippy::permissions_set_readonly_false)]
    fn read_only(file: &Path, on: bool) {
        let mut permissions = std::fs::metadata(file).unwrap().permissions();
        permissions.set_readonly(on);
        std::fs::set_permissions(file, permissions).unwrap();
    }

    /// A hub that touches nothing: it writes down what it is asked for, and does it, fails at it or
    /// breaks as the test says.
    #[derive(Default)]
    struct PretendHub {
        asked: Mutex<Vec<String>>,
        /// What goes wrong with these.
        fails: Vec<(String, ActionError)>,
        breaks: Vec<&'static str>,
        /// A diagnosis whose window opens again while the apps are looked at after it.
        reopened: Mutex<Option<DiagnosisView>>,
    }

    impl PretendHub {
        /// One where this goes wrong so.
        fn with(what: &str, error: impl Into<ActionError>) -> PretendHub {
            PretendHub { fails: vec![(what.to_string(), error.into())], ..PretendHub::default() }
        }

        /// One that fails at this.
        fn failing(what: &str) -> PretendHub {
            PretendHub::with(what, CheckError::Failed(format!("{what} failed")))
        }

        fn does(&self, what: String) -> Result<(), ActionError> {
            lock(&self.asked).push(what.clone());
            assert!(!self.breaks.contains(&what.as_str()), "a fault in {what}");
            self.fails.iter().find(|(fails, _)| *fails == what).map_or(Ok(()), |(_, error)| Err(error.clone()))
        }

        /// What it was asked for so far.
        fn asked(&self) -> Vec<String> {
            std::mem::take(&mut lock(&self.asked))
        }
    }

    impl Actions for PretendHub {
        fn refresh(&self, shared: &Mutex<Shared>) {
            let _ = self.does("refresh".into());
            if lock(&self.asked).iter().any(|asked| asked.starts_with("diagnose")) {
                if let Some(view) = lock(&self.reopened).take() {
                    lock(shared).diagnosis = Some(view);
                }
            }
        }
        fn turn_on(&self, id: &str) -> Result<(), ActionError> {
            self.does(format!("turn on {id}"))
        }
        fn turn_off(&self, id: &str) -> Result<(), ActionError> {
            self.does(format!("turn off {id}"))
        }
        fn restart(&self, id: &str) -> Result<(), ActionError> {
            self.does(format!("restart {id}"))
        }
        fn remove(&self, id: &str) -> Result<(), ActionError> {
            self.does(format!("remove {id}"))
        }
        fn close_library(&self, id: &str) -> Result<(), ActionError> {
            self.does(format!("close library {id}"))
        }
        fn set_port(&self, id: &str, port: u16) -> Result<(), ActionError> {
            self.does(format!("port {id} {port}"))
        }
        fn free_port(&self) -> u16 {
            7811
        }
        fn set_roots(&self, id: &str, folders: &[String], save: Option<&str>) -> Result<(), ActionError> {
            self.does(format!("roots {id} {folders:?} {save:?}"))
        }
        fn add(&self, id: &str, options: AddOptions) -> Result<App, ActionError> {
            self.does(format!("add {id}"))?;
            let mut app = demo::shared(Scene::Main).rows.remove(0).app;
            (app.id, app.name, app.port) = (id.to_string(), options.name.unwrap_or_default(), 7850);
            Ok(app)
        }
        fn check(&self, id: &str) -> Result<CheckOk, ActionError> {
            self.does(format!("check {id}"))?;
            Ok(CheckOk { tools: 24, names: Vec::new(), millis: 180, server: String::new() })
        }
        fn enable_client(&self, id: &str) -> Result<usize, ActionError> {
            self.does(format!("enable {id}")).map(|()| 3)
        }
        fn disable_client(&self, id: &str) -> Result<(), ActionError> {
            self.does(format!("disable {id}"))
        }
        fn update_catalog(&self) -> Result<usize, ActionError> {
            self.does("update catalog".into()).map(|()| 20)
        }
        fn set_app_folders(&self, folders: &[String]) -> Result<Vec<String>, ActionError> {
            self.does(format!("folders {folders:?}")).map(|()| vec!["PhotoCraft".into(), "FigCraft".into()])
        }
        fn set_language(&self, code: &str) -> Result<(), ActionError> {
            self.does(format!("language {code}"))
        }
        fn set_theme(&self, theme: Option<Theme>) -> Result<(), ActionError> {
            self.does(format!("theme {theme:?}"))
        }
        fn diagnose(&self, id: &str, _: &mut dyn FnMut(&[Check])) -> Diagnosis {
            let _ = self.does(format!("diagnose {id}"));
            Diagnosis { checks: Vec::new(), report: format!("the report of {id}") }
        }
        fn open_language_folder(&self) -> Result<(), String> {
            Ok(self.does("open languages".into())?)
        }
        fn removal(&self) -> Removal {
            let _ = self.does("removal".into());
            demo::shared(Scene::UninstallConfirm).removal.unwrap()
        }
        fn uninstall(&self, progress: &mut dyn FnMut(Stage)) -> (Vec<Removed>, Vec<LeftOver>) {
            progress(Stage::Programs);
            let _ = self.does("uninstall".into());
            (Vec::new(), Vec::new())
        }
    }

    /// What uninstalling would do is found out for its window alone: nothing else waits, and there is
    /// nothing to say about it.
    #[test]
    fn the_window_that_asks_before_uninstalling_gets_its_plan() {
        let hub = PretendHub::default();
        let mut shared = demo::shared(Scene::Main);
        (shared.removal, shared.note) = (None, None);
        let shared = worked(&hub, shared, &[Job::PlanUninstall]);
        assert_eq!(hub.asked(), ["refresh", "removal"]);
        assert_eq!(shared.removal.map(|removal| removal.summary.apps), Some(4));
        assert!(shared.note.is_none() && shared.busy.is_none() && shared.failure.is_none());
    }

    /// The worker at these jobs, asked for one after the other, until there are no more.
    fn worked(hub: &PretendHub, shared: Shared, jobs: &[Job]) -> Shared {
        let shared = Arc::new(Mutex::new(shared));
        let (send, queue) = mpsc::channel();
        for job in jobs {
            lock(&shared).ask(job.clone());
            send.send(job.clone()).unwrap();
        }
        drop(send);
        worker(shared.clone(), queue, egui::Context::default(), hub);
        let mut now = lock(&shared);
        std::mem::take(&mut *now)
    }

    /// An app's diagnosis as its window opens, with nothing checked yet.
    fn to_diagnose(id: &str) -> DiagnosisView {
        DiagnosisView { id: id.into(), name: id.into(), on: false, planned: Vec::new(), checks: Vec::new(), report: None }
    }

    /// Runs `job` as the panel's worker does, on `shared`.
    fn done(job: Job, shared: &Mutex<Shared>) {
        run(&job, shared, &egui::Context::default(), &ThisHub);
    }

    /// A scene's apps, under ids no catalog has: the jobs fail on them as on an app the hub doesn't
    /// know, and never reach a real app installed on this computer.
    fn made_up(scene: Scene) -> Shared {
        let mut shared = demo::shared(scene);
        for (index, row) in shared.rows.iter_mut().enumerate() {
            row.app.id = format!("testcraft-{index}");
        }
        shared
    }

    fn note(shared: &Mutex<Shared>) -> (Tone, String, String) {
        let state = lock(shared);
        let note = state.note.as_ref().expect("a note");
        (note.tone, note.text.clone(), note.next.clone())
    }

    /// An assistant's settings broken by hand: the panel shows the apps all the same, and which file
    /// to look at.
    #[test]
    fn settings_that_cant_be_read_are_said_and_the_apps_are_shown() {
        in_a_scratch_hub("settings_that_cant_be_read_are_said_and_the_apps_are_shown", || {
            let home = paths::hub_home();
            std::fs::write(home.join("config.toml"), "clients = [\"claude-code\"]\n").unwrap();
            let claude = paths::home_dir().join(".claude");
            std::fs::create_dir_all(&claude).unwrap();
            let settings = claude.join(".claude.json");
            let unread = |shared: &Mutex<Shared>| {
                refresh(shared);
                let shared = lock(shared);
                shared.loaded.then(|| shared.clients.iter().filter(|client| client.unread.is_some()).map(|client| client.id).collect::<Vec<_>>())
            };
            std::fs::write(&settings, "{").unwrap();
            let shared = Mutex::new(Shared::default());
            // At first it may be the assistant writing them.
            assert_eq!((unread(&shared), unread(&shared)), (None, None));
            assert_eq!(unread(&shared), Some(vec!["claude-code"]));
            let said = {
                let shared = lock(&shared);
                assert!(!shared.rows.is_empty(), "the apps show");
                model::in_words(&model::overview(&shared.rows, &shared.clients))
            };
            assert!(said.contains("The settings of Claude Code can't be read: look at ") && said.contains(".claude.json"), "{said}");
            std::fs::write(&settings, "{}").unwrap();
            assert_eq!(unread(&shared), Some(vec![]), "mended, it is a problem no more");
            // Broken again while the panel is open.
            std::fs::write(&settings, "{ \"mcpServers\": {},, }").unwrap();
            assert_eq!((unread(&shared), unread(&shared), unread(&shared)), (Some(vec![]), Some(vec![]), Some(vec!["claude-code"])));
        });
    }

    #[test]
    fn each_job_does_its_work_and_says_what_it_came_to() {
        let folder = || "D:\\Photos".to_string();
        let named = |name: &str| AddOptions { name: Some(name.into()), ..Default::default() };
        let id = || "photocraft".to_string();
        let cases = [
            (Job::Add(id()), "turn on photocraft", "PhotoCraft is on.", "Start a new chat to use it.", "PhotoCraft couldn't turn on"),
            (Job::TurnOff(id()), "turn off photocraft", "PhotoCraft is off.", "", "PhotoCraft couldn't turn off"),
            (Job::Restart(id()), "restart photocraft", "PhotoCraft restarted.", "", "PhotoCraft couldn't restart"),
            (Job::Remove(id()), "remove photocraft", "PhotoCraft is out of the hub.", "", "PhotoCraft couldn't be removed"),
            (
                Job::CloseLibrary(id()),
                "close library photocraft",
                "PhotoCraft released its library.",
                "The desktop app can open it now.",
                "PhotoCraft couldn't release its library",
            ),
            (
                Job::SetPort(id(), 7900),
                "port photocraft 7900",
                "PhotoCraft is on port 7900 now.",
                "Open chats follow it by themselves.",
                "PhotoCraft couldn't move to port 7900",
            ),
            (
                Job::SetRoots(id(), vec![folder()], None),
                r#"roots photocraft ["D:\\Photos"] None"#,
                "PhotoCraft may use only D:\\Photos.",
                "",
                "The files PhotoCraft may use couldn't be changed",
            ),
            (
                Job::AddCustom { id: "fork".into(), options: named("My Fork") },
                "add fork",
                "My Fork is on, on port 7850.",
                "Start a new chat to use it.",
                "My Fork couldn't be added",
            ),
            (
                Job::SetClient("codex", true),
                "enable codex",
                "Codex has your 3 apps now.",
                "Restart Codex to load them.",
                "Your apps couldn't be added to Codex",
            ),
            (Job::SetClient("codex", false), "disable codex", "Codex no longer has your apps.", "", "Your apps couldn't be taken out of Codex"),
            (Job::UpdateCatalog, "update catalog", "The list of apps is up to date.", "It has 20 apps.", "The list of apps couldn't be fetched"),
            (Job::SetAppFolders(vec![folder()]), r#"folders ["D:\\Photos"]"#, "Found PhotoCraft and FigCraft there.", "", "The folders couldn't be kept"),
        ];
        for (job, asks, text, next, failed) in cases {
            let hub = PretendHub::default();
            let shared = worked(&hub, demo::shared(Scene::Main), std::slice::from_ref(&job));
            assert_eq!(hub.asked().get(1).map(String::as_str), Some(asks), "{job:?}");
            let note = shared.note.expect("a note");
            assert_eq!((note.tone, note.text.as_str(), note.next.as_str()), (Tone::Done, text, next), "{job:?}");
            assert!(shared.failure.is_none() && shared.busy.is_none() && shared.asked.is_empty(), "{job:?}");

            let hub = PretendHub::failing(asks);
            let shared = worked(&hub, demo::shared(Scene::Main), std::slice::from_ref(&job));
            let failure = shared.failure.expect("the window");
            assert_eq!((failure.title.as_str(), failure.text.as_str()), (failed, format!("{asks} failed").as_str()), "{job:?}");
            assert!(failure.badge() == Badge::Problem && failure.fix.is_none() && failure.app.as_deref() == job.about(), "{job:?}");
            assert!(shared.note.is_some_and(|note| note.tone == Tone::Problem) && shared.busy.is_none(), "{job:?}");
        }
    }

    /// Opening it is asked of the system, so what the system says is shown.
    #[test]
    fn a_languages_folder_that_cant_be_opened_says_why() {
        let shared = worked(&PretendHub::failing("open languages"), demo::shared(Scene::Main), &[Job::OpenLanguageFolder]);
        let failure = shared.failure.expect("the window");
        assert_eq!((failure.title.as_str(), failure.text.as_str()), ("The folder for the languages couldn't be opened", "open languages failed"));
        assert!(failure.badge() == Badge::Problem && failure.fix.is_none() && failure.app.is_none());
    }

    #[test]
    fn a_job_on_every_app_goes_on_when_one_fails() {
        let on = |shared: &Shared| -> Vec<String> { shared.rows.iter().filter(|row| row.state.is_on()).map(|row| row.app.id.clone()).collect() };
        let shared = demo::shared(Scene::Main);
        let ids = on(&shared);
        let hub = PretendHub::failing("turn off figcraft");
        let shared = worked(&hub, shared, &[Job::AllOff]);
        let asked: Vec<String> = hub.asked().into_iter().filter(|what| what != "refresh").collect();
        assert_eq!(asked, ids.iter().map(|id| format!("turn off {id}")).collect::<Vec<_>>());
        let failure = shared.failure.expect("the window");
        assert_eq!((failure.title.as_str(), failure.text.as_str()), ("Not every app could turn off", "FigCraft: turn off figcraft failed"));

        // The port first, then on; when the port can't be changed, it isn't turned on elsewhere.
        let hub = PretendHub::default();
        let shared = worked(&hub, demo::shared(Scene::Main), &[Job::MoveAndTurnOn("photocraft".into(), 7900)]);
        assert_eq!(hub.asked(), ["refresh", "port photocraft 7900", "turn on photocraft", "refresh"]);
        assert_eq!(shared.note.expect("a note").text, "PhotoCraft is on, on port 7900.");
    }

    /// A job that did its work but for one assistant isn't said to have failed: the app is on, and the
    /// window says which assistant doesn't have it, and why.
    #[test]
    fn a_job_done_in_part_says_what_is_left() {
        let app = || "photocraft".to_string();
        let unread = || ClientError::NotRead { file: "config.toml".into(), why: "access denied".to_string() };
        let codex = || vec![Problem::Clients(vec![("Codex", unread())])];
        let not_ready = || vec![Problem::EngineFailed { app: "PhotoCraft".to_string(), why: "no licence".to_string() }];
        let asked = || vec![Problem::Client(unread())];
        let on = || Done::TurnedOn { app: "PhotoCraft".to_string() };
        let (codex_says, engine_says) =
            ("Codex: config.toml can't be read: access denied", "The server is up, but the PhotoCraft engine does not start: no licence");
        let cases = [
            (Job::TurnOn(app()), "turn on photocraft", on(), codex(), "PhotoCraft is on, but could not be registered everywhere", codex_says),
            (Job::TurnOff(app()), "turn off photocraft", Done::TurnedOff, codex(), "PhotoCraft is off, but some assistants may still have it", codex_says),
            (
                Job::Remove(app()),
                "remove photocraft",
                Done::Removed { id: app(), stopped: true },
                codex(),
                "PhotoCraft is out of the hub, but some assistants may still have it",
                codex_says,
            ),
            (Job::SetPort(app(), 7900), "port photocraft 7900", Done::Changed, not_ready(), "The change is kept, but PhotoCraft couldn't restart", engine_says),
            (
                Job::SetClient("codex", true),
                "enable codex",
                Done::ClientOn,
                asked(),
                "Codex is on, but your apps couldn't be added to it",
                "config.toml can't be read: access denied",
            ),
            (
                Job::SetClient("codex", false),
                "disable codex",
                Done::ClientOff { stopped: true },
                asked(),
                "Codex is off, but it may still have your apps",
                "config.toml can't be read: access denied",
            ),
        ];
        for (job, asks, done, problems, title, text) in cases {
            let gone = matches!(done, Done::Removed { .. });
            let hub = PretendHub::with(asks, ActionError { done: Some(done), problems });
            let shared = worked(&hub, demo::shared(Scene::Main), std::slice::from_ref(&job));
            let failure = shared.failure.expect("the window");
            assert_eq!((failure.title.as_str(), failure.text.as_str(), failure.badge()), (title, text, Badge::Notice), "{job:?}");
            assert_eq!(failure.app.as_deref(), job.about().filter(|_| !gone), "{job:?}: what is out of the hub has no diagnosis");
            let note = shared.note.expect("a note");
            assert_eq!(note.text, format!("{title}."), "{job:?}");
            assert!(matches!(note.link, Some((_, Link::Error))), "{job:?}: it leads to the window");
        }

        // Every app is off, and the same assistant couldn't be changed for any of them.
        let shared = demo::shared(Scene::Main);
        let on: Vec<(String, String)> = shared.rows.iter().filter(|row| row.state.is_on()).map(|row| (row.app.id.clone(), row.app.name.clone())).collect();
        let in_part = || ActionError { done: Some(Done::TurnedOff), problems: codex() };
        let all: Vec<(String, ActionError)> = on.iter().map(|(id, _)| (format!("turn off {id}"), in_part())).collect();
        let hub = PretendHub { fails: all.clone(), ..Default::default() };
        let failure = worked(&hub, shared, &[Job::AllOff]).failure.expect("the window");
        assert_eq!((failure.title.as_str(), failure.in_part), ("Your apps are off, but some assistants may still have them", true));
        let each: Vec<String> = on.iter().map(|(_, name)| format!("{name} is off, but some assistants may still have it.\n{codex_says}")).collect();
        assert_eq!(failure.text, each.join("\n\n"));
        // One of them is still on: that is what the title says.
        let mut one_on = all;
        one_on[0].1 = CheckError::Failed("it broke".to_string()).into();
        let failure = worked(&PretendHub { fails: one_on, ..Default::default() }, demo::shared(Scene::Main), &[Job::AllOff]).failure.expect("the window");
        assert_eq!((failure.title.as_str(), failure.in_part), ("Not every app could turn off", false));
        assert!(failure.text.starts_with(&format!("{}: it broke\n\n", on[0].1)), "{}", failure.text);
    }

    /// A custom app that was added and only couldn't start is in the hub: it is said so, by the name
    /// typed for it, and what puts it right is a click away.
    #[test]
    fn a_custom_app_that_was_added_but_couldnt_start_says_so() {
        let job = Job::AddCustom { id: "fork".into(), options: AddOptions { name: Some("My Fork".into()), ..Default::default() } };
        let failure = |problem: Problem| {
            let shared = worked(&PretendHub::with("turn on fork", problem), demo::shared(Scene::Main), std::slice::from_ref(&job));
            assert_eq!(shared.note.expect("a note").text, "My Fork is added, but couldn't turn on.");
            let failure = shared.failure.expect("the window");
            assert_eq!((failure.title.as_str(), failure.in_part), ("My Fork is added, but couldn't turn on", true));
            assert_eq!(failure.app.as_deref(), Some("fork"), "it has a diagnosis");
            (failure.text, failure.fix)
        };
        let (text, fix) = failure(Problem::NoServer(StartError::Ended { why: Some("no tool".into()), log: "fork.log".into() }));
        assert_eq!((text.as_str(), fix), ("the server ended as it started: no tool (log: fork.log)", None));
        let (text, fix) = failure(Problem::Port(PortConflict::Used { port: 7850, by: Stranger::Program }));
        assert_eq!(text, "Port 7850 is already used by another program, so its server can't start there. Port 7811 is free.");
        assert_eq!(fix, Some(("Use port 7811 and turn on".to_string(), 7811)));
    }

    /// A free port is offered to an app whose own something else has, not to one the system keeps for
    /// itself, and only when the app was to be turned on.
    #[test]
    fn a_free_port_is_offered_when_something_else_has_the_apps() {
        let turned_on = |conflict: PortConflict, job: Job| {
            let error = ActionError::from(conflict);
            Wrong::One(error).told(&job, "PhotoCraft", || 7811).1
        };
        let turn_on = || Job::TurnOn("photocraft".into());
        let taken = [
            (
                PortConflict::Given { port: 7801, to: PortOwner::Desktop("figcraft".into()) },
                "Port 7801 is already given to the desktop app of figcraft-live (its control port)",
            ),
            (PortConflict::Used { port: 7801, by: Stranger::App("wordcraft".into()) }, "Port 7801 is already used by the hub server of wordcraft"),
        ];
        for (conflict, why) in taken {
            let failure = turned_on(conflict.clone(), turn_on());
            assert_eq!(failure.text, format!("{why}, so its server can't start there. Port 7811 is free."));
            assert_eq!(failure.fix, Some(("Use port 7811 and turn on".to_string(), 7811)));
            let moved = turned_on(conflict, Job::SetPort("photocraft".into(), 7801));
            assert_eq!((moved.text, moved.fix), (format!("{why}."), None), "it was only to change its port");
        }
        // Also when it was free until the server started.
        let late = StartError::PortUsed { port: 7801, by: Stranger::Program };
        let late = Wrong::One(Problem::NoServer(late).into()).told(&turn_on(), "PhotoCraft", || 7811).1;
        assert_eq!(late.text, "Port 7801 is already used by another program, so its server can't start there. Port 7811 is free.");
        assert_eq!(late.fix, Some(("Use port 7811 and turn on".to_string(), 7811)));
        let kept = turned_on(PortConflict::Reserved(80), turn_on());
        assert_eq!((kept.text.as_str(), kept.fix), ("Port 80 is reserved by the system: use 1024 or higher.", None));
    }

    /// A refresh asks every app's server how it is, which a silent port makes slow: a job is
    /// followed by one, and the next job doesn't wait for another.
    #[test]
    fn the_apps_are_looked_at_once_after_each_job() {
        let hub = PretendHub::default();
        worked(&hub, demo::shared(Scene::Main), &[Job::Restart("photocraft".into()), Job::Restart("figcraft".into())]);
        assert_eq!(hub.asked(), ["refresh", "restart photocraft", "refresh", "restart figcraft", "refresh"]);
    }

    /// What was found out about an app isn't so any more once something is done to it.
    #[test]
    fn a_job_on_an_app_forgets_its_last_check() {
        let checked = || {
            let mut shared = demo::shared(Scene::Main);
            for id in ["photocraft", "figcraft"] {
                let check = CheckResult { ok: false, short: "no answer in 30 s".into(), text: String::new(), at: Instant::now() };
                shared.checks.insert(id.into(), check);
            }
            shared
        };
        let left = |shared: &Shared| shared.checks.keys().cloned().collect::<Vec<_>>();
        assert_eq!(left(&worked(&PretendHub::default(), checked(), &[Job::Restart("photocraft".into())])), ["figcraft"]);
        assert!(left(&worked(&PretendHub::default(), checked(), &[Job::AllOff])).is_empty());
    }

    #[test]
    fn a_fault_in_a_job_is_said_and_the_next_one_runs() {
        let hub = PretendHub { breaks: vec!["restart photocraft", "diagnose photocraft"], ..Default::default() };
        let broken = Job::Restart("photocraft".into());
        let shared = worked(&hub, demo::shared(Scene::Main), std::slice::from_ref(&broken));
        assert!(shared.busy.is_none() && shared.asked.is_empty(), "nothing waits for it");
        let failure = shared.failure.expect("the window");
        assert_eq!((failure.title.as_str(), failure.text.as_str()), ("PhotoCraft couldn't restart", "a fault in restart photocraft"));
        let shared = worked(&hub, demo::shared(Scene::Main), &[broken, Job::Restart("figcraft".into())]);
        assert_eq!(shared.note.expect("a note").text, "FigCraft restarted.");

        // A diagnosis isn't left checking for ever.
        let mut shared = demo::shared(Scene::Main);
        shared.diagnosis = Some(to_diagnose("photocraft"));
        let shared = worked(&hub, shared, &[Job::Diagnose("photocraft".into())]);
        assert!(shared.diagnosis.is_none());
        assert_eq!(shared.failure.expect("the window").title, "Something went wrong in the hub");
    }

    /// Once the hub is uninstalled, the worker leaves it: looking at the apps would make its folder
    /// again. And its window doesn't say it is under way for ever, whatever happens.
    #[test]
    fn nothing_is_looked_at_after_uninstalling() {
        let uninstalling = || {
            let mut shared = demo::shared(Scene::UninstallWorking);
            shared.busy = None;
            shared
        };
        let jobs = [Job::Uninstall, Job::Restart("photocraft".into())];
        let hub = PretendHub::default();
        let shared = worked(&hub, uninstalling(), &jobs);
        assert_eq!(hub.asked(), ["refresh", "uninstall"]);
        assert!(shared.uninstalling.is_some_and(|it| it.finished && it.done.is_empty()));
        let hub = PretendHub { breaks: vec!["uninstall"], ..Default::default() };
        let left = worked(&hub, uninstalling(), &jobs).uninstalling.expect("its window");
        assert!(left.finished && left.stage.is_none());
        assert_eq!(left.done, [(Stage::Programs, String::new(), Err(Undone::Other("a fault in uninstall".to_string())))]);
    }

    #[test]
    fn a_failed_action_opens_the_window_that_says_why() {
        in_a_scratch_hub("a_failed_action_opens_the_window_that_says_why", || {
            let shared = Mutex::new(Shared::default());
            done(Job::TurnOn("testcraft".into()), &shared);
            let state = lock(&shared);
            assert!(state.busy.is_none(), "the row stops waiting");
            let note = state.note.as_ref().expect("a note");
            assert!(note.tone == Tone::Problem && note.text == "testcraft couldn't turn on.", "{}", note.text);
            assert!(matches!(note.link, Some((_, Link::Error))), "the note leads to the window");
            let failure = state.failure.as_ref().expect("the window");
            assert_eq!(failure.title, "testcraft couldn't turn on");
            assert_eq!(failure.app.as_deref(), Some("testcraft"));
            assert!(failure.text.contains("testcraft"), "{}", failure.text);
            assert!(failure.fix.is_none(), "no port to offer for an app the hub doesn't know");
            assert_eq!(state.last_failure.as_ref().map(|last| last.title.as_str()), Some("testcraft couldn't turn on"));
            drop(state);

            done(Job::SetPort("testcraft".into(), 17999), &shared);
            let title = lock(&shared).failure.as_ref().map(|failure| failure.title.clone());
            assert_eq!(title.as_deref(), Some("testcraft couldn't move to port 17999"));
        });
    }

    /// An app that Cursor has from the hub, and Codex, off, with this in its settings file. The file.
    fn a_fork_in_cursor_and_in_codex(this: &str) -> PathBuf {
        let file = |client: &str| {
            let file = clients::get(client).expect("a client the hub knows").settings_file();
            assert!(file.starts_with(paths::home_dir()), "{}", file.display());
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            file
        };
        let (cursor, codex) = (file("cursor"), file("codex"));
        let program = paths::home_dir().join("fork-cli");
        std::fs::write(&program, "").unwrap();
        let settings = format!(
            "clients = [\"cursor\"]\n[apps.fork]\nname = \"My Fork\"\nport = 17802\ncustom = true\ncli = ['{}']\nargs = [\"mcp\"]\n",
            program.display()
        );
        std::fs::write(paths::config_file(), settings).unwrap();
        std::fs::write(cursor, r#"{ "mcpServers": { "fork": { "command": "crafthub", "args": ["connect", "fork"] } } }"#).unwrap();
        std::fs::write(&codex, this).unwrap();
        codex
    }

    /// What the hub itself says it did when one assistant's settings can't be written: each of these
    /// jobs was done.
    #[test]
    fn a_hub_that_cant_write_one_assistants_settings_says_what_it_did() {
        in_a_scratch_hub("a_hub_that_cant_write_one_assistants_settings_says_what_it_did", || {
            a_fork_in_cursor_and_in_codex("fork = \n");
            for (job, title) in [
                (Job::SetClient("codex", true), "Codex is on, but your apps couldn't be added to it"),
                (Job::SetClient("codex", false), "Codex is off, but it may still have your apps"),
                (Job::TurnOff("fork".into()), "My Fork is off, but some assistants may still have it"),
                (Job::Remove("fork".into()), "My Fork is out of the hub, but some assistants may still have it"),
            ] {
                let shared = Mutex::new(Shared::default());
                refresh(&shared);
                done(job.clone(), &shared);
                let failure = lock(&shared).failure.clone().expect("the window");
                assert_eq!((failure.title.as_str(), failure.badge()), (title, Badge::Notice), "{job:?}: {}", failure.text);
                assert!(failure.text.contains("config.toml"), "{job:?}: {}", failure.text);
            }
        });
    }

    /// Why an assistant's settings can't be changed is in the panel's language, whatever was asked, and
    /// only what the file's reader says of the mistake isn't.
    #[test]
    fn why_an_assistants_settings_stay_as_they_are_is_said_in_italian() {
        in_a_scratch_hub("why_an_assistants_settings_stay_as_they_are_is_said_in_italian", || {
            crate::lang::choose("it");
            let codex = a_fork_in_cursor_and_in_codex("fork = \n");
            let file = codex.display();
            let said = |job: Job| {
                let shared = Mutex::new(Shared::default());
                refresh(&shared);
                done(job, &shared);
                let failure = lock(&shared).failure.clone().expect("the window");
                failure.text
            };
            let fix = "quindi è stato lasciato com'è. Correggilo, poi riprova.";
            assert_eq!(said(Job::SetClient("codex", true)), format!("{file} non è TOML valido (TOML parse error at line 1, column 8), {fix}"));
            assert_eq!(said(Job::TurnOff("fork".into())), format!("Codex: {file} non si può leggere, quindi potrebbe avere ancora fork"));
            assert_eq!(said(Job::SetClient("codex", false)), format!("{file} non si può leggere, quindi potrebbe avere ancora le tue app"));

            a_fork_in_cursor_and_in_codex("model = \"x\"\n");
            read_only(&codex, true);
            assert_eq!(said(Job::SetClient("codex", true)), format!("non è stato possibile scrivere {file}: è di sola lettura"));
            read_only(&codex, false);
        });
    }

    /// A program that isn't an app's tool: this test's, whose help has no `mcp` command.
    #[test]
    fn a_file_that_isnt_an_apps_tool_is_refused_by_its_name() {
        in_a_scratch_hub("a_file_that_isnt_an_apps_tool_is_refused_by_its_name", || {
            let program = std::env::current_exe().unwrap();
            let cli = Some(program.display().to_string());
            let shared = Mutex::new(Shared::default());
            done(Job::AddCustom { id: "fork".into(), options: AddOptions { cli, name: Some("My Fork".into()), ..Default::default() } }, &shared);
            let failure = lock(&shared).failure.clone().expect("the window");
            assert_eq!((failure.title.as_str(), failure.badge()), ("My Fork couldn't be added", Badge::Problem));
            let name = paths::file_name(&program);
            assert!(failure.text.starts_with(&format!("{name}'s help lists no `mcp` command")), "{}", failure.text);
        });
    }

    /// Whatever is asked of a hub whose settings can't be read, the reason is in the panel's language,
    /// and only what the file's reader says of the mistake isn't.
    #[test]
    fn settings_that_cant_be_read_are_said_in_italian_whatever_was_asked() {
        in_a_scratch_hub("settings_that_cant_be_read_are_said_in_italian_whatever_was_asked", || {
            crate::lang::choose("it");
            let file = paths::config_file();
            let then = ". Correggilo, o spostalo altrove per ripartire da zero: non è stato salvato niente, così quello che contiene non va perso.";
            std::fs::write(&file, "theme = \n").unwrap();
            let photocraft = || "photocraft".to_string();
            let jobs = [
                Job::TurnOn(photocraft()),
                Job::Remove(photocraft()),
                Job::SetPort(photocraft(), 17999),
                Job::SetRoots(photocraft(), Vec::new(), None),
                Job::AddCustom { id: "fork".into(), options: AddOptions::default() },
                Job::SetClient("codex", true),
                Job::SetAppFolders(Vec::new()),
                Job::SetTheme(Some(Theme::Dark)),
                Job::SetLanguage("it".into()),
            ];
            for job in jobs {
                let shared = Mutex::new(Shared::default());
                done(job.clone(), &shared);
                let said = lock(&shared).failure.clone().expect("the window").text;
                assert!(said.starts_with(&format!("{} non si può leggere: TOML parse error at line 1, ", file.display())), "{job:?}: {said}");
                assert!(said.ends_with(then), "{job:?}: {said}");
            }
        });
    }

    /// Settings kept read-only on purpose stay as they are: that is said as everything else is.
    #[test]
    fn settings_that_are_read_only_are_said_to_be_in_italian() {
        in_a_scratch_hub("settings_that_are_read_only_are_said_to_be_in_italian", || {
            crate::lang::choose("it");
            let file = paths::config_file();
            read_only(&file, true);
            let shared = Mutex::new(Shared::default());
            done(Job::SetTheme(Some(Theme::Dark)), &shared);
            let said = lock(&shared).failure.clone().expect("the window").text;
            assert_eq!(said, format!("non è stato possibile scrivere {}: è di sola lettura", file.display()));
            read_only(&file, false);
        });
    }

    /// A live server has two ports, and only its own is moved: another of these is no help when it is
    /// the one its app's window listens on that something else has.
    #[test]
    fn no_free_port_is_offered_for_the_one_the_window_listens_on() {
        in_a_scratch_hub("no_free_port_is_offered_for_the_one_the_window_listens_on", || {
            let home = paths::hub_home();
            std::fs::write(home.join("fork-cli"), "").unwrap();
            let failure = |port: u16, control: u16| {
                let settings = format!(
                    "clients = []\n[apps.other]\nport = 17801\n[apps.fork]\nport = 17802\ncustom = true\ncli = ['{}']\nargs = [\"mcp\"]\n\
                     [apps.fork.attach]\nargs = [\"mcp\", \"--attach\", \"{{port}}\"]\n[apps.fork.live]\nport = {port}\ncontrol = {control}\n",
                    home.join("fork-cli").display()
                );
                std::fs::write(home.join("config.toml"), settings).unwrap();
                let shared = Mutex::new(Shared::default());
                done(Job::TurnOn("fork-live".into()), &shared);
                let failure = lock(&shared).failure.clone().expect("the window");
                (failure.text, failure.fix.is_some())
            };
            assert_eq!(failure(17902, 17801), ("Port 17801 is already given to other.".to_string(), false));
            let (text, offered) = failure(17801, 17702);
            assert!(text.starts_with("Port 17801 is already given to other, so its server can't start there. Port ") && offered, "{text}");
        });
    }

    #[test]
    fn acting_on_every_app_when_there_is_none_says_so() {
        in_a_scratch_hub("acting_on_every_app_when_there_is_none_says_so", || {
            let shared = Mutex::new(Shared::default());
            done(Job::AllOn, &shared);
            assert_eq!(note(&shared), (Tone::Plain, "There is no app to turn on yet.".into(), "Add one first.".into()));
            done(Job::AllOff, &shared);
            assert_eq!(note(&shared), (Tone::Plain, "No app was on.".into(), String::new()));
            done(Job::CheckAll, &shared);
            assert_eq!(note(&shared), (Tone::Plain, "No app is on.".into(), "Turn one on first.".into()));
            let state = lock(&shared);
            assert!(state.failure.is_none() && state.busy.is_none());
        });
    }

    #[test]
    fn acting_on_every_app_says_which_ones_failed() {
        in_a_scratch_hub("acting_on_every_app_says_which_ones_failed", || {
            let shared = Mutex::new(made_up(Scene::Main));
            let names = |keep: &dyn Fn(&Row) -> bool| -> Vec<(String, String)> {
                lock(&shared).rows.iter().filter(|row| keep(row)).map(|row| (row.app.id.clone(), row.app.name.clone())).collect()
            };
            let to_turn_on = names(&|row| row.app.configured && row.app.installed());
            let on = names(&|row| row.state.is_on());
            assert!(to_turn_on.len() > 1 && on.len() > 1, "the scene has several apps of each");

            done(Job::AllOn, &shared);
            let failure = lock(&shared).failure.clone().expect("the window");
            assert_eq!(failure.title, "Not every app could turn on");
            assert!(lock(&shared).busy.is_none(), "the rows stop waiting");
            let said: Vec<&str> = failure.text.split("\n\n").collect();
            assert_eq!(said.len(), to_turn_on.len(), "one paragraph per app: {}", failure.text);
            for ((_, name), line) in to_turn_on.iter().zip(&said) {
                assert!(line.starts_with(&format!("{name}: ")), "{line}");
            }

            // The checks fail on every app that is on, each kept for its card, and the note leads to
            // the first one's diagnosis.
            let shared = Mutex::new(made_up(Scene::Main));
            done(Job::CheckAll, &shared);
            let state = lock(&shared);
            for (id, _) in &on {
                assert!(state.checks.get(id).is_some_and(|check| !check.ok), "{id} is checked");
            }
            let note = state.note.as_ref().expect("a note");
            let names: Vec<&str> = on.iter().map(|(_, name)| name.as_str()).collect();
            assert!(note.tone == Tone::Problem && note.text == format!("{} don't answer.", and_list(&names)), "{}", note.text);
            assert!(matches!(&note.link, Some((_, Link::Diagnose(first))) if *first == on[0].0));
        });
    }

    #[test]
    fn what_the_panel_keeps_for_next_time_is_saved_without_a_note() {
        in_a_scratch_hub("what_the_panel_keeps_for_next_time_is_saved_without_a_note", || {
            let shared = Mutex::new(Shared::default());
            done(Job::SetTheme(Some(Theme::Dark)), &shared);
            done(Job::SetLanguage("it".into()), &shared);
            let config = Config::load();
            assert_eq!((config.theme, config.language.as_deref()), (Some(Theme::Dark), Some("it")));
            let state = lock(&shared);
            assert!(state.note.is_none() && state.failure.is_none() && state.busy.is_none());
        });
    }

    #[test]
    fn the_folders_to_look_in_are_kept_and_what_they_hold_said() {
        in_a_scratch_hub("the_folders_to_look_in_are_kept_and_what_they_hold_said", || {
            let empty = paths::config_file().with_file_name("portable apps");
            std::fs::create_dir_all(&empty).unwrap();
            let shared = Mutex::new(Shared::default());
            done(Job::SetAppFolders(vec![empty.to_string_lossy().into_owned()]), &shared);
            assert_eq!(note(&shared).1, "No ArtCraft app is in these folders yet.");
            assert_eq!(lock(&shared).app_folders.len(), 1, "the panel shows the folder kept");
            assert_eq!(Config::load().app_folders.len(), 1);

            done(Job::SetAppFolders(Vec::new()), &shared);
            assert_eq!(note(&shared), (Tone::Done, "The hub looks for apps where they are installed.".into(), String::new()));
            assert!(Config::load().app_folders.is_empty() && lock(&shared).app_folders.is_empty());
            assert!(lock(&shared).busy.is_none(), "the panel stops waiting");
        });
    }

    /// A folder on a drive that is asleep or away can take a minute to answer: a new one is looked
    /// at before the settings are locked, or no other change could be made meanwhile.
    #[test]
    fn new_folders_are_looked_at_before_the_settings_are_locked() {
        in_a_scratch_hub("new_folders_are_looked_at_before_the_settings_are_locked", || {
            let folder = |name: &str| paths::config_file().with_file_name(name).to_string_lossy().into_owned();
            let (kept, missing) = (folder("portable apps"), folder("nowhere"));
            std::fs::create_dir_all(&kept).unwrap();
            let shared = Mutex::new(Shared::default());
            let why = |shared: &Mutex<Shared>| lock(shared).failure.take().map(|failure| failure.text);
            done(Job::SetAppFolders(vec![kept.clone()]), &shared);
            assert_eq!(why(&shared), None);

            // Another program is changing the settings: the folder's answer doesn't wait for it.
            let held = crafthub::lock::take(&paths::config_lock(), Duration::ZERO).unwrap().expect("nothing else has it");
            done(Job::SetAppFolders(vec![kept.clone(), missing.clone()]), &shared);
            assert_eq!(why(&shared), Some(format!("There is no folder at {missing}.")));
            drop(held);

            // One that the hub looks in already can stay when it isn't there any more, once.
            std::fs::remove_dir(&kept).unwrap();
            done(Job::SetAppFolders(vec![kept.clone(), kept.clone()]), &shared);
            assert_eq!(why(&shared), None);
            assert_eq!(Config::load().app_folders, [kept]);
        });
    }

    #[test]
    fn a_diagnosis_runs_only_while_its_window_is_open() {
        in_a_scratch_hub("a_diagnosis_runs_only_while_its_window_is_open", || {
            let shared = Mutex::new(Shared::default());
            done(Job::Diagnose("testcraft".into()), &shared);
            assert!(lock(&shared).diagnosis.is_none() && lock(&shared).busy.is_none(), "the window was closed: nothing to check");

            lock(&shared).diagnosis = Some(to_diagnose("testcraft"));
            done(Job::Diagnose("testcraft".into()), &shared);
            let state = lock(&shared);
            let report = state.diagnosis.as_ref().and_then(|view| view.report.clone()).expect("a report");
            assert!(report.contains("not an app the hub knows"), "{report}");
            assert!(state.note.is_none() && state.busy.is_none(), "the window says it all");
        });
    }

    /// The panel asks once for what isn't over yet: the window closed and opened again meanwhile has
    /// its answer all the same, and doesn't say it is checking for ever.
    #[test]
    fn a_diagnosis_opened_again_before_it_is_over_is_answered_too() {
        let hub = PretendHub { reopened: Mutex::new(Some(to_diagnose("photocraft"))), ..Default::default() };
        let mut shared = demo::shared(Scene::Main);
        shared.diagnosis = Some(to_diagnose("photocraft"));
        let shared = worked(&hub, shared, &[Job::Diagnose("photocraft".into())]);
        assert_eq!(hub.asked(), ["refresh", "diagnose photocraft", "refresh", "diagnose photocraft", "refresh"]);
        assert_eq!(shared.diagnosis.and_then(|view| view.report).as_deref(), Some("the report of photocraft"));
        assert!(shared.busy.is_none() && shared.asked.is_empty());
    }
}
