//! The overview: its cards, notes, notices and menus, and the first run.

use super::*;

#[test]
fn the_tabs_switch_between_overview_and_details() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Main, width, 900.0);
        panel.click(Role::Button, "Details");
        assert!(panel.panel.tab == Tab::Details, "at {width}");
        assert!(panel.listed().len() >= 8, "at {width}: {:?}", panel.listed());
        assert!(panel.ticked(Role::Button, "Details"));
        panel.click(Role::Button, "Overview");
        assert!(panel.panel.tab == Tab::Overview, "at {width}");
    }
}

#[test]
fn a_card_opens_its_app_in_the_details_even_when_the_filters_hid_it() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::with(Scene::Main, width, 900.0, |panel| panel.details_show = vec![model::Show::Off]);
        panel.click(Role::Button, "SolidCraft");
        assert!(panel.panel.tab == Tab::Details, "at {width}");
        assert!(panel.panel.details_show.is_empty(), "the filters let it show");
        assert!(panel.listed().contains(&"SolidCraft".to_string()), "at {width}: {:?}", panel.listed());
        assert!(panel.jobs().is_empty());
    }
}

#[test]
fn a_problem_card_s_button_fixes_its_problem_and_nothing_else() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Main, width, 1200.0);
        for (button, job) in [("Add to Codex", r#"TurnOn("wordcraft")"#), ("Restart", r#"Restart("pdfcraft")"#)] {
            panel.click(Role::Button, button);
            assert_eq!(panel.jobs(), [job], "at {width}");
        }
        // The click was the button's, not the card's.
        assert!(panel.panel.tab == Tab::Overview, "at {width}");
    }
}

