//! What holds for every scene, window and menu: nothing covers anything else or reaches past the
//! edge, screen readers and the keyboard get to all of it, and it leaves the computer alone.

use super::*;

const WIDTHS: [f32; 5] = [480.0, 640.0, 860.0, 1000.0, 1400.0];

/// A made-up scene starts no program and saves nothing: drawn in a hub folder of its own, it
/// leaves the folder empty. (Asking an app's tool what it can do does both.)
#[test]
fn the_scenes_run_and_save_nothing() {
    let scratch = Folder::new("scenes");
    std::fs::create_dir(scratch.join("hub")).unwrap();
    alone_in("ui_tests::looks::the_scenes_run_and_save_nothing", Some(&scratch), || {
        for scene in [Scene::Main, Scene::Details, Scene::ManyDetails, Scene::Uninstalled] {
            Driver::new(scene, 860.0, 700.0).frames(3);
        }
        let left: Vec<_> = std::fs::read_dir(crafthub::paths::hub_home()).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert!(left.is_empty(), "{left:?}");
    });
}

/// What a scene has open over the panel: a window, a menu, or nothing.
pub(super) fn open_in(scene: Scene) -> Option<Role> {
    match scene {
        Scene::Files | Scene::FilesAny | Scene::AppFolders | Scene::AppFoldersNone => Some(Role::Dialog),
        Scene::CustomStart | Scene::CustomChosen | Scene::CustomRefused | Scene::Error => Some(Role::Dialog),
        Scene::DiagnoseChecking | Scene::DiagnoseProblem | Scene::DiagnoseLive => Some(Role::Dialog),
        Scene::DiagnoseClient | Scene::DiagnoseOff | Scene::DiagnoseGood => Some(Role::Dialog),
        Scene::UninstallPlanning | Scene::UninstallConfirm | Scene::UninstallNothing => Some(Role::Dialog),
        Scene::UninstallWorking | Scene::UninstallDone => Some(Role::Dialog),
        Scene::Menu | Scene::Assistant | Scene::ClientsMore | Scene::ClientsNone | Scene::ClientsHidden => Some(Role::Menu),
        Scene::DetailsStates | Scene::DetailsAssistants | Scene::AppMenu | Scene::Live | Scene::Rows2 => Some(Role::Menu),
        Scene::Main | Scene::Readme | Scene::Quiet | Scene::Many | Scene::Details | Scene::ManyDetails | Scene::Crowded => None,
        Scene::Uninstalled | Scene::Absent | Scene::Rows1 => None,
        Scene::FirstRunLooking | Scene::FirstRunNone | Scene::FirstRunFound => None,
        Scene::ClientsMany | Scene::ClientsGone | Scene::ClientsUnread => None,
        Scene::FeedbackWorking | Scene::FeedbackDone | Scene::FeedbackClient => None,
        Scene::FeedbackChecked | Scene::FeedbackProblem | Scene::FeedbackCopied => None,
    }
}

/// Every scene of the panel at every width from the narrowest: nothing covers anything else,
/// and nothing reaches past the window's edge.
fn sweep_screens() {
    for scene in Scene::EVERY.iter().copied().filter(|scene| open_in(*scene) != Some(Role::Dialog)) {
        for width in WIDTHS {
            // High enough for all of it: what is scrolled out of sight lies under the notice at the foot.
            let mut panel = Driver::new(scene, width, 2000.0);
            // A menu some scenes open lies over what is under it, as it should.
            panel.ctx.memory_mut(|memory| memory.close_popup());
            panel.frames(2);
            let widgets = panel.panel_widgets();
            let past = past_the_edges(&widgets, width);
            assert!(past.is_empty(), "{scene:?} at {width}: {past:?}");
            let covered = overlaps(&widgets);
            assert!(covered.is_empty(), "{scene:?} at {width}: {covered:?}");
        }
    }
}

