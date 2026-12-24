//! The details: their filters, their search, and what is done with an app there.

use super::*;

#[test]
fn the_state_menu_filters_the_details_and_stays_open_while_ticking() {
    let mut panel = Driver::new(Scene::Details, 1000.0, 900.0);
    let every = panel.listed();
    assert!(every.len() >= 8, "{every:?}");
    panel.click(Role::ComboBox, "State");
    assert!(panel.has(Role::CheckBox, "Turned off"), "the menu opened: {:?}", panel.names());
    panel.click(Role::CheckBox, "Turned off");
    assert!(panel.ticked(Role::CheckBox, "Turned off"));
    assert_eq!(panel.listed(), ["LightCraft"]);
    // Still open: another one ticked adds its apps.
    panel.click(Role::CheckBox, "Not added yet");
    assert_eq!(panel.listed(), ["GridCraft", "LightCraft"]);
    assert!(panel.has(Role::ComboBox, "Turned off +1"), "{:?}", panel.names());
    // Ticked again, it goes.
    panel.click(Role::CheckBox, "Turned off");
    assert_eq!(panel.listed(), ["GridCraft"]);
    assert!(panel.has(Role::ComboBox, "Not added yet"));
    // A click outside closes it, and keeps the filter.
    panel.click_at(pos2(500.0, 880.0));
    assert!(!panel.menu_open(), "the menu closed");
    assert_eq!(panel.listed(), ["GridCraft"]);
    // Clear the filter: every app again.
    panel.click(Role::ComboBox, "Not added yet");
    panel.click(Role::Button, "Clear the filter");
    assert_eq!(panel.listed(), every);
    assert!(panel.has(Role::ComboBox, "State"));
}

#[test]
fn the_assistants_menu_shows_the_apps_each_used() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Details, width, 900.0);
        panel.click(Role::ComboBox, "Assistants");
        panel.click(Role::CheckBox, "Codex");
        assert_eq!(panel.listed(), ["PhotoCraft", "SolidCraft"], "at {width}");
        assert!(panel.has(Role::ComboBox, "Codex"));
        panel.click(Role::CheckBox, "Claude Desktop");
        let both = panel.listed();
        assert!(both.contains(&"PhotoCraft".to_string()) && both.contains(&"SolidCraft".to_string()) && both.len() > 2, "{both:?}");
        assert!(panel.has(Role::ComboBox, "Codex +1"), "{:?}", panel.names());
    }
}

#[test]
fn the_search_finds_apps_as_you_type_and_its_cross_clears_it() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Details, width, 900.0);
        let every = panel.listed();
        let search = panel.search();
        panel.click_at(search);
        panel.type_text("vector");
        assert_eq!(panel.listed(), ["VectorCraft"], "at {width}");
        panel.type_text("zzz");
        assert!(panel.listed().is_empty());
        assert!(panel.has(Role::Label, "No app matches."));
        panel.click(Role::Button, "Clear the search");
        assert_eq!(panel.listed(), every);
        // Show every app, from the empty list, clears every filter.
        panel.click_at(search);
        panel.type_text("zzz");
        panel.click(Role::Link, "Show every app");
        assert_eq!(panel.listed(), every);
    }
}

/// In Italian the apps are described in Italian, and the search finds them by either language.
#[test]
fn the_details_describe_the_apps_in_the_panel_s_language() {
    alone("details::the_details_describe_the_apps_in_the_panel_s_language", "it", || {
        let mut panel = Driver::new(Scene::Details, 1000.0, 900.0);
        assert!(panel.has(Role::Label, "Design di interfacce e prototipi"), "{:?}", panel.names());
        assert!(!panel.has(Role::Label, "Interface design and prototyping"));
        let search = panel.search();
        for words in ["prototipi", "prototyping"] {
            panel.click_at(search);
            panel.type_text(words);
            let listed = panel.listed();
            assert!(!listed.is_empty() && listed.iter().all(|name| name == "FigCraft"), "{words}: {listed:?}");
            panel.click(Role::Button, &tr!("Clear the search"));
        }
    });
}