/// Apps uninstalled after they were added: one no AI client has any more waits with the apps not
/// installed, on the overview and in the Details; one Claude Desktop still has is something to
/// fix, from its card or its menu.
#[test]
fn an_uninstalled_app_waits_with_the_apps_not_installed_unless_a_client_still_has_it() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Uninstalled, width, 1400.0);
        let names = panel.names();
        assert!(!names.iter().any(|name| name == "CADCraft"), "at {width}: {names:?}");
        assert!(names.iter().any(|name| name == "Not installed (3)"), "at {width}: {names:?}");
        panel.click(Role::Button, "Turn off");
        assert_eq!(panel.jobs(), [r#"TurnOff("texturecraft")"#], "at {width}");
        assert!(panel.panel.tab == Tab::Overview, "the click was the button's, at {width}");

        panel.click(Role::Button, "Details");
        let listed = panel.listed();
        assert!(listed.contains(&"TextureCraft".to_string()) && !listed.contains(&"CADCraft".to_string()), "at {width}: {listed:?}");
        panel.click(Role::Button, "More: TextureCraft");
        assert!(panel.menu_open(), "at {width}");
        assert!(!panel.names().iter().any(|name| name == "Turn on"), "at {width}");
        panel.click(Role::Button, "Turn off");
        assert_eq!(panel.jobs(), [r#"TurnOff("texturecraft")"#], "at {width}");
    }
}

/// A custom app whose tool is gone (its fork rebuilt elsewhere, or deleted) waits there too, but no
/// launcher brings it back: the Details still list it, to take it out of the hub.
#[test]
fn a_custom_app_whose_tool_is_gone_can_be_removed() {
    for (width, others) in [(480.0, true), (1000.0, true), (1000.0, false)] {
        let gone = |panel: &mut Panel| {
            let mut shared = lock(&panel.shared);
            let row = shared.rows.iter_mut().find(|row| row.app.id == "cadcraft").expect("CADCraft was uninstalled");
            (row.app.id, row.app.name, row.app.tagline) = ("chromaforge".into(), "Chromaforge".into(), String::new());
            (row.app.origin, row.app.cli) = (Origin::Custom, None);
            if !others {
                shared.rows.retain(|row| row.app.id == "chromaforge");
            }
        };
        let mut panel = Driver::with(Scene::Uninstalled, width, 1400.0, gone);
        let heading = if others { "Not installed (3)" } else { "Not installed (1)" };
        panel.click(Role::Button, heading);
        assert!(panel.has(Role::Label, "Chromaforge"), "no loose dot after its name, at {width}: {:?}", panel.names());
        panel.click(Role::Button, "Details");
        assert!(panel.listed().contains(&"Chromaforge".to_string()), "at {width}: {:?}", panel.listed());
        panel.click(Role::Button, "More: Chromaforge");
        assert!(!panel.enabled(Role::Button, "Turn on"), "at {width}: there is nothing to run");
        panel.click(Role::Button, "Remove from the hub");
        assert_eq!(panel.jobs(), [r#"Remove("chromaforge")"#], "at {width}");
    }
}

#[test]
fn the_waiting_apps_buttons_do_what_they_say() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Main, width, 1400.0);
        for (button, job) in [("Turn off", r#"TurnOff("vectorcraft")"#), ("Turn on", r#"TurnOn("lightcraft")"#), ("Add", r#"Add("gridcraft")"#)] {
            panel.click(Role::Button, button);
            assert_eq!(panel.jobs(), [job], "at {width}");
        }
        assert!(panel.panel.tab == Tab::Overview);
    }
}

#[test]
fn a_library_is_released_from_its_card() {
    let mut panel = Driver::new(Scene::Many, 1000.0, 1400.0);
    panel.click(Role::Button, "Release");
    assert_eq!(panel.jobs(), [r#"CloseLibrary("lightcraft")"#]);
}

#[test]
fn an_assistant_s_menu_takes_the_apps_out_of_it() {
    // On the map, and in the list of a narrow window.
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Main, width, 900.0);
        panel.click(Role::Button, "Codex");
        assert!(panel.menu_open(), "at {width}");
        assert!(panel.has(Role::Label, "Working in SolidCraft; used PhotoCraft recently."), "{:?}", panel.names());
        panel.click(Role::Button, "Take the apps out of Codex");
        assert_eq!(panel.jobs(), [r#"SetClient("codex", false)"#], "at {width}");
        assert!(!panel.menu_open());
        // A second click on it closes its menu again.
        panel.click(Role::Button, "Codex");
        panel.click(Role::Button, "Codex");
        assert!(!panel.menu_open(), "at {width}");
    }
}

/// An assistant's lines stand out on the map while the pointer is over it, and while its menu is
/// open, wherever the pointer goes.
#[test]
fn an_assistant_s_lines_stand_out_while_its_menu_is_open() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 900.0);
    let codex = panel.find(Role::Button, "Codex").expect("on the map");
    let other = panel.find(Role::Button, "Claude Code").expect("on the map");
    let away = pos2(980.0, 880.0);
    panel.pointer_at(codex);
    assert_eq!(panel.panel.focus.as_deref(), Some("codex"));
    panel.pointer_at(away);
    assert_eq!(panel.panel.focus, None);

    panel.click_at(codex);
    for at in [away, other] {
        panel.pointer_at(at);
        assert!(panel.menu_open());
        assert_eq!(panel.panel.focus.as_deref(), Some("codex"), "with the pointer at {at:?}");
    }
    panel.pointer_at(away);
    panel.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(panel.panel.focus, None, "closed, no assistant's stand out");

    // The picture of an assistant's menu shows it.
    assert_eq!(Driver::new(Scene::Assistant, 1000.0, 900.0).panel.focus.as_deref(), Some("claude-code"));
}

#[test]
fn adding_an_assistant_registers_the_apps_with_it() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Main, width, 900.0);
        panel.click(Role::Link, "+ Add an assistant");
        assert!(panel.menu_open(), "at {width}");
        panel.click(Role::Button, "VS Code");
        assert_eq!(panel.jobs(), [r#"SetClient("vscode", true)"#], "at {width}");
        // Another assistant: what to ask it is copied, and the note says so.
        panel.click(Role::Link, "+ Add an assistant");
        panel.click(Role::Button, "Another assistant…");
        assert_eq!(panel.copied.as_deref(), Some("Run `crafthub guide` and set Craft MCP Hub up for yourself."));
        assert!(lock(&panel.panel.shared).note.as_ref().is_some_and(|note| note.text == "Copied what to ask your AI."));
    }
}

#[test]
fn the_apps_not_installed_unfold_and_their_list_refreshes() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 1400.0);
    let fold = panel.names().into_iter().find(|name| name.starts_with("Not installed (")).expect("the fold");
    assert!(!panel.ticked(Role::Button, &fold));
    panel.click(Role::Button, &fold);
    assert!(panel.panel.absent_open);
    let absent: Vec<String> = {
        let shared = lock(&panel.panel.shared);
        model::overview(&shared.rows, &shared.clients).not_installed.into_iter().map(|(name, _)| format!("{name} · ")).collect()
    };
    assert!(absent.len() > 3, "{absent:?}");
    let shown = |panel: &Driver| {
        let labels = panel.nodes.iter().filter(|(_, node)| node.role() == Role::Label).filter_map(|(_, node)| Driver::name(node));
        labels.filter(|name| absent.iter().any(|start| name.starts_with(start))).count()
    };
    assert_eq!(shown(&panel), 3, "three at first");
    let more = panel.names().into_iter().find(|name| name.starts_with("and ") && name.ends_with(" more")).expect("and more");
    panel.click(Role::Link, &more);
    assert!(shown(&panel) > 3);
    panel.click(Role::Link, "Refresh the list");
    assert_eq!(panel.jobs(), ["UpdateCatalog"]);
}

