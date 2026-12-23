//! The worker thread: it refreshes what the apps are doing every couple of seconds and runs the
//! actions the buttons ask for, one at a time, so the window never waits on anything.

use crate::jobs::{client_name, Doing, Job};
use crate::shared::{Busy, CheckResult, ClientRow, Failure, Link, Note, Row, Shared};
use crate::text::{and_list, apps, home_as_tilde};
use crate::{lang, model};
use crafthub::clients::{self, Snapshot};
use crafthub::config::{self, Config};
use crafthub::hub::{self, AddOptions, App, Hub, StateKind};
use crafthub::sync::lock;
use crafthub::{catalog, doctor, uninstall};
use eframe::egui;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A failed check in a few words, for the row. The whole answer goes in its tooltip.
pub fn short_failure(why: &str, took: Duration) -> String {
    if why.contains("no answer") || why.contains("does not answer") {
        tr!("no answer in {seconds} s", seconds = took.as_secs().max(1))
    } else if why.contains("no server is running") {
        tr!("not running")
    } else if why.contains("refused") {
        tr!("refused the hub's token")
    } else {
        why.to_string()
    }
}

impl Failure {
    /// For an app that couldn't turn on because something has its port: says so, and offers a
    /// free one.
    fn offer_free_port(&mut self, id: &str) {
        let config = Config::load();
        let Some(app) = Hub::load().app(id) else { return };
        if let Some(conflict) = hub::port_conflict(&config, id, app.port).filter(|conflict| conflict.contains("already")) {
            let free = hub::free_port(&config, None);
            let why = lang::any(conflict.trim_end_matches('.'));
            self.text = tr!("{why}, so its server can't start there. Port {free} is free.", why = why, free = free);
            self.fix = Some((tr!("Use port {port} and turn on", port = free), free));
        }
    }
}

