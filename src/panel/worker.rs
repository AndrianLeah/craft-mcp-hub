//! The worker thread: it refreshes what the apps are doing every couple of seconds and runs the
//! actions the buttons ask for, one at a time, so the window never waits on anything.

use super::*;
use crafthub::control::CheckError;

/// Names in a sentence: "Codex", "Codex and Cursor", "Codex, Cursor and VS Code".
pub(super) fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => tr!("{rest} and {last}", rest = rest.join(", "), last = last),
    }
}

/// "1 app", "2 apps".
pub(super) fn apps(n: usize) -> String {
    if n == 1 {
        tr!("1 app")
    } else {
        tr!("{n} apps", n = n)
    }
}

/// A failed check in a few words, for the row. The whole answer goes in its tooltip.
pub(super) fn short_failure(why: &CheckError, took: Duration) -> String {
    match why {
        CheckError::NoAnswer { .. } | CheckError::Unreachable { .. } => tr!("no answer in {seconds} s", seconds = took.as_secs().max(1)),
        CheckError::NotRunning { .. } => tr!("not running"),
        CheckError::PortUsed { port, .. } => tr!("port {port} is taken", port = port),
        CheckError::TokenRefused => tr!("refused the hub's token"),
        CheckError::Failed(why) => why.clone(),
    }
}