#[test]
fn the_update_notice_copies_the_command_and_waits_for_later() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Main, width, 900.0);
        panel.click(Role::Link, "Copy the update command");
        assert_eq!(panel.copied.as_deref(), Some(update_check::how_to_update()), "at {width}");
        panel.click(Role::Link, "See what's new");
        assert_eq!(panel.opened, [update_check::RELEASES_URL.to_string()]);
        panel.click(Role::Link, "Later");
        assert!(!panel.has(Role::Link, "Later"), "the notice went away");
    }
}

/// The overview at every width, not only the sweep's: words that give way to links (the update
/// notice's, the hint by the apps that aren't installed) do so exactly when they don't fit beside
/// them, so they never run under them on the way.
fn the_overview_fits_at_every_width() {
    for width in (480..=1400).step_by(10).map(|width| width as f32) {
        let panel = Driver::new(Scene::Main, width, 1400.0);
        let covered = overlaps(&panel.panel_widgets());
        assert!(covered.is_empty(), "at {width}: {covered:?}");
        if width >= 1000.0 {
            // With room, the notice's links stay on its line, at the right.
            let title = panel.bounds(Role::Label, &tr!("Craft MCP Hub {version} is available", version = "0.7.0")).expect("the notice");
            let later = panel.bounds(Role::Link, &tr!("Later")).expect("Later");
            assert!((later.y0 - title.y0).abs() < 6.0, "at {width}: Later at {later:?}, the notice at {title:?}");
        }
    }
}

#[test]
fn no_words_run_under_links_at_any_width() {
    the_overview_fits_at_every_width();
}

#[test]
fn no_words_run_under_links_at_any_width_in_italian() {
    alone("overview::no_words_run_under_links_at_any_width_in_italian", "it", the_overview_fits_at_every_width);
}

/// In a low window the band leaves most of it to the apps: it ends in the window's top half, and
/// the tabs and the menu are still there.
fn the_band_leaves_room_in_a_small_window() {
    for (width, height) in [(480.0, 320.0), (600.0, 360.0), (760.0, 400.0)] {
        let panel = Driver::new(Scene::Main, width, height);
        // The update notice is the first thing under the band: its words start 28 points below it
        // (20 of the body's margin, 8 of the notice's).
        let notice = panel.bounds(Role::Label, &tr!("Craft MCP Hub {version} is available", version = "0.7.0")).expect("the update notice");
        let band = notice.y0 - 28.0;
        assert!(band < f64::from(height) / 2.0, "at {width}×{height} the band reaches {band:.0}");
        for tab in [tr!("Overview"), tr!("Details")] {
            assert!(panel.names().contains(&tab), "at {width}×{height}: {tab}");
        }
        assert!(panel.has(Role::Button, &tr!("More")), "at {width}×{height}: the hub's menu");
    }
}

#[test]
fn the_band_leaves_room_in_a_small_window_in_english() {
    the_band_leaves_room_in_a_small_window();
}