/// Finds out how the apps and the assistants are now, for the window.
fn refresh(shared: &Mutex<Shared>) {
    let hub = Hub::load();
    let registered = Snapshot::take(&hub.config);
    // Clients rewrite their settings often: when none can be read this instant, keep what we have.
    if registered.unreadable() {
        return;
    }
    let rows: Vec<Row> = hub
        .apps()
        .into_iter()
        .map(|app| {
            let state = hub::state(&app, &registered);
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

pub fn worker(shared: Arc<Mutex<Shared>>, jobs: Receiver<Job>, ctx: egui::Context) {
    loop {
        refresh(&shared);
        ctx.request_repaint();
        match jobs.recv_timeout(Duration::from_secs(2)) {
            Ok(job) => run(&job, &shared, &ctx),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// What a job came to: the note that says so, if it has one, or why it couldn't be done.
type Outcome = Result<Option<Note>, String>;

/// Does a job, and leaves what it came to for the window: a note, and the window that says why when
/// it couldn't be done, with the fix when it is a port something else has.
fn run(job: &Job, shared: &Mutex<Shared>, ctx: &egui::Context) {
    let work = Work { shared, ctx };
    let name = job.about().map(|id| work.name(id)).unwrap_or_default();
    let Some(outcome) = work.carry_out(job, &name) else { return };
    refresh(shared);
    let failure = outcome.as_ref().err().map(|why| {
        let said = job.failed(&name).unwrap_or_else(|| why.clone());
        let mut failure = Failure { title: said.trim_end_matches('.').to_string(), text: why.clone(), app: job.about().map(str::to_string), fix: None };
        if let (true, Some(id)) = (job.turns_on(), job.about()) {
            failure.offer_free_port(id);
        }
        (said, failure)
    });
    let mut state = lock(shared);
    state.busy = None;
    if let Some((said, failure)) = failure {
        state.note = Some(Note::problem(said, &tr!("See why"), Link::Error));
        state.last_failure = Some(failure.clone());
        state.failure = Some(failure);
    } else if let Ok(Some(note)) = outcome {
        state.note = Some(note);
    }
    drop(state);
    ctx.request_repaint();
}

/// What to do with apps just turned on, one or more.
fn start_a_chat(apps: usize) -> String {
    if apps == 1 {
        tr!("Start a new chat to use it.")
    } else {
        tr!("Start a new chat to use them.")
    }
}

/// Keeps what was chosen in the panel in the hub's settings, for next time.
fn keep(choose: impl FnOnce(&mut Config)) -> Outcome {
    let _lock = config::lock()?;
    let mut config = Config::load();
    choose(&mut config);
    config.save().map(|()| None)
}

/// A job under way: what the window shows of it, and the window to draw again.
struct Work<'a> {
    shared: &'a Mutex<Shared>,
    ctx: &'a egui::Context,
}

impl Work<'_> {
    /// Does the job; `name` is its app's. None when there is nothing more to say about it.
    fn carry_out(&self, job: &Job, name: &str) -> Option<Outcome> {
        Some(match job {
            Job::Add(id) | Job::TurnOn(id) => self.on_app(job, name, || hub::turn_on(id), || Note::done(tr!("{name} is on.", name = name), start_a_chat(1))),
            Job::TurnOff(id) => self.on_app(job, name, || hub::turn_off(id), || Note::done(tr!("{name} is off.", name = name), "")),
            Job::Restart(id) => self.on_app(job, name, || hub::restart(id), || Note::done(tr!("{name} restarted.", name = name), "")),
            Job::Remove(id) => self.on_app(job, name, || hub::remove(id), || Note::done(tr!("{name} is out of the hub.", name = name), "")),
            Job::CloseLibrary(id) => {
                let done = || Note::done(tr!("{name} released its library.", name = name), tr!("The desktop app can open it now."));
                self.on_app(job, name, || hub::close_library(id), done)
            }
            Job::SetPort(id, port) => {
                let done = || Note::done(tr!("{name} is on port {port} now.", name = name, port = port), tr!("Open chats follow it by themselves."));
                self.on_app(job, name, || hub::set_port(id, *port), done)
            }
            Job::MoveAndTurnOn(id, port) => {
                let turn_on = || {
                    hub::set_port(id, *port)?;
                    self.says(&Job::TurnOn(id.clone()), Some(id), name, None);
                    hub::turn_on(id)
                };
                self.on_app(job, name, turn_on, || Note::done(tr!("{name} is on, on port {port}.", name = name, port = port), start_a_chat(1)))
            }
            Job::SetRoots(id, folders, save) => {
                self.on_app(job, name, || hub::set_roots(id, folders, save.as_deref()), || files_note(name, folders, save.as_deref()))
            }
            Job::AddCustom { id, options } => self.add_custom(job, id, options),
            Job::SetUpNew => self.on_each(
                job,
                |row| row.state.kind == StateKind::New,
                hub::turn_on,
                |n| Note::done(if n == 1 { tr!("1 new app is on.") } else { tr!("{n} new apps are on.", n = n) }, start_a_chat(n)),
            ),
            Job::AllOn => self.on_each(
                job,
                |row| row.app.configured && row.app.installed(),
                hub::turn_on,
                |n| match n {
                    0 => Note::plain(tr!("There is no app to turn on yet."), tr!("Add one first.")),
                    1 => Note::done(tr!("1 app is on."), start_a_chat(1)),
                    n => Note::done(tr!("{n} apps are on.", n = n), start_a_chat(n)),
                },
            ),
            Job::AllOff => self.on_each(
                job,
                |row| row.state.is_on(),
                hub::turn_off,
                |n| match n {
                    0 => Note::plain(tr!("No app was on."), ""),
                    1 => Note::done(tr!("1 app is off."), ""),
                    n => Note::done(tr!("{n} apps are off.", n = n), ""),
                },
            ),
            Job::CheckAll => Ok(Some(self.check_all(job))),
            Job::UpdateCatalog => {
                self.says(job, None, name, None);
                catalog::update().map(|n| Some(Note::done(tr!("The list of apps is up to date."), tr!("It has {n} apps.", n = n))))
            }
            Job::LookAgain => Ok(Some(self.look_again(job))),
            Job::SetAppFolders(folders) => self.look_in(job, folders),
            Job::SetClient(id, true) => self.fill_client(job, id),
            Job::SetClient(id, false) => {
                self.says(job, None, name, None);
                hub::disable_client(id).map(|()| Some(Note::done(tr!("{client} no longer has your apps.", client = client_name(id)), "")))
            }
            Job::SetLanguage(code) => keep(|config| config.language = Some(code.clone())),
            Job::SetTheme(theme) => keep(|config| config.theme = theme.clone()),
            // These two have a window of their own, which says it all.
            Job::Diagnose(id) => {
                if !self.diagnose(job, id, name) {
                    return None;
                }
                Ok(None)
            }
            Job::Uninstall => {
                self.uninstall(job);
                return None;
            }
        })
    }

    /// An app's name, as the panel shows it.
    fn name(&self, id: &str) -> String {
        let shown = lock(self.shared).rows.iter().find(|row| row.app.id == id).map(|row| row.app.name.clone());
        // A live server that isn't set up yet has no row.
        shown.unwrap_or_else(|| Hub::load().app(id).map_or_else(|| id.to_string(), |app| app.name))
    }

    /// Says what is going on: in the status line, and next to a turning mark in the row of the app
    /// it is about.
    fn says(&self, job: &Job, app: Option<&str>, name: &str, step: Option<(usize, usize)>) {
        let Some(Doing { status, row }) = job.doing(name) else { return };
        lock(self.shared).busy = Some(Busy { text: status, doing: row, app: app.map(str::to_string), step });
        self.ctx.request_repaint();
    }

    /// A job on the one app it is about.
    fn on_app(&self, job: &Job, name: &str, act: impl FnOnce() -> Result<(), String>, done: impl FnOnce() -> Note) -> Outcome {
        self.says(job, job.about(), name, None);
        act().map(|()| Some(done()))
    }

    /// A job on several apps, one after the other, saying what it does with each; fails with what
    /// went wrong, app by app.
    fn on_each(&self, job: &Job, which: impl Fn(&Row) -> bool, act: impl Fn(&str) -> Result<(), String>, done: impl FnOnce(usize) -> Note) -> Outcome {
        let ids = self.ids(which);
        let mut errors = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            let name = self.name(id);
            self.says(job, Some(id), &name, step(index, ids.len()));
            if let Err(why) = act(id) {
                errors.push(format!("{name}: {why}"));
            }
        }
        if errors.is_empty() {
            Ok(Some(done(ids.len())))
        } else {
            Err(errors.join("\n\n"))
        }
    }

    fn ids(&self, which: impl Fn(&Row) -> bool) -> Vec<String> {
        lock(self.shared).rows.iter().filter(|row| which(row)).map(|row| row.app.id.clone()).collect()
    }

    fn add_custom(&self, job: &Job, id: &str, options: &AddOptions) -> Outcome {
        self.says(job, None, id, None);
        let app = hub::add(id, options.clone())?;
        hub::turn_on(&app.id)?;
        Ok(Some(Note::done(tr!("{name} is on, on port {port}.", name = app.name, port = app.port), start_a_chat(1))))
    }

    /// A round trip through every app that is on, each answer kept for its card.
    fn check_all(&self, job: &Job) -> Note {
        let ids = self.ids(|row| row.state.is_on());
        let mut failing = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            self.says(job, Some(id), &self.name(id), step(index, ids.len()));
            let started = Instant::now();
            let result = match hub::check(id) {
                Ok(ok) => {
                    let short = tr!("{tools} tools, {ms} ms", tools = ok.tools, ms = ok.millis);
                    let text = tr!("{tools} tools in {ms} ms", tools = ok.tools, ms = ok.millis);
                    CheckResult { ok: true, short, text, at: Instant::now() }
                }
                Err(why) => {
                    failing.push(id.clone());
                    CheckResult { ok: false, short: short_failure(&why, started.elapsed()), text: why, at: Instant::now() }
                }
            };
            lock(self.shared).checks.insert(id.clone(), result);
        }
        let see = tr!("See what's wrong");
        match (ids.len(), failing.as_slice()) {
            (0, _) => Note::plain(tr!("No app is on."), tr!("Turn one on first.")),
            (1, []) => Note::done(tr!("The app that is on answers."), ""),
            (n, []) => Note::done(tr!("All {n} apps that are on answer.", n = n), ""),
            (_, [one]) => Note::problem(tr!("{name} doesn't answer.", name = self.name(one)), &see, Link::Diagnose(one.clone())),
            (_, [first, ..]) => Note::problem(tr!("{n} apps don't answer.", n = failing.len()), &see, Link::Diagnose(first.clone())),
        }
    }

    fn look_again(&self, job: &Job) -> Note {
        self.says(job, None, "", None);
        // The launcher's newest list first, in case an app joined it; offline, the one there is.
        let _ = catalog::update();
        refresh(self.shared);
        let found = lock(self.shared).rows.iter().filter(|row| model::present(row)).count();
        match found {
            0 => Note::plain(tr!("No ArtCraft app found yet."), tr!("Install one with the ArtCraft launcher, then look again.")),
            n => Note::done(tr!("Found {apps}.", apps = apps(n)), ""),
        }
    }

    fn look_in(&self, job: &Job, folders: &[String]) -> Outcome {
        self.says(job, None, "", None);
        let found = hub::set_app_folders(folders)?;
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
    fn fill_client(&self, job: &Job, id: &'static str) -> Outcome {
        self.says(job, None, "", None);
        let client = client_name(id);
        let apps = hub::enable_client(id)?.len();
        let restart = clients::get(id).is_some_and(|client| client.needs_restart);
        Ok(Some(match (apps, restart) {
            (0, _) => Note::done(tr!("{client} is on.", client = client), tr!("Turn an app on to add it there.")),
            (1, true) => Note::done(tr!("{client} has your app now.", client = client), tr!("Restart {client} to load it.", client = client)),
            (1, false) => Note::done(tr!("{client} has your app now.", client = client), tr!("Start a new chat in {client} to use it.", client = client)),
            (n, true) => Note::done(tr!("{client} has your {n} apps now.", client = client, n = n), tr!("Restart {client} to load them.", client = client)),
            (n, false) => {
                Note::done(tr!("{client} has your {n} apps now.", client = client, n = n), tr!("Start a new chat in {client} to use them.", client = client))
            }
        }))
    }

    /// Runs an app's checks into its window. False when the window was closed before its turn came:
    /// there is nothing to check for.
    fn diagnose(&self, job: &Job, id: &str, name: &str) -> bool {
        {
            let mut state = lock(self.shared);
            // Opened before the apps were loaded, the window had only the app's id.
            let on = state.rows.iter().any(|row| row.app.id == id && row.state.is_on());
            let Some(view) = state.diagnosis.as_mut().filter(|view| view.id == id) else { return false };
            (view.name, view.on) = (name.to_string(), on);
        }
        self.says(job, Some(id), name, None);
        let found = doctor::diagnose(id, |checks| {
            if let Some(view) = lock(self.shared).diagnosis.as_mut().filter(|view| view.id == id) {
                view.checks = checks.to_vec();
            }
            self.ctx.request_repaint();
        });
        if let Some(view) = lock(self.shared).diagnosis.as_mut().filter(|view| view.id == id) {
            (view.checks, view.report) = (found.checks, Some(found.report));
        }
        true
    }

    /// Uninstalls the hub, saying in its window how far along it is. Nothing is looked for after it:
    /// there is no hub any more.
    fn uninstall(&self, job: &Job) {
        self.says(job, None, "", None);
        let done = uninstall::run_with(|stage| {
            if let Some(uninstalling) = lock(self.shared).uninstalling.as_mut() {
                uninstalling.stage = Some(stage);
            }
            self.ctx.request_repaint();
        });
        let left_over = uninstall::left_over();
        let mut state = lock(self.shared);
        state.busy = None;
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
    use crate::demo;
    use crate::shared::{DiagnosisView, Tone};
    use crafthub::paths;
    use std::ffi::OsStr;

    /// Runs `check` in a test program of its own with a hub folder of its own, where no AI client
    /// is enabled and Claude Code's settings are elsewhere: what the jobs do stays in that folder,
    /// and this computer's hub, AI clients and servers are left alone.
    fn in_a_scratch_hub(test: &str, check: impl FnOnce()) {
        let path = format!("worker::tests::{test}");
        if crate::ui_tests::running_alone(&path) {
            check();
            return;
        }
        let home = std::env::temp_dir().join(format!("crafthub-worker-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("config.toml"), "clients = []\n").unwrap();
        let (claude, no_claude) = (home.join("claude"), home.join("no-claude"));
        let env: [(&str, &OsStr); 5] = [
            ("CRAFTHUB_HOME", home.as_os_str()),
            ("CLAUDE_CONFIG_DIR", claude.as_os_str()),
            ("CRAFTHUB_CLAUDE", no_claude.as_os_str()),
            ("CRAFTHUB_NO_UPDATE_CHECK", OsStr::new("1")),
            ("CRAFTHUB_LANG", OsStr::new("en")),
        ];
        crate::ui_tests::alone_with(&path, &env, || {});
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Runs `job` as the panel's worker does, on `shared`.
    fn done(job: Job, shared: &Mutex<Shared>) {
        run(&job, shared, &egui::Context::default());
    }

    /// A scene's apps, under ids no catalog has: the jobs fail on them as on an app the hub doesn't
    /// know, and never reach a real app installed on this computer.
    fn made_up(scene: &str) -> Shared {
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
            let shared = Mutex::new(made_up("main"));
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
            let shared = Mutex::new(made_up("main"));
            done(Job::CheckAll, &shared);
            let state = lock(&shared);
            for (id, _) in &on {
                assert!(state.checks.get(id).is_some_and(|check| !check.ok), "{id} is checked");
            }
            let note = state.note.as_ref().expect("a note");
            assert!(note.tone == Tone::Problem && note.text == format!("{} apps don't answer.", on.len()), "{}", note.text);
            assert!(matches!(&note.link, Some((_, Link::Diagnose(first))) if *first == on[0].0));
        });
    }

    #[test]
    fn what_the_panel_keeps_for_next_time_is_saved_without_a_note() {
        in_a_scratch_hub("what_the_panel_keeps_for_next_time_is_saved_without_a_note", || {
            let shared = Mutex::new(Shared::default());
            done(Job::SetTheme(Some("dark".into())), &shared);
            done(Job::SetLanguage("it".into()), &shared);
            let config = Config::load();
            assert_eq!((config.theme.as_deref(), config.language.as_deref()), (Some("dark"), Some("it")));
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

    #[test]
    fn a_diagnosis_runs_only_while_its_window_is_open() {
        in_a_scratch_hub("a_diagnosis_runs_only_while_its_window_is_open", || {
            let shared = Mutex::new(Shared::default());
            done(Job::Diagnose("testcraft".into()), &shared);
            assert!(lock(&shared).diagnosis.is_none() && lock(&shared).busy.is_none(), "the window was closed: nothing to check");

            lock(&shared).diagnosis =
                Some(DiagnosisView { id: "testcraft".into(), name: "testcraft".into(), on: false, planned: Vec::new(), checks: Vec::new(), report: None });
            done(Job::Diagnose("testcraft".into()), &shared);
            let state = lock(&shared);
            let report = state.diagnosis.as_ref().and_then(|view| view.report.clone()).expect("a report");
            assert!(report.contains("not an app the hub knows"), "{report}");
            assert!(state.note.is_none() && state.busy.is_none(), "the window says it all");
        });
    }
}