/// Every window, and every menu, at every width and down to the lowest window: it fits in the
/// window, nothing in it covers anything else, and once it has found its size it keeps it.
fn sweep_windows_and_menus() {
    for (scene, role) in Scene::EVERY.iter().filter_map(|scene| Some((*scene, open_in(*scene)?))) {
        for width in [480.0, 640.0, 1000.0] {
            for height in [320.0, 800.0] {
                let mut panel = Driver::new(scene, width, height);
                // A window that grows while nothing changes (a row that takes all the height left
                // in it) stretches before the person's eyes.
                let before = panel.groups(role).first().map(|(_, bounds, _)| *bounds);
                panel.frames(10);
                let groups = panel.groups(role);
                assert_eq!(groups.len(), 1, "{scene:?} at {width}×{height}: {:?}", panel.names());
                let (name, bounds, inside) = &groups[0];
                assert_eq!(before, Some(*bounds), "{scene:?} ({name}) at {width}×{height} keeps changing size");
                let fits = bounds.x0 >= -0.5 && bounds.y0 >= -0.5 && bounds.x1 <= f64::from(width) + 0.5 && bounds.y1 <= f64::from(height) + 0.5;
                assert!(fits, "{scene:?} ({name}) at {width}×{height} is at {bounds:?}");
                let past = past_the_edges(inside, width);
                assert!(past.is_empty(), "{scene:?} at {width}×{height}: {past:?}");
                let covered = overlaps(inside);
                assert!(covered.is_empty(), "{scene:?} at {width}×{height}: {covered:?}");
            }
        }
    }
}

#[test]
fn nothing_overlaps_or_reaches_past_the_window_s_edge() {
    sweep_screens();
}

#[test]
fn nothing_overlaps_in_italian_either() {
    alone("looks::nothing_overlaps_in_italian_either", "it", sweep_screens);
}

#[test]
fn every_window_and_menu_fits_and_nothing_in_it_overlaps() {
    sweep_windows_and_menus();
}

#[test]
fn every_window_and_menu_fits_in_italian_too() {
    alone("looks::every_window_and_menu_fits_in_italian_too", "it", sweep_windows_and_menus);
}

