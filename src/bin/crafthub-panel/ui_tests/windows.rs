//! The panel's windows: what is chosen in them is what gets done, and closing one changes nothing.

use super::*;

#[test]
fn the_folders_window_saves_what_is_chosen() {
    // A folder taken away: the others are kept.
    let mut panel = Driver::new(Scene::Files, 1000.0, 800.0);
    panel.click(Role::Button, "Take it away");
    panel.click(Role::Button, "Save");
    assert_eq!(panel.jobs(), [r#"SetRoots("photocraft", ["D:\\Photos\\Edits"], Some("D:\\Photos\\Edits"))"#]);
    assert!(panel.dialog().is_none(), "saved, it closes");
    // Any file.
    let mut panel = Driver::new(Scene::Files, 480.0, 800.0);
    panel.click(Role::RadioButton, "Any file I can open");
    assert!(panel.ticked(Role::RadioButton, "Any file I can open"));
    panel.click(Role::Button, "Save");
    assert_eq!(panel.jobs(), [r#"SetRoots("photocraft", [], Some("D:\\Photos\\Edits"))"#]);
    // Cancel, ×, Escape: nothing changes.
    for close in ["Cancel", "Close", "Escape"] {
        let mut panel = Driver::new(Scene::Files, 1000.0, 800.0);
        panel.click(Role::Button, "Take it away");
        if close == "Escape" {
            panel.key(egui::Key::Escape, egui::Modifiers::NONE);
        } else {
            panel.click(Role::Button, close);
        }
        assert!(panel.dialog().is_none(), "{close} closes it");
        assert!(panel.jobs().is_empty(), "{close} changes nothing");
    }
    // Only these folders, with none: nothing to save yet.
    let mut panel = Driver::new(Scene::FilesAny, 1000.0, 800.0);
    panel.click(Role::RadioButton, "Only these folders");
    assert!(!panel.enabled(Role::Button, "Save"));
    panel.click(Role::Button, "Save");
    assert!(panel.jobs().is_empty());
}

/// Where to look for apps opens from the apps not installed, from the hub's menu, and from the
/// screen that says no app was found, with the folders the hub has.
#[test]
fn where_to_look_for_apps_opens_from_wherever_apps_are_missing() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Main, width, 1400.0);
        panel.click(Role::Link, "Look in a folder…");
        assert_eq!(panel.dialog().as_deref(), Some("Where to look for apps"), "from the fold, at {width}");
        assert!(panel.has(Role::Label, "Where to look for apps"));
        assert!(panel.has(Role::Label, "No folder yet: the hub looks only where apps are installed."));

        let mut panel = Driver::new(Scene::Main, width, 900.0);
        panel.click(Role::Button, "More");
        panel.click(Role::Button, "Where to look for apps…");
        assert_eq!(panel.dialog().as_deref(), Some("Where to look for apps"), "from the menu, at {width}");

        // There it is offered once, by the band: the apps not installed below don't offer it again.
        let mut panel = Driver::new(Scene::FirstRunNone, width, 900.0);
        let offered = panel.all(Role::Button, "Look in a folder…").len() + panel.all(Role::Link, "Look in a folder…").len();
        assert_eq!(offered, 1, "offered once on the screen with no app, at {width}: {:?}", panel.names());
        panel.click(Role::Button, "Look in a folder…");
        assert_eq!(panel.dialog().as_deref(), Some("Where to look for apps"), "from the screen with no app, at {width}");
        assert!(panel.jobs().is_empty(), "opening it changes nothing");
    }
}

/// The folders kept are the ones left in the window when Save is clicked; Cancel, × and Escape
/// keep the folders as they were.
#[test]
fn where_to_look_for_apps_saves_the_folders_left_in_it() {
    let mut panel = Driver::new(Scene::AppFolders, 1000.0, 800.0);
    for folder in ["D:\\Portable\\ArtCraft", "E:\\Apps"] {
        assert!(panel.has(Role::Label, folder), "{folder}: {:?}", panel.names());
    }
    panel.click(Role::Button, "Take it away");
    panel.click(Role::Button, "Save");
    assert_eq!(panel.jobs(), [r#"SetAppFolders(["E:\\Apps"])"#]);
    assert!(panel.dialog().is_none(), "saved, it closes");
    // Every folder taken away: the hub looks only where apps are installed.
    let mut panel = Driver::new(Scene::AppFolders, 480.0, 800.0);
    panel.click(Role::Button, "Take it away");
    panel.click(Role::Button, "Take it away");
    assert!(panel.has(Role::Label, "No folder yet: the hub looks only where apps are installed."));
    panel.click(Role::Button, "Save");
    assert_eq!(panel.jobs(), ["SetAppFolders([])"]);
    for close in ["Cancel", "Close", "Escape"] {
        let mut panel = Driver::new(Scene::AppFolders, 1000.0, 800.0);
        panel.click(Role::Button, "Take it away");
        if close == "Escape" {
            panel.key(egui::Key::Escape, egui::Modifiers::NONE);
        } else {
            panel.click(Role::Button, close);
        }
        assert!(panel.dialog().is_none(), "{close} closes it");
        assert!(panel.jobs().is_empty(), "{close} changes nothing");
    }
}

/// Folders can be dropped on the two windows that list them; a file isn't one, and a folder already
/// there isn't added twice.
#[test]
fn a_folder_dropped_on_a_window_joins_its_list() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let (folder, file) = (here.join("src"), here.join("Cargo.toml"));
    let said = folder.to_string_lossy().into_owned();
    let mut panel = Driver::new(Scene::AppFoldersNone, 1000.0, 800.0);
    panel.drop_paths(&[&file, &folder]);
    panel.drop_paths(&[&folder]);
    assert_eq!(panel.all(Role::Label, &said).len(), 1, "{:?}", panel.names());
    panel.click(Role::Button, "Save");
    assert_eq!(panel.jobs(), [format!("{:?}", Job::SetAppFolders(vec![said.clone()]))]);

    let mut panel = Driver::new(Scene::Files, 1000.0, 800.0);
    panel.drop_paths(&[&file, &folder]);
    panel.drop_paths(&[&folder]);
    assert_eq!(panel.all(Role::Label, &said).len(), 1, "{:?}", panel.names());
    panel.click(Role::Button, "Save");
    let jobs = panel.jobs();
    assert!(matches!(jobs.as_slice(), [one] if one.starts_with("SetRoots") && one.contains(&format!("{said:?}"))), "{jobs:?}");
}

#[test]
fn a_custom_app_needs_a_valid_name_before_it_is_added() {
    let panel = Driver::new(Scene::CustomStart, 1000.0, 800.0);
    assert!(!panel.enabled(Role::Button, "Add and turn on"), "no tool chosen yet");
    let mut panel = Driver::new(Scene::CustomChosen, 1000.0, 800.0);
    assert!(panel.enabled(Role::Button, "Add and turn on"));
    panel.click(Role::TextInput, "chromaforge");
    panel.retype("Bad Id");
    assert!(!panel.enabled(Role::Button, "Add and turn on"), "capitals and spaces aren't a name the AI clients see");
    panel.retype("my-forge");
    assert!(panel.enabled(Role::Button, "Add and turn on"));
    // More options: how to start it.
    panel.click(Role::Button, "More options");
    assert!(panel.has(Role::Label, "Start it like"));
    panel.click(Role::Button, "Add and turn on");
    let jobs = panel.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    for part in [r#"id: "my-forge""#, r#"cli: Some("C:\\Tools\\Chromaforge\\chromaforge-cli.exe")"#, r#"name: Some("Chromaforge")"#] {
        assert!(jobs[0].contains(part), "{part} in {}", jobs[0]);
    }
    assert!(panel.dialog().is_none());
}

#[test]
fn uninstalling_asks_first_and_cancel_changes_nothing() {
    let mut panel = Driver::new(Scene::UninstallConfirm, 1000.0, 800.0);
    panel.click(Role::Button, "Cancel");
    assert!(panel.dialog().is_none());
    assert!(panel.jobs().is_empty());
    // Nothing to remove: only Close.
    let mut panel = Driver::new(Scene::UninstallNothing, 1000.0, 800.0);
    assert!(panel.has(Role::Label, "There is nothing to remove."));
    assert!(!panel.has(Role::Button, "Uninstall"));
    panel.click_after(Role::Button, "Close", "There is nothing to remove.");
    assert!(panel.dialog().is_none());
    assert!(panel.jobs().is_empty());
    // Opened from the menu, it waits for the worker to find out what there is to remove.
    let mut panel = Driver::with(Scene::Menu, 1000.0, 1100.0, |panel| panel.demo = false);
    panel.click(Role::Button, "Uninstall…");
    assert_eq!(panel.jobs(), ["PlanUninstall"]);
    assert!(panel.has(Role::Label, "Working out what to remove…") && !panel.has(Role::Button, "Uninstall"), "{:?}", panel.names());
    lock(&panel.panel.shared).removal = crate::demo::shared(Scene::UninstallConfirm).removal;
    panel.settle();
    assert!(panel.has(Role::Button, "Uninstall") && panel.has(Role::Label, "Here is what happens:"));
    let mut panel = Driver::new(Scene::UninstallConfirm, 480.0, 800.0);
    panel.click(Role::Button, "Uninstall");
    assert_eq!(panel.jobs(), ["Uninstall"]);
    assert_eq!(panel.dialog().as_deref(), Some("Uninstalling Craft MCP Hub…"), "its progress shows");
}

#[test]
fn the_error_window_offers_its_fix_and_diagnose() {
    let mut panel = Driver::new(Scene::Error, 1000.0, 800.0);
    panel.click(Role::Button, "Use port 7811 and turn on");
    assert_eq!(panel.jobs(), [r#"MoveAndTurnOn("photocraft", 7811)"#]);
    assert!(panel.dialog().is_none());
    let mut panel = Driver::new(Scene::Error, 480.0, 800.0);
    panel.click(Role::Link, "Diagnose");
    assert_eq!(panel.dialog().as_deref(), Some("Checking PhotoCraft…"));
    assert_eq!(panel.jobs(), [r#"Diagnose("photocraft")"#]);
    let mut panel = Driver::new(Scene::Error, 1000.0, 800.0);
    panel.click(Role::Button, "Close");
    assert!(panel.dialog().is_none());
    assert!(panel.jobs().is_empty());
}

#[test]
fn diagnose_fixes_what_it_found_and_checks_again() {
    let mut panel = Driver::new(Scene::DiagnoseProblem, 1000.0, 800.0);
    panel.click(Role::Button, "Use port 7812");
    assert_eq!(panel.jobs(), [r#"SetPort("vectorcraft", 7812)"#, r#"Diagnose("vectorcraft")"#]);
    let mut panel = Driver::new(Scene::DiagnoseProblem, 480.0, 800.0);
    panel.click(Role::Link, "Show the full report");
    assert!(panel.names().iter().any(|name| name.starts_with("DIAGNOSIS")), "the report shows");
    panel.click(Role::Button, "Copy report");
    assert!(panel.copied.as_deref().is_some_and(|text| text.starts_with("DIAGNOSIS  VectorCraft")));
    panel.click(Role::Button, "Check again");
    assert_eq!(panel.jobs(), [r#"Diagnose("vectorcraft")"#]);
    // While it checks: nothing to copy or check again yet.
    let panel = Driver::new(Scene::DiagnoseChecking, 1000.0, 800.0);
    assert!(!panel.enabled(Role::Button, "Copy report"));
    assert!(!panel.enabled(Role::Button, "Check again"));
    // Missing from a client: its fix adds it, then it is checked again.
    let mut panel = Driver::new(Scene::DiagnoseClient, 1000.0, 800.0);
    assert!(panel.has(Role::Label, "WordCraft is missing from an assistant"), "{:?}", panel.names());
    panel.click(Role::Button, "Add it");
    assert_eq!(panel.jobs(), [r#"TurnOn("wordcraft")"#, r#"Diagnose("wordcraft")"#]);
    // An app that is off: nothing to fix, and Turn on is the thing to do; then it is checked again.
    let mut panel = Driver::new(Scene::DiagnoseOff, 480.0, 800.0);
    assert!(panel.has(Role::Label, "LightCraft is off"), "{:?}", panel.names());
    assert!(!panel.has(Role::Button, "Add it"), "not being in a client is no problem for an app that is off");
    panel.click(Role::Button, "Turn on");
    assert_eq!(panel.jobs(), [r#"TurnOn("lightcraft")"#, r#"Diagnose("lightcraft")"#]);
    // All well: Close.
    let mut panel = Driver::new(Scene::DiagnoseGood, 1000.0, 800.0);
    assert!(panel.has(Role::Label, "PhotoCraft is working"));
    panel.click_after(Role::Button, "Close", "PhotoCraft is working");
    assert!(panel.dialog().is_none());
}

/// A fork often keeps the name of the tool it comes from: it is added beside the official app, never
/// in its place.
#[test]
fn a_custom_app_never_takes_another_apps_name() {
    let mut panel = Driver::new(Scene::CustomChosen, 1000.0, 900.0);
    let rows = lock(&panel.panel.shared).rows.clone();
    let named = |file: &str| {
        let mut form = CustomForm::default();
        form.choose(std::path::Path::new(file), &rows);
        (form.id, form.name)
    };
    assert_eq!(named("chromaforge-cli.exe"), ("chromaforge".into(), "Chromaforge".into()));
    assert_eq!(named("photocraft-cli.exe"), ("photocraft-2".into(), "Photocraft 2".into()));
    assert_eq!(named("anicraft-cli.exe").0, "anicraft-2", "nor one that isn't installed");
    assert_eq!(named("chroma-live.exe").0, "chroma-live-2", "nor one of an app's window");
    assert_eq!(named("-cli.exe").0, "", "a file without a name has none to give");

    let enabled = |panel: &Driver| !panel.node(Role::Button, "Add and turn on").is_disabled();
    assert!(enabled(&panel));
    for (id, why) in [("photocraft", "PhotoCraft has this name already"), ("chroma-live", "names ending in -live are for the apps' windows")] {
        if let Some(Window::Custom(form)) = &mut panel.panel.window {
            form.id = id.into();
        }
        panel.settle();
        assert!(!enabled(&panel) && panel.has(Role::Label, why), "{id}: {:?}", panel.names());
    }
    // A custom app whose tool is gone is given its new one under the name it has.
    let mut shared = lock(&panel.panel.shared);
    let app = &mut shared.rows.iter_mut().find(|row| row.app.id == "photocraft").unwrap().app;
    (app.origin, app.cli) = (Origin::Custom, None);
    drop(shared);
    if let Some(Window::Custom(form)) = &mut panel.panel.window {
        form.id = "photocraft".into();
    }
    panel.settle();
    assert!(enabled(&panel), "{:?}", panel.names());
}

/// Uninstalling can't be taken up again where it stopped, so the window doesn't close before it is
/// done. Anything else can be asked for again.
#[test]
fn the_window_stays_open_until_the_hub_is_uninstalled() {
    let closing = |scene: Scene, job: Option<Job>| {
        let mut panel = Driver::new(scene, 1000.0, 900.0);
        if let Some(job) = job {
            lock(&panel.panel.shared).ask(job);
        }
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, panel.size)), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        let asked = panel.ctx.clone().run(input, |ctx| panel.panel.draw(ctx)).viewport_output.remove(&egui::ViewportId::ROOT).expect("the window").commands;
        !asked.contains(&egui::ViewportCommand::CancelClose)
    };
    assert!(!closing(Scene::UninstallWorking, Some(Job::Uninstall)));
    assert!(closing(Scene::UninstallDone, None) && closing(Scene::UninstallConfirm, None) && closing(Scene::Main, Some(Job::CheckAll)));
    // A picture of it, or a worker that isn't there: nothing is at it, and waiting would be for ever.
    assert!(closing(Scene::UninstallWorking, None));
}

/// A form whose job can't be done comes back as it was filled in, with the reason; one that was
/// done is gone.
#[test]
fn a_form_that_is_refused_comes_back_as_it_was_filled_in() {
    let forms = [
        (Scene::CustomChosen, "Add and turn on", "Add a custom app"),
        (Scene::Files, "Save", "Files PhotoCraft may use"),
        (Scene::AppFolders, "Save", "Where to look for apps"),
    ];
    for (scene, button, title) in forms {
        for width in [480.0, 1000.0] {
            let mut panel = Driver::new(scene, width, 900.0);
            if let Some(Window::Custom(form)) = &mut panel.panel.window {
                (form.name, form.settings) = ("My own".into(), "D:\\Settings".into());
            }
            panel.click(Role::Button, button);
            assert!(!panel.has(Role::Label, title), "{scene:?}: out of the way while its job runs");
            let job = panel.jobs.try_recv().expect("the job");
            // The worker says it couldn't be done.
            let fails = |panel: &mut Driver, job: &Job| {
                let mut shared = lock(&panel.panel.shared);
                shared.over(job);
                let failure = Failure {
                    title: "It couldn't be done".into(),
                    text: "There is no such folder.".into(),
                    in_part: false,
                    app: None,
                    fix: None,
                    job: Some(job.clone()),
                };
                shared.failed("It couldn't be done.".into(), failure);
                drop(shared);
                panel.settle();
            };
            fails(&mut panel, &job);
            assert!(panel.has(Role::Label, title) && panel.has(Role::Label, "There is no such folder."), "{scene:?} at {width}: {:?}", panel.names());
            assert!(lock(&panel.panel.shared).failure.is_none(), "{scene:?}: said in one window");
            if let Some(Window::Custom(form)) = &panel.panel.window {
                assert_eq!((form.id.as_str(), form.name.as_str(), form.settings.as_str()), ("chromaforge", "My own", "D:\\Settings"));
            }
            // Asked for again, it is done: the form is gone, and so is the reason.
            panel.click(Role::Button, button);
            assert_eq!(panel.jobs(), [format!("{job:?}")], "{scene:?}");
            assert!(panel.panel.window.is_none() && panel.panel.sent.is_none() && panel.panel.refused.is_none(), "{scene:?}");
        }
    }
    // Added, but not turned on: the app is there now, and the window with the fix says why.
    let mut panel = Driver::new(Scene::CustomChosen, 1000.0, 900.0);
    panel.click(Role::Button, "Add and turn on");
    let job = panel.jobs.try_recv().expect("the job");
    {
        let mut shared = lock(&panel.panel.shared);
        shared.over(&job);
        let failure = Failure {
            title: "Its port is taken".into(),
            text: "Another program has it.".into(),
            in_part: true,
            app: Some("chromaforge".into()),
            fix: None,
            job: Some(job),
        };
        shared.failed("Its port is taken.".into(), failure);
    }
    panel.settle();
    assert!(panel.panel.window.is_none() && panel.has(Role::Label, "Its port is taken"), "{:?}", panel.names());
}