#[test]
fn the_band_leaves_room_in_a_small_window_in_italian() {
    alone("overview::the_band_leaves_room_in_a_small_window_in_italian", "it", the_band_leaves_room_in_a_small_window);
}

#[test]
fn the_hub_menu_acts_on_every_app() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 900.0);
    for (item, job) in [("Set up new apps (1)", "SetUpNew"), ("Turn all on", "AllOn"), ("Turn all off", "AllOff"), ("Check all", "CheckAll")] {
        panel.click(Role::Button, "More");
        assert!(panel.menu_open());
        panel.click(Role::Button, item);
        assert!(!panel.menu_open(), "{item} closed the menu");
        assert_eq!(panel.jobs(), [job]);
    }
    // The theme: kept, and the panel changes at once.
    panel.click(Role::Button, "More");
    panel.click(Role::Button, "Dark");
    assert_eq!(panel.jobs(), ["SetTheme(Some(Dark))"]);
    assert_eq!(panel.ctx.theme(), egui::Theme::Dark);
    panel.click(Role::Button, "More");
    panel.click(Role::Button, "As the system");
    assert_eq!(panel.jobs(), ["SetTheme(None)"]);
    // A custom app: its window.
    panel.click(Role::Button, "More");
    panel.click(Role::Button, "Add a custom app…");
    assert_eq!(panel.dialog().as_deref(), Some("Add a custom app"));
}