/// What is only painted is said to screen readers too: each window by its title, each menu by what
/// opens it, each card and assistant with its state, the band's figures and a checklist's marks.
#[test]
fn screen_readers_get_what_the_window_shows() {
    for scene in Scene::EVERY.iter().copied().filter(|scene| open_in(*scene) == Some(Role::Dialog)) {
        let panel = Driver::new(scene, 1000.0, 900.0);
        let (name, _, inside) = panel.groups(Role::Dialog).into_iter().next().unwrap_or_else(|| panic!("no window in {scene:?}"));
        assert!(inside.iter().any(|node| node.role() == Role::Label && node.value() == Some(name.as_str())), "{scene:?}: {name:?} is its title");
    }
    for (scene, named) in [
        (Scene::Menu, "More"),
        (Scene::AppMenu, "PhotoCraft"),
        (Scene::Assistant, "Claude Code"),
        (Scene::ClientsMore, "+ Add an assistant"),
        (Scene::DetailsStates, "State"),
        (Scene::DetailsAssistants, "Assistants"),
    ] {
        assert_eq!(Driver::new(scene, 1000.0, 900.0).groups(Role::Menu)[0].0, named, "{scene:?}");
    }
    for scene in [Scene::Main, Scene::Many, Scene::Rows1, Scene::Rows2, Scene::Uninstalled, Scene::FirstRunFound] {
        for width in [480.0, 1000.0] {
            let panel = Driver::with(scene, width, 1400.0, |panel| panel.tab = Tab::Overview);
            let shared = lock(&panel.panel.shared);
            let overview = model::overview(&shared.rows, &shared.clients);
            for card in overview.in_use.iter().chain(&overview.not_in_use) {
                let busy = shared.busy.as_ref().filter(|busy| busy.app.as_ref() == Some(&card.id));
                let line = model::card_line(card, busy, &shared.checks);
                assert!(!line.text.is_empty() && panel.said_of(&card.name) == line.text, "{scene:?} at {width}: {} {line:?}", card.name);
            }
            for assistant in overview.assistants.iter().filter(|_| scene != Scene::FirstRunFound) {
                assert_eq!(panel.said_of(&assistant.name), model::assistant_words(assistant), "{scene:?} at {width}");
            }
        }
    }
    let panel = Driver::new(Scene::Main, 1000.0, 900.0);
    let mut one = Driver::new(Scene::Main, 1000.0, 800.0);
    {
        let mut shared = lock(&one.panel.shared);
        shared.rows.retain(|row| ["wordcraft", "lightcraft"].contains(&row.app.id.as_str()));
        let status = shared.rows.iter_mut().find_map(|row| row.state.status.as_mut()).expect("WordCraft runs");
        status.chats.truncate(1);
        status.workspaces.clear();
    }
    one.settle();
    for figure in ["1 app working", "1 chat", "1 needs you"] {
        assert!(one.has(Role::Label, figure), "no {figure:?}: {:?}", one.names());
    }
    for figure in ["3 apps working", "8 chats", "2 need you"] {
        assert!(panel.has(Role::Label, figure), "{figure}: {:?}", panel.names());
    }
    let panel = Driver::new(Scene::DiagnoseProblem, 1000.0, 900.0);
    assert!(panel.has(Role::Image, "failed") && panel.has(Role::Image, "done"), "{:?}", panel.names());
    let panel = Driver::new(Scene::Details, 1000.0, 1400.0);
    let fields: Vec<&str> = panel.nodes.iter().filter(|(_, node)| node.role() == Role::TextInput).filter_map(|(_, node)| node.label()).collect();
    assert!(fields.contains(&"Search apps") && fields.contains(&"Port of PhotoCraft"), "{fields:?}");
}

/// Tab goes from one control to the next, and what has the focus has a ring around it.
#[test]
fn the_keyboard_s_place_shows() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 900.0);
    let ring = |panel: &mut Driver| {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, panel.size)), ..Default::default() };
        let shown = panel.ctx.clone().run(input, |ctx| panel.panel.draw(ctx)).shapes;
        let rings = shown.into_iter().filter_map(|clipped| match clipped.shape {
            egui::Shape::Rect(rect) if rect.stroke.width == 1.5 && rect.fill == egui::Color32::TRANSPARENT => Some(rect.rect),
            _ => None,
        });
        rings.collect::<Vec<_>>()
    };
    assert!(ring(&mut panel).is_empty(), "nothing has the focus yet");
    let mut places = Vec::new();
    for _ in 0..12 {
        panel.key(egui::Key::Tab, egui::Modifiers::NONE);
        let focused = panel.ctx.memory(|memory| memory.focused()).and_then(|id| panel.ctx.read_response(id)).expect("something has the focus");
        assert_eq!(ring(&mut panel), [focused.interact_rect.expand(2.0)]);
        places.push(focused.id);
    }
    places.dedup();
    assert_eq!(places.len(), 12, "each Tab goes to another control");

    // Scrolled out of sight, the control has no ring; it is back with it.
    let mut panel = Driver::new(Scene::Details, 1000.0, 500.0);
    let search = panel.search();
    panel.click_at(search);
    assert_eq!(ring(&mut panel).len(), 1);
    let mut wheel = |by: f32| {
        let turn = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, by), modifiers: Default::default() };
        panel.frame(vec![egui::Event::PointerMoved(pos2(500.0, 400.0)), turn]);
        panel.settle();
        ring(&mut panel)
    };
    assert_eq!(wheel(-400.0), []);
    assert_eq!(wheel(400.0).len(), 1);
}