#[test]
fn the_port_field_moves_an_app_to_the_port_typed() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Details, width, 1400.0);
        panel.click(Role::TextInput, "7801");
        panel.retype("78a99");
        panel.key(egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(panel.jobs(), [r#"SetPort("photocraft", 7899)"#], "at {width}, letters are left out");
        // Escape: nothing changes.
        panel.click(Role::TextInput, "7802");
        panel.retype("7000");
        panel.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(panel.jobs().is_empty(), "at {width}");
        // More than a port can be: said, and nothing changes. An empty field is a change of mind.
        for (typed, said) in [("78201", true), ("", false)] {
            panel.click(Role::TextInput, "7802");
            panel.key(egui::Key::A, egui::Modifiers::COMMAND);
            panel.key(egui::Key::Backspace, egui::Modifiers::NONE);
            if !typed.is_empty() {
                panel.type_text(typed);
            }
            panel.key(egui::Key::Enter, egui::Modifiers::NONE);
            assert!(panel.jobs().is_empty(), "{typed:?} at {width}");
            assert_eq!(panel.has(Role::Label, "Ports go up to 65535."), said, "{typed:?} at {width}: {:?}", panel.names());
            lock(&panel.panel.shared).note = None;
        }
        // The same port: nothing to do.
        panel.click(Role::TextInput, "7806");
        panel.retype("7806");
        panel.key(egui::Key::Enter, egui::Modifiers::NONE);
        assert!(panel.jobs().is_empty(), "at {width}");
    }
}

/// A job that starts while a port is being typed (another app's turn in Check all) makes the field
/// wait: the digits typed so far are no port to move to, and are there to go on with once it is over.
#[test]
fn a_port_half_typed_waits_for_the_job_under_way() {
    let mut panel = Driver::new(Scene::Details, 1000.0, 1400.0);
    panel.click(Role::TextInput, "7801");
    panel.retype("78");
    lock(&panel.panel.shared).ask(Job::CheckAll);
    panel.settle();
    assert!(!panel.enabled(Role::TextInput, "78"), "the field waits, with what was typed: {:?}", panel.names());
    lock(&panel.panel.shared).over(&Job::CheckAll);
    panel.settle();
    assert!(panel.jobs().is_empty(), "nothing was asked for");
    panel.type_text("35");
    panel.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(panel.jobs(), [r#"SetPort("photocraft", 7835)"#], "typing goes on where it was");

    // Left for another field meanwhile, it shows the app's port again.
    let mut panel = Driver::new(Scene::Details, 1000.0, 1400.0);
    panel.click(Role::TextInput, "7801");
    panel.retype("78");
    lock(&panel.panel.shared).ask(Job::CheckAll);
    panel.settle();
    let search = panel.search();
    panel.click_at(search);
    lock(&panel.panel.shared).over(&Job::CheckAll);
    panel.settle();
    assert!(panel.has(Role::TextInput, "7801") && panel.jobs().is_empty(), "{:?}", panel.names());
}

/// The apps come and go every couple of seconds while something is typed or clicked: the focus and
/// the click stay with their app, not with the place it had in the list.
#[test]
fn the_focus_and_a_click_stay_with_their_app_when_the_list_changes() {
    let gone = |panel: &mut Driver, id: &str| lock(&panel.panel.shared).rows.retain(|row| row.app.base_id() != id);
    for width in [480.0, 1000.0] {
        // SolidCraft's port is being typed when PhotoCraft, listed above it, goes.
        let mut panel = Driver::new(Scene::Details, width, 1400.0);
        let port = lock(&panel.panel.shared).rows.iter().find(|row| row.app.id == "solidcraft").map(|row| row.app.port.to_string()).expect("SolidCraft");
        panel.click(Role::TextInput, &port);
        panel.retype("79");
        gone(&mut panel, "photocraft");
        panel.settle();
        panel.type_text("05");
        panel.key(egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(panel.jobs(), [r#"SetPort("solidcraft", 7905)"#], "at {width}");
    }
    // The button goes down on one app and up after another took its place: nothing is turned on.
    let two_off = |panel: &mut Panel| {
        for row in lock(&panel.shared).rows.iter_mut().filter(|row| row.app.id == "gridcraft") {
            (row.app.configured, row.state.kind) = (true, crafthub::hub::StateKind::Off);
        }
    };
    let mut panel = Driver::with(Scene::Main, 1000.0, 1200.0, two_off);
    let turn_on = panel.find(Role::Button, "Turn on").expect("GridCraft's");
    let button = |pressed| egui::Event::PointerButton { pos: turn_on, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    panel.frame(vec![egui::Event::PointerMoved(turn_on)]);
    panel.frame(vec![button(true)]);
    gone(&mut panel, "gridcraft");
    panel.frame(Vec::new());
    panel.frame(vec![button(false)]);
    panel.settle();
    assert_eq!(panel.find(Role::Button, "Turn on"), Some(turn_on), "LightCraft is where GridCraft was");
    assert!(panel.jobs().is_empty(), "and wasn't turned on");
}

#[test]
fn an_app_s_menu_offers_every_action_for_it() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Details, width, 1400.0);
        for (item, job) in [
            ("Turn off", r#"TurnOff("photocraft")"#),
            ("Restart", r#"Restart("photocraft")"#),
            ("Add to every AI assistant", r#"TurnOn("photocraft")"#),
            ("Also with the app open", r#"TurnOn("photocraft-live")"#),
        ] {
            panel.click(Role::Button, "More: PhotoCraft");
            assert!(panel.menu_open(), "at {width}");
            panel.click(Role::Button, item);
            assert_eq!(panel.jobs(), [job], "{item} at {width}");
        }
        // An app of the catalog can't be removed; an app's window can.
        panel.click(Role::Button, "More: PhotoCraft");
        assert!(!panel.enabled(Role::Button, "Remove from the hub"));
        panel.click(Role::Button, "Remove from the hub");
        assert!(panel.jobs().is_empty());
        panel.key(egui::Key::Escape, egui::Modifiers::NONE);
        panel.click(Role::Button, "More: FigCraft Live");
        panel.click(Role::Button, "Remove from the hub");
        assert_eq!(panel.jobs(), [r#"Remove("figcraft-live")"#], "at {width}");
        // An app that is off turns on; one not added is added.
        for (app, item, job) in [("LightCraft", "Turn on", r#"TurnOn("lightcraft")"#), ("GridCraft", "Add", r#"Add("gridcraft")"#)] {
            panel.click(Role::Button, &format!("More: {app}"));
            panel.click(Role::Button, item);
            assert_eq!(panel.jobs(), [job], "at {width}");
        }
        // Diagnose opens its window, and starts the checks.
        panel.click(Role::Button, "More: PhotoCraft");
        panel.click(Role::Button, "Diagnose");
        assert_eq!(panel.dialog().as_deref(), Some("Checking PhotoCraft…"));
        assert_eq!(panel.jobs(), [r#"Diagnose("photocraft")"#]);
    }
}

#[test]
fn change_opens_the_folders_window_for_its_app() {
    for width in [480.0, 1000.0] {
        let mut panel = Driver::new(Scene::Details, width, 1400.0);
        panel.click_after(Role::Button, "Change…", "PhotoCraft");
        assert_eq!(panel.dialog().as_deref(), Some("Files PhotoCraft may use"), "at {width}");
        assert!(panel.has(Role::Label, "Files PhotoCraft may use"));
        assert!(matches!(&panel.panel.window, Some(Window::Files(edit)) if edit.id == "photocraft"), "at {width}");
    }
}

#[test]
fn parallel_sessions_show_on_every_engine() {
    let panel = Driver::new(Scene::Details, 1000.0, 1400.0);
    // PhotoCraft: two chats on the shared engine, Codex on a private one.
    for name in ["Shared", "Private w1", "Claude Code", "Claude Desktop", "Codex"] {
        assert!(panel.has(Role::Label, name), "{name}: {:?}", panel.names());
    }
    // A chat working only on a private engine makes the app working.
    let panel = Driver::with(Scene::Details, 1000.0, 1400.0, |panel| {
        let mut shared = lock(&panel.shared);
        let status = shared.rows.iter_mut().find(|row| row.app.id == "photocraft").and_then(|row| row.state.status.as_mut()).expect("PhotoCraft runs");
        for chat in &mut status.chats {
            (chat.working, chat.idle_for) = (false, Some(3600));
        }
        status.workspaces[0].chats[0] = crafthub::control::ChatStatus { client: "codex-mcp-client 0.46.0".to_string(), working: true, idle_for: Some(0) };
    });
    let name = panel.bounds(Role::Label, "PhotoCraft").expect("PhotoCraft's row");
    let working = panel.all(Role::Label, "Working").into_iter().any(|bounds| (bounds.y0 - name.y0).abs() < 30.0);
    assert!(working, "{:?}", panel.names());
}