#[test]
fn the_hub_menu_switches_the_panel_to_italian() {
    alone("overview::the_hub_menu_switches_the_panel_to_italian", "", || {
        let mut panel = Driver::new(Scene::Main, 1000.0, 900.0);
        panel.click(Role::Button, "More");
        panel.click(Role::Button, "Italiano");
        assert_eq!(panel.jobs(), [r#"SetLanguage("it")"#]);
        assert!(panel.has(Role::Button, "Panoramica") && panel.has(Role::Button, "Dettagli"), "{:?}", panel.names());
    });
}

#[test]
fn the_first_run_sets_everything_up_in_one_go() {
    let mut panel = Driver::new(Scene::FirstRunFound, 1000.0, 900.0);
    panel.click(Role::Button, "Set up everything");
    assert_eq!(panel.jobs(), ["SetUpNew"]);
    let mut panel = Driver::new(Scene::FirstRunNone, 1000.0, 900.0);
    panel.click(Role::Button, "Look again");
    assert_eq!(panel.jobs(), ["LookAgain"]);
    panel.click(Role::Button, "Get the ArtCraft launcher");
    assert_eq!(panel.opened.len(), 1);
}

#[test]
fn while_the_hub_works_its_buttons_wait() {
    let mut panel = Driver::new(Scene::FeedbackWorking, 1000.0, 1200.0);
    assert!(panel.has(Role::Label, "Turning on GridCraft…"), "{:?}", panel.names());
    assert!(panel.has(Role::Label, "1 of 2"));
    for button in ["Turn on", "Turn off"] {
        assert!(!panel.enabled(Role::Button, button), "{button} waits");
        panel.click(Role::Button, button);
    }
    panel.click(Role::Button, "More");
    assert!(!panel.enabled(Role::Button, "Turn all on"));
    panel.click(Role::Button, "Turn all on");
    assert!(panel.jobs().is_empty(), "nothing was asked while it works");

    // On the cards with a problem or a library, in the Details, and in the window that says what
    // went wrong: what starts a job waits for the one under way, whatever app that is on.
    let busy = |panel: &mut Panel| lock(&panel.shared).ask(Job::LookAgain);
    let waits = |scene: Scene, buttons: &[&str]| {
        for width in [480.0, 1000.0] {
            let panel = Driver::with(scene, width, 1400.0, busy);
            for button in buttons {
                let every = panel.nodes.iter().map(|(_, node)| node).filter(|node| node.role() == Role::Button && Driver::name(node) == Some(button));
                let free = every.clone().filter(|node| !node.is_disabled()).count();
                assert!(every.count() > 0 && free == 0, "{button} in {scene:?} at {width}: {free} don't wait");
            }
        }
    };
    waits(Scene::Main, &["Restart", "Add to Codex", "Turn on", "Turn off", "Add"]);
    waits(Scene::Many, &["Release"]);
    waits(Scene::Details, &["Change…", "More: PhotoCraft", "More: FigCraft Live"]);
    waits(Scene::Error, &["Use port 7811 and turn on"]);
    for field in ["7801", "7802"] {
        assert!(!Driver::with(Scene::Details, 1000.0, 1400.0, busy).enabled(Role::TextInput, field), "the port {field} waits");
    }
}

/// The worker gets to a job once it has seen how the apps are, which can take seconds: what was
/// clicked says so at once, and a second click on it isn't a second job.
#[test]
fn a_button_clicked_twice_asks_for_one_job() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 1200.0);
    let restart = panel.find(Role::Button, "Restart").expect("PdfCraft's fix");
    panel.frame(vec![egui::Event::PointerMoved(restart)]);
    panel.press(restart);
    panel.press(restart);
    panel.settle();
    assert!(panel.has(Role::Label, "Restarting PdfCraft…"), "{:?}", panel.names());
    assert!(!panel.has(Role::Button, "Restart"), "its card shows what is being done instead");
    assert_eq!(panel.jobs(), [r#"Restart("pdfcraft")"#]);
    assert!(panel.has(Role::Button, "Restart"), "over, it is there again");

    // The same job from two places: once. Another one: after it.
    for job in [Job::Restart("pdfcraft".into()), Job::Diagnose("pdfcraft".into()), Job::Restart("pdfcraft".into())] {
        panel.panel.send(job);
    }
    assert_eq!(panel.jobs(), [r#"Restart("pdfcraft")"#, r#"Diagnose("pdfcraft")"#]);
    // What is over at once is always kept, so the last choice stays.
    for theme in [Some(Theme::Dark), None, Some(Theme::Dark)] {
        panel.panel.send(Job::SetTheme(theme));
    }
    assert!(!panel.names().iter().any(|name| name.ends_with('…') && name.starts_with("Restarting")));
    assert_eq!(panel.jobs().len(), 3);
}

/// A job on an app's window is seen on the app's card, and one on every app says from the start
/// whose turn it is.
#[test]
fn a_card_shows_the_job_on_its_window() {
    let mut panel = Driver::new(Scene::Many, 1000.0, 1200.0);
    panel.click(Role::Button, "Restart");
    assert!(panel.has(Role::Label, "Restarting FigCraft Live…"), "{:?}", panel.names());
    assert!(!panel.has(Role::Button, "Restart"), "FigCraft's card shows what is being done instead");
    assert_eq!(panel.jobs(), [r#"Restart("figcraft-live")"#]);

    let mut panel = Driver::new(Scene::Main, 1000.0, 1200.0);
    panel.panel.send(Job::CheckAll);
    panel.settle();
    let busy = lock(&panel.panel.shared).busy.clone().expect("asked for");
    let on = lock(&panel.panel.shared).rows.iter().filter(|row| row.state.is_on()).count();
    assert_eq!(busy.step, Some((1, on)));
    assert!(panel.has(Role::Label, &format!("1 of {on}")), "{:?}", panel.names());
}

#[test]
fn the_note_after_a_problem_leads_to_the_diagnosis_and_can_be_put_away() {
    let mut panel = Driver::new(Scene::FeedbackProblem, 1000.0, 900.0);
    panel.click(Role::Link, "See what's wrong");
    assert_eq!(panel.dialog().as_deref(), Some("Checking VectorCraft…"));
    assert_eq!(panel.jobs(), [r#"Diagnose("vectorcraft")"#]);
    let mut panel = Driver::new(Scene::FeedbackProblem, 1000.0, 900.0);
    panel.click(Role::Button, "Close");
    assert!(lock(&panel.panel.shared).note.is_none());
}

/// What Check all found shows on the card of every app it checked: in use or not, and when it is the
/// app's window that doesn't answer.
#[test]
fn a_check_shows_on_every_card() {
    for width in [480.0, 1000.0] {
        // Nobody uses these apps.
        let panel = Driver::new(Scene::Rows1, width, 1400.0);
        assert_eq!(panel.said_of("PhotoCraft"), "24 tools, 180 ms", "at {width}");
        assert_eq!(panel.said_of("VectorCraft"), "no answer in 10 s", "at {width}");
        assert_eq!(panel.said_of("PdfCraft"), "Ready", "one that wasn't checked says its state, at {width}");
        // FigCraft answers, its window doesn't.
        let checked = |panel: &mut Panel| {
            let mut shared = lock(&panel.shared);
            for (id, ok, short) in [("figcraft", true, "24 tools, 90 ms"), ("figcraft-live", false, "no answer in 10 s"), ("photocraft-live", true, "ok")] {
                shared.checks.insert(id.into(), CheckResult { ok, short: short.into(), text: String::new(), at: Instant::now() });
            }
        };
        let panel = Driver::with(Scene::Main, width, 1400.0, checked);
        assert_eq!(panel.said_of("FigCraft"), "no answer in 10 s, in its window", "at {width}");
        assert_eq!(panel.said_of("PhotoCraft"), "ok", "its window was checked, at {width}");
        assert_eq!(panel.said_of("WordCraft"), "Not added to Codex yet", "at {width}");
    }
}

/// An assistant whose settings can't be read is something that needs the person, wherever the
/// panel says what does.
#[test]
fn an_assistant_that_cant_be_read_needs_you() {
    for width in [480.0, 1000.0] {
        let panel = Driver::new(Scene::ClientsUnread, width, 900.0);
        let said = |name: &String| {
            name.contains("The settings of Claude Desktop can't be read: look at ")
                && name.contains("claude_desktop_config.json. ")
                && name.contains("WordCraft isn't added to Codex yet")
        };
        assert!(panel.names().iter().any(said), "at {width}: {:?}", panel.names());
    }
    let panel = Driver::with(Scene::FirstRunFound, 1000.0, 900.0, |panel| lock(&panel.shared).clients[0].unread = Some("settings.json".into()));
    assert!(panel.names().iter().any(|name| name.starts_with("The settings of ") && name.contains("Set them all up")), "{:?}", panel.names());
}

/// The language menu follows the folder people put languages in, and says which file has a mistake
/// and where.
#[test]
fn the_language_menu_says_which_file_is_broken() {
    let mut panel = Driver::new(Scene::Menu, 1000.0, 1100.0);
    let broken = Some(lang::Broken { line: 12, why: "invalid basic string".into() });
    let found = lang::Language { code: "de".into(), name: "de".into(), broken };
    lock(&panel.panel.shared).languages.push(found);
    panel.settle();
    assert!(panel.node(Role::Button, "de").is_disabled(), "{:?}", panel.names());
    assert_eq!(panel.said_of("de"), "its file has a mistake on line 12");
    assert!(!panel.node(Role::Button, "Italiano").is_disabled());
    panel.click(Role::Button, "Another language…");
    assert_eq!(panel.jobs(), ["OpenLanguageFolder"]);
}

/// A note that names many apps goes over several lines instead of past the window's edges.
#[test]
fn a_long_note_stays_in_the_window() {
    let said = "PhotoCraft, VectorCraft, FigCraft, WordCraft, SolidCraft, PdfCraft, LightCraft, FilmCraft and SoundCraft don't answer.";
    for width in [480.0, 1000.0] {
        let panel = Driver::with(Scene::Main, width, 900.0, |panel| lock(&panel.shared).say(Note::problem(said, "See what's wrong", Link::Error)));
        let note = panel.bounds(Role::Label, said).expect("the note");
        assert!(note.x0 >= 0.0 && note.x1 <= f64::from(width), "at {width}: {note:?}");
        assert!(panel.has(Role::Link, "See what's wrong") && panel.has(Role::Button, "Close"));
    }
}

/// A note goes by itself after a while, and the same words said again show again: someone who does
/// a thing twice is told twice.
#[test]
fn the_same_note_shows_each_time_it_is_said() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 900.0);
    for time in ["first", "second"] {
        panel.click(Role::Link, "Copy the update command");
        assert!(panel.has(Role::Label, "Update command copied."), "the {time} time: {:?}", panel.names());
        lock(&panel.panel.shared).note.as_mut().expect("the note").at -= NOTE_LASTS;
        panel.settle();
        assert!(!panel.has(Role::Label, "Update command copied."), "gone after a while, the {time} time");
    }
}