/// A button that waits isn't a place the keyboard stops at, nor a control with no name to a screen
/// reader.
#[test]
fn what_waits_is_no_place_for_the_keyboard() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 900.0);
    let nameless = |panel: &Driver| {
        let controls = panel.nodes.iter().map(|(_, node)| node).filter(|node| node.supports_action(Action::Focus) && !node.is_disabled());
        controls.filter(|node| Driver::name(node).is_none_or(str::is_empty)).count()
    };
    let before = nameless(&panel);
    lock(&panel.panel.shared).ask(Job::CheckAll);
    panel.settle();
    assert_eq!(nameless(&panel), before);
}

/// What turns while something is under way is drawn again about twenty times a second: at the
/// screen's full rate it would keep the processor busy for nothing.
#[test]
fn what_turns_leaves_the_processor_alone() {
    let scenes = [Scene::FirstRunLooking, Scene::FeedbackWorking, Scene::DiagnoseChecking, Scene::UninstallWorking];
    let mut scenes: Vec<(String, Driver)> = scenes.map(|scene| (format!("{scene:?}"), Driver::new(scene, 1000.0, 800.0))).into();
    let looking = |panel: &mut Panel| {
        if let Some(Window::Custom(form)) = &mut panel.window {
            form.recognized = Default::default();
        }
    };
    scenes.push(("looking at a custom app's file".to_string(), Driver::with(Scene::CustomChosen, 1000.0, 800.0, looking)));
    for (scene, mut panel) in scenes {
        panel.frames(20);
        let millis = panel.waits.as_millis();
        assert!((25..=60).contains(&millis), "{scene} waits {millis} ms");
    }
}

/// Everything that can be clicked looks like it: over each enabled button, link and clickable
/// text in sight, the pointer is a hand. In the panel, and in each window and menu.
#[test]
fn everything_that_can_be_clicked_shows_a_hand() {
    let scenes: [(Scene, Option<Role>); 10] = [
        (Scene::Main, None),
        (Scene::Details, None),
        (Scene::FirstRunNone, None),
        (Scene::FirstRunFound, None),
        (Scene::Uninstalled, None),
        (Scene::AppFolders, Some(Role::Dialog)),
        (Scene::Files, Some(Role::Dialog)),
        (Scene::DiagnoseProblem, Some(Role::Dialog)),
        (Scene::Menu, Some(Role::Menu)),
        (Scene::AppMenu, Some(Role::Menu)),
    ];
    // Text can be clicked too, to select it; only controls do something.
    let controls = [Role::Button, Role::Link, Role::CheckBox, Role::RadioButton, Role::ComboBox];
    let mut not_hands = Vec::new();
    for (scene, group) in scenes {
        let mut panel = Driver::new(scene, 1000.0, 1400.0);
        let screen = Rect::from_min_size(Pos2::ZERO, panel.size);
        let clickable: Vec<(String, Pos2)> = {
            let nodes: Vec<&Node> = match group {
                Some(role) => panel.groups(role).into_iter().flat_map(|(_, _, inside)| inside).collect(),
                None => panel.panel_widgets(),
            };
            nodes
                .into_iter()
                .filter(|node| controls.contains(&node.role()) && node.supports_action(Action::Click) && !node.is_disabled())
                .filter_map(|node| Some((Driver::name(node).unwrap_or("?").to_string(), middle(node.bounds()?))))
                .filter(|(_, at)| screen.shrink(1.0).contains(*at))
                .collect()
        };
        assert!(!clickable.is_empty(), "{scene:?}: nothing to click?");
        for (name, at) in clickable {
            let pointer = panel.pointer_at(at);
            if pointer != egui::CursorIcon::PointingHand {
                not_hands.push(format!("{scene:?}: {name} ({pointer:?})"));
            }
        }
    }
    assert!(not_hands.is_empty(), "no hand over:\n{}", not_hands.join("\n"));
}