pub(super) fn refresh(shared: &Mutex<Shared>) {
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

pub(super) fn worker(shared: Arc<Mutex<Shared>>, jobs: Receiver<Job>, ctx: egui::Context) {
    loop {
        refresh(&shared);
        ctx.request_repaint();
        match jobs.recv_timeout(Duration::from_secs(2)) {
            Ok(job) => run(job, &shared, &ctx),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

pub(super) fn run(job: Job, shared: &Mutex<Shared>, ctx: &egui::Context) {
    let name = |id: &str| {
        let shown = lock(shared).rows.iter().find(|r| r.app.id == id).map(|r| r.app.name.clone());
        // A live server that isn't set up yet has no row.
        shown.unwrap_or_else(|| Hub::load().app(id).map_or_else(|| id.to_string(), |app| app.name))
    };
    // Says what is going on: in the status line, and next to a spinner in the app's row.
    let busy = |app: Option<&str>, text: String, doing: &str, step: Option<(usize, usize)>| {
        lock(shared).busy = Some(Busy { text, doing: doing.to_string(), app: app.map(str::to_string), step });
        ctx.request_repaint();
    };
    // Runs one action on several apps, one after the other, saying what it does with each (and in
    // its row); returns how many, or what went wrong, app by app.
    let on_each = |ids: &[String], doing: &str, says: &dyn Fn(&str) -> String, action: &dyn Fn(&str) -> Result<(), String>| {
        let mut errors = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            busy(Some(id), says(&name(id)), doing, (ids.len() > 1).then_some((index + 1, ids.len())));
            if let Err(why) = action(id) {
                errors.push(format!("{}: {why}", name(id)));
            }
        }
        if errors.is_empty() {
            Ok(ids.len())
        } else {
            Err(errors.join("\n\n"))
        }
    };
    let ids_where = |keep: &dyn Fn(&Row) -> bool| -> Vec<String> { lock(shared).rows.iter().filter(|r| keep(r)).map(|r| r.app.id.clone()).collect() };
    let use_it = tr!("Start a new chat to use it.");
    let use_them = |n: usize| if n == 1 { tr!("Start a new chat to use it.") } else { tr!("Start a new chat to use them.") };
    let turning_on = |name: &str| tr!("Turning on {name}…", name = name);
    let turning_off = |name: &str| tr!("Turning off {name}…", name = name);

    if let Job::Uninstall = job {
        busy(None, tr!("Uninstalling Craft MCP Hub…"), "", None);
        let done = uninstall::run_with(|stage| {
            if let Some(uninstalling) = lock(shared).uninstalling.as_mut() {
                uninstalling.stage = Some(stage);
            }
            ctx.request_repaint();
        });
        let left_over = uninstall::left_over();
        let mut state = lock(shared);
        state.busy = None;
        if let Some(uninstalling) = state.uninstalling.as_mut() {
            (uninstalling.done, uninstalling.left_over, uninstalling.stage, uninstalling.finished) = (done, left_over, None, true);
        }
        drop(state);
        ctx.request_repaint();
        return;
    }

    // The app the job is about, and whether it turns it on: for the window that says what went wrong.
    let (about, turns_on) = match &job {
        Job::Add(id) | Job::TurnOn(id) | Job::MoveAndTurnOn(id, _) => (Some(id.clone()), true),
        Job::Remove(id) | Job::TurnOff(id) | Job::Restart(id) | Job::SetPort(id, _) | Job::SetRoots(id, _, _) | Job::CloseLibrary(id) => {
            (Some(id.clone()), false)
        }
        _ => (None, false),
    };

    // What happened, for the status line; or why it failed, with the sentence that says what did.
    let (outcome, failed): (Result<Option<Note>, String>, String) = match job {
        Job::Add(id) | Job::TurnOn(id) => {
            let name = name(&id);
            busy(Some(&id), turning_on(&name), &tr!("Turning on…"), None);
            (hub::turn_on(&id).map(|()| Some(Note::done(tr!("{name} is on.", name = name), use_it))), tr!("{name} couldn't turn on.", name = name))
        }
        Job::AddCustom { id, options } => {
            busy(None, tr!("Adding {name}…", name = id), "", None);
            let added = hub::add(&id, options).and_then(|app| hub::turn_on(&app.id).map(|()| app));
            let note = |app: App| Note::done(tr!("{name} is on, on port {port}.", name = app.name, port = app.port), use_it);
            (added.map(|app| Some(note(app))), tr!("{name} couldn't be added.", name = id))
        }
        Job::Remove(id) => {
            let name = name(&id);
            busy(Some(&id), tr!("Removing {name}…", name = name), &tr!("Removing…"), None);
            (hub::remove(&id).map(|()| Some(Note::done(tr!("{name} is out of the hub.", name = name), ""))), tr!("{name} couldn't be removed.", name = name))
        }
        Job::TurnOff(id) => {
            let name = name(&id);
            busy(Some(&id), turning_off(&name), &tr!("Turning off…"), None);
            (hub::turn_off(&id).map(|()| Some(Note::done(tr!("{name} is off.", name = name), ""))), tr!("{name} couldn't turn off.", name = name))
        }
        Job::Restart(id) => {
            let name = name(&id);
            busy(Some(&id), tr!("Restarting {name}…", name = name), &tr!("Restarting…"), None);
            (hub::restart(&id).map(|()| Some(Note::done(tr!("{name} restarted.", name = name), ""))), tr!("{name} couldn't restart.", name = name))
        }
        Job::SetPort(id, port) => {
            let name = name(&id);
            busy(Some(&id), tr!("Moving {name} to port {port}…", name = name, port = port), &tr!("Moving…"), None);
            let note = Note::done(tr!("{name} is on port {port} now.", name = name, port = port), tr!("Open chats follow it by themselves."));
            (hub::set_port(&id, port).map(|()| Some(note)), tr!("{name} couldn't move to port {port}.", name = name, port = port))
        }
        Job::SetRoots(id, dirs, save) => {
            let name = name(&id);
            busy(Some(&id), tr!("Changing the files {name} may use…", name = name), &tr!("Changing…"), None);
            let folders = and_list(&dirs.iter().map(String::as_str).collect::<Vec<_>>());
            let text = match (dirs.len(), &save) {
                (0, None) => tr!("{name} may use any file you can open.", name = name),
                (0, Some(save)) => tr!("{name} may use any file you can open, and saves into {folder}.", name = name, folder = save),
                (2.., Some(save)) => tr!("{name} may use only {folders}, and saves into {folder}.", name = name, folders = folders, folder = save),
                _ => tr!("{name} may use only {folders}.", name = name, folders = folders),
            };
            let changed = hub::set_roots(&id, &dirs, save.as_deref()).map(|()| Some(Note::done(text, "")));
            (changed, tr!("The files {name} may use couldn't be changed.", name = name))
        }
        Job::CloseLibrary(id) => {
            let name = name(&id);
            busy(Some(&id), tr!("Releasing the library of {name}…", name = name), &tr!("Releasing…"), None);
            let note = Note::done(tr!("{name} released its library.", name = name), tr!("The desktop app can open it now."));
            (hub::close_library(&id).map(|()| Some(note)), tr!("{name} couldn't release its library.", name = name))
        }
        Job::Diagnose(id) => {
            // The window was closed before its turn came: nothing to check for.
            if lock(shared).diagnosis.as_ref().is_none_or(|view| view.id != id) {
                return;
            }
            let name = name(&id);
            // Opened before the apps were loaded, the window had only the app's id.
            let on = lock(shared).rows.iter().any(|row| row.app.id == id && row.state.is_on());
            if let Some(view) = lock(shared).diagnosis.as_mut() {
                (view.name, view.on) = (name.clone(), on);
            }
            busy(Some(&id), tr!("Checking {name}…", name = name), &tr!("Checking…"), None);
            let found = doctor::diagnose(&id, |checks| {
                if let Some(view) = lock(shared).diagnosis.as_mut().filter(|view| view.id == id) {
                    view.checks = checks.to_vec();
                }
                ctx.request_repaint();
            });
            if let Some(view) = lock(shared).diagnosis.as_mut().filter(|view| view.id == id) {
                (view.checks, view.report) = (found.checks, Some(found.report));
            }
            (Ok(None), String::new())
        }
        Job::MoveAndTurnOn(id, port) => {
            let name = name(&id);
            busy(Some(&id), tr!("Moving {name} to port {port}…", name = name, port = port), &tr!("Moving…"), None);
            let moved = hub::set_port(&id, port).and_then(|()| {
                busy(Some(&id), turning_on(&name), &tr!("Turning on…"), None);
                hub::turn_on(&id)
            });
            let note = Note::done(tr!("{name} is on, on port {port}.", name = name, port = port), use_it);
            (moved.map(|()| Some(note)), tr!("{name} couldn't turn on.", name = name))
        }
        Job::SetUpNew => {
            let ids = ids_where(&|r| r.state.kind == StateKind::New);
            let note = |n: usize| Note::done(if n == 1 { tr!("1 new app is on.") } else { tr!("{n} new apps are on.", n = n) }, use_them(n));
            let done = on_each(&ids, &tr!("Turning on…"), &turning_on, &|id| hub::turn_on(id));
            (done.map(|n| Some(note(n))), tr!("Not every new app could be set up."))
        }
        Job::AllOn => {
            let ids = ids_where(&|r| r.app.configured && r.app.installed());
            let note = |n: usize| match n {
                0 => Note::plain(tr!("There is no app to turn on yet."), tr!("Add one first.")),
                1 => Note::done(tr!("1 app is on."), use_them(1)),
                n => Note::done(tr!("{n} apps are on.", n = n), use_them(n)),
            };
            let done = on_each(&ids, &tr!("Turning on…"), &turning_on, &|id| hub::turn_on(id));
            (done.map(|n| Some(note(n))), tr!("Not every app could turn on."))
        }
        Job::AllOff => {
            let ids = ids_where(&|r| r.state.is_on());
            let note = |n: usize| match n {
                0 => Note::plain(tr!("No app was on."), ""),
                1 => Note::done(tr!("1 app is off."), ""),
                n => Note::done(tr!("{n} apps are off.", n = n), ""),
            };
            let done = on_each(&ids, &tr!("Turning off…"), &turning_off, &|id| hub::turn_off(id));
            (done.map(|n| Some(note(n))), tr!("Not every app could turn off."))
        }
        Job::CheckAll => {
            let ids = ids_where(&|r| r.state.is_on());
            let mut failing = Vec::new();
            for (index, id) in ids.iter().enumerate() {
                busy(Some(id), tr!("Checking {name}…", name = name(id)), &tr!("Checking…"), (ids.len() > 1).then_some((index + 1, ids.len())));
                let started = Instant::now();
                let result = match hub::check(id) {
                    Ok(ok) => {
                        let short = tr!("{tools} tools, {ms} ms", tools = ok.tools, ms = ok.millis);
                        let text = tr!("{tools} tools in {ms} ms", tools = ok.tools, ms = ok.millis);
                        CheckResult { ok: true, short, text, at: Instant::now() }
                    }
                    Err(why) => {
                        failing.push(id.clone());
                        CheckResult { ok: false, short: short_failure(&why, started.elapsed()), text: why.to_string(), at: Instant::now() }
                    }
                };
                lock(shared).checks.insert(id.clone(), result);
            }
            let see = tr!("See what's wrong");
            let note = match (ids.len(), failing.as_slice()) {
                (0, _) => Note::plain(tr!("No app is on."), tr!("Turn one on first.")),
                (1, []) => Note::done(tr!("The app that is on answers."), ""),
                (n, []) => Note::done(tr!("All {n} apps that are on answer.", n = n), ""),
                (_, [one]) => Note::problem(tr!("{name} doesn't answer.", name = name(one)), &see, Link::Diagnose(one.clone())),
                (_, [first, ..]) => Note::problem(tr!("{n} apps don't answer.", n = failing.len()), &see, Link::Diagnose(first.clone())),
            };
            (Ok(Some(note)), String::new())
        }
        Job::UpdateCatalog => {
            busy(None, tr!("Fetching the list of apps…"), "", None);
            let note = |n: usize| Note::done(tr!("The list of apps is up to date."), tr!("It has {n} apps.", n = n));
            (catalog::update().map(|n| Some(note(n))), tr!("The list of apps couldn't be fetched."))
        }
        Job::LookAgain => {
            busy(None, tr!("Looking for the apps…"), "", None);
            // The launcher's newest list first, in case an app joined it; offline, the one there is.
            let _ = catalog::update();
            refresh(shared);
            let found = lock(shared).rows.iter().filter(|r| model::present(r)).count();
            let note = match found {
                0 => Note::plain(tr!("No ArtCraft app found yet."), tr!("Install one with the ArtCraft launcher, then look again.")),
                n => Note::done(tr!("Found {apps}.", apps = apps(n)), ""),
            };
            (Ok(Some(note)), String::new())
        }
        Job::SetAppFolders(folders) => {
            busy(None, tr!("Looking for apps in these folders…"), "", None);
            let names = |found: &[String]| and_list(&found.iter().map(String::as_str).collect::<Vec<_>>());
            let done = hub::set_app_folders(&folders).map(|found| {
                Some(match found.as_slice() {
                    _ if folders.is_empty() => Note::done(tr!("The hub looks for apps where they are installed."), ""),
                    [] => Note::plain(
                        tr!("No ArtCraft app is in these folders yet."),
                        tr!("Choose the folder your apps are in: for portable apps, the one you chose in the ArtCraft launcher."),
                    ),
                    found => Note::done(tr!("Found {apps} there.", apps = names(found)), ""),
                })
            });
            (done, tr!("The folders couldn't be kept."))
        }
        Job::SetLanguage(code) => (hub::set_language(&code).map(|()| None), tr!("The language couldn't be kept for next time.")),
        Job::SetTheme(theme) => (hub::set_theme(theme.as_deref()).map(|()| None), tr!("The theme couldn't be kept for next time.")),
        Job::Uninstall => unreachable!("handled above"),
        Job::SetClient(id, on) => {
            let client = clients::get(id);
            let client_name = client.map_or(id, |c| c.name);
            if on {
                busy(None, tr!("Adding your apps to {client}…", client = client_name), "", None);
                let restart = client.is_some_and(|c| c.needs_restart);
                let note = |apps: Vec<String>| match (apps.len(), restart) {
                    (0, _) => Note::done(tr!("{client} is on.", client = client_name), tr!("Turn an app on to add it there.")),
                    (1, true) => Note::done(tr!("{client} has your app now.", client = client_name), tr!("Restart {client} to load it.", client = client_name)),
                    (1, false) => Note::done(
                        tr!("{client} has your app now.", client = client_name),
                        tr!("Start a new chat in {client} to use it.", client = client_name),
                    ),
                    (n, true) => Note::done(
                        tr!("{client} has your {n} apps now.", client = client_name, n = n),
                        tr!("Restart {client} to load them.", client = client_name),
                    ),
                    (n, false) => Note::done(
                        tr!("{client} has your {n} apps now.", client = client_name, n = n),
                        tr!("Start a new chat in {client} to use them.", client = client_name),
                    ),
                };
                (hub::enable_client(id).map(|apps| Some(note(apps))), tr!("Your apps couldn't be added to {client}.", client = client_name))
            } else {
                busy(None, tr!("Taking your apps out of {client}…", client = client_name), "", None);
                let note = Note::done(tr!("{client} no longer has your apps.", client = client_name), "");
                (hub::disable_client(id).map(|()| Some(note)), tr!("Your apps couldn't be taken out of {client}.", client = client_name))
            }
        }
    };

    refresh(shared);
    // What went wrong, with the fix when it is a port something else has.
    let failure = outcome.as_ref().err().map(|why| {
        let mut failure = Failure { title: failed.trim_end_matches('.').to_string(), text: why.clone(), app: about.clone(), fix: None };
        if let (true, Some(id)) = (turns_on, &about) {
            failure.offer_free_port(id);
        }
        failure
    });
    let mut state = lock(shared);
    state.busy = None;
    match (outcome, failure) {
        (Ok(Some(note)), _) => state.note = Some(note),
        (Err(_), Some(failure)) => {
            state.note = Some(Note::problem(failed, &tr!("See why"), Link::Error));
            state.last_failure = Some(failure.clone());
            state.failure = Some(failure);
        }
        _ => {}
    }
    drop(state);
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;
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
        run(job, shared, &egui::Context::default());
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
            std::fs::write(paths::config_lock(), "").unwrap();
            done(Job::SetAppFolders(vec![kept.clone(), missing.clone()]), &shared);
            assert_eq!(why(&shared), Some(format!("There is no folder at {missing}.")));
            std::fs::remove_file(paths::config_lock()).unwrap();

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
