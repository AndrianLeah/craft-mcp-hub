//! Tests that drive the control panel as a person would: a demo scene, frame by frame, with
//! clicks, typing and keys, read back through what the panel tells screen readers (AccessKit).
//! Each window and menu is a group there, so it can be checked on its own. Nothing here runs
//! the hub: what the panel asks for is a job, caught by the test.

use crate::app::{Panel, Tab};
use crate::demo::Scene;
use crate::forms::CustomForm;
use crate::jobs::Job;
use crate::note::NOTE_LASTS;
use crate::shared::{CheckResult, Failure, Link, Note};
use crate::testing::{isolate, Folder};
use crate::widgets::style_panel;
use crate::windows::Window;
use crate::{lang, model};
use crafthub::config::Theme;
use crafthub::hub::Origin;
use crafthub::sync::lock;
use crafthub::update_check;
use eframe::egui::accesskit::{Action, Node, NodeId, Role, Toggled};
use eframe::egui::{self, pos2, vec2, Pos2, Rect};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Instant;

/// The panel of a demo scene, driven frame by frame.
struct Driver {
    ctx: egui::Context,
    panel: Panel,
    jobs: Receiver<Job>,
    size: egui::Vec2,
    nodes: Vec<(NodeId, Node)>,
    /// What the panel put on the clipboard last.
    copied: Option<String>,
    /// The mouse pointer the panel asked for in the last frame.
    cursor: egui::CursorIcon,
    /// The web pages it opened.
    opened: Vec<String>,
    /// How long it can wait to be drawn again, when nothing happens.
    waits: std::time::Duration,
}

impl Driver {
    fn new(scene: Scene, width: f32, height: f32) -> Driver {
        Driver::with(scene, width, height, |_| {})
    }

    /// A scene, changed by `change` before the first frame.
    fn with(scene: Scene, width: f32, height: f32, change: impl FnOnce(&mut Panel)) -> Driver {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        style_panel(&ctx, Some(Theme::Light));
        let (mut panel, jobs) = Panel::with(&ctx, Some(scene));
        change(&mut panel);
        let mut driver = Driver {
            ctx,
            panel,
            jobs,
            size: vec2(width, height),
            nodes: Vec::new(),
            copied: None,
            cursor: egui::CursorIcon::Default,
            opened: Vec::new(),
            waits: std::time::Duration::MAX,
        };
        driver.settle();
        driver
    }

    /// Frames until nothing moves: windows are centred, and take a few frames to find their size.
    fn settle(&mut self) {
        let mut last: Vec<Option<egui::accesskit::Rect>> = Vec::new();
        for _ in 0..30 {
            self.frame(Vec::new());
            let now: Vec<Option<egui::accesskit::Rect>> = self.nodes.iter().map(|(_, node)| node.bounds()).collect();
            if now == last {
                return;
            }
            last = now;
        }
        panic!("something still moves after 30 frames");
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.frame_with(egui::RawInput { events, ..Default::default() });
    }

    /// Drops these files and folders on the panel, as from the system's file manager.
    fn drop_paths(&mut self, paths: &[&std::path::Path]) {
        let dropped_files = paths.iter().map(|path| egui::DroppedFile { path: Some(path.to_path_buf()), ..Default::default() }).collect();
        self.frame_with(egui::RawInput { dropped_files, ..Default::default() });
        self.settle();
    }

    fn frame_with(&mut self, input: egui::RawInput) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), ..input };
        let panel = &mut self.panel;
        let output = self.ctx.run(input, |ctx| panel.draw(ctx));
        self.cursor = output.platform_output.cursor_icon;
        self.waits = output.viewport_output.values().map(|viewport| viewport.repaint_delay).min().unwrap_or(std::time::Duration::MAX);
        for command in output.platform_output.commands {
            match command {
                egui::OutputCommand::CopyText(text) => self.copied = Some(text),
                egui::OutputCommand::OpenUrl(url) => self.opened.push(url.url),
                egui::OutputCommand::CopyImage(_) => {}
            }
        }
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes;
        }
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame(Vec::new());
        }
    }

    /// The mouse pointer over this point.
    fn pointer_at(&mut self, at: Pos2) -> egui::CursorIcon {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(Vec::new());
        self.cursor
    }

    fn click_at(&mut self, at: Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.press(at);
        self.settle();
    }

    /// The mouse button down and up at this point.
    fn press(&mut self, at: Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }

    /// Clicks the top-most widget of this role named `name`, scrolled into view first.
    fn click(&mut self, role: Role, name: &str) {
        let at = self.reveal(|driver| driver.bounds(role, name)).unwrap_or_else(|| panic!("no {role:?} {name:?} in {:?}", self.names()));
        self.click_at(at);
    }

    /// Clicks the widget of this role named `name` that comes first after the label `after`:
    /// a button in an app's row.
    fn click_after(&mut self, role: Role, name: &str, after: &str) {
        let pick = |driver: &Driver| {
            let label = driver.bounds(Role::Label, after)?;
            driver
                .all(role, name)
                .into_iter()
                .filter(|bounds| bounds.y1 > label.y0)
                .min_by(|a, b| (a.y0, a.x0).partial_cmp(&(b.y0, b.x0)).unwrap_or(std::cmp::Ordering::Equal))
        };
        let at = self.reveal(pick).unwrap_or_else(|| panic!("no {role:?} {name:?} after {after:?} in {:?}", self.names()));
        self.click_at(at);
    }

    /// Scrolls, with the mouse wheel, until the middle of what `pick` finds can be seen: in the
    /// window or menu it is in, or in the panel's window. Returns where it then is.
    fn reveal(&mut self, pick: impl Fn(&Driver) -> Option<egui::accesskit::Rect>) -> Option<Pos2> {
        for _ in 0..60 {
            let target = middle(pick(self)?);
            let view = self.view_around(target);
            if view.shrink(2.0).contains(target) {
                return Some(target);
            }
            let delta = if target.y > view.bottom() { -60.0 } else { 60.0 };
            let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, delta), modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(view.center()), wheel]);
            self.settle();
        }
        pick(self).map(middle)
    }

    /// What can be seen around a point: the window or menu open over it, or the panel's window.
    fn view_around(&self, at: Pos2) -> Rect {
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        for role in [Role::Menu, Role::Dialog] {
            for (_, bounds, _) in self.groups(role) {
                let rect = Rect::from_min_max(pos2(bounds.x0 as f32, bounds.y0 as f32), pos2(bounds.x1 as f32, bounds.y1 as f32));
                if rect.min.x <= at.x && at.x <= rect.max.x {
                    return rect.intersect(screen);
                }
            }
        }
        screen
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        let event = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.to_string())]);
        self.settle();
    }

    /// Selects all the text of the field with the keyboard focus, and types `text` over it.
    fn retype(&mut self, text: &str) {
        self.key(egui::Key::A, egui::Modifiers::COMMAND);
        self.type_text(text);
    }

    /// What a control is found by: its name, or what is written in it for a field.
    fn name(node: &Node) -> Option<&str> {
        node.label().filter(|_| node.role() != Role::TextInput).or(node.value())
    }

    fn all(&self, role: Role, name: &str) -> Vec<egui::accesskit::Rect> {
        self.nodes.iter().filter(|(_, node)| node.role() == role && Driver::name(node) == Some(name)).filter_map(|(_, node)| node.bounds()).collect()
    }

    /// The top-most, then left-most, widget of this role named `name`: the order of the tree
    /// isn't the order on the screen.
    fn bounds(&self, role: Role, name: &str) -> Option<egui::accesskit::Rect> {
        self.all(role, name).into_iter().min_by(|a, b| (a.y0, a.x0).partial_cmp(&(b.y0, b.x0)).unwrap_or(std::cmp::Ordering::Equal))
    }

    fn find(&self, role: Role, name: &str) -> Option<Pos2> {
        self.bounds(role, name).map(middle)
    }

    fn has(&self, role: Role, name: &str) -> bool {
        self.find(role, name).is_some()
    }

    fn node(&self, role: Role, name: &str) -> &Node {
        self.nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.role() == role && Driver::name(node) == Some(name))
            .unwrap_or_else(|| panic!("no {role:?} {name:?} in {:?}", self.names()))
    }

    fn enabled(&self, role: Role, name: &str) -> bool {
        !self.node(role, name).is_disabled()
    }

    fn ticked(&self, role: Role, name: &str) -> bool {
        self.node(role, name).toggled() == Some(Toggled::True)
    }

    fn names(&self) -> Vec<String> {
        self.nodes.iter().filter_map(|(_, node)| Driver::name(node).map(str::to_string)).collect()
    }

    /// What the panel asked for since the last call, as the jobs read. They are over then, as if
    /// the worker had done them: what waited for them is free again.
    fn jobs(&mut self) -> Vec<String> {
        let asked: Vec<Job> = self.jobs.try_iter().collect();
        for job in &asked {
            lock(&self.panel.shared).over(job);
        }
        self.settle();
        asked.iter().map(|job| format!("{job:?}")).collect()
    }

    /// The apps the Details list, by the names on their rows, from the top.
    fn listed(&self) -> Vec<String> {
        let apps: Vec<String> = lock(&self.panel.shared).rows.iter().map(|row| row.app.name.clone()).collect();
        let mut rows: Vec<(f64, String)> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Label)
            .filter_map(|(_, node)| Some((node.bounds()?.y0, Driver::name(node)?.to_string())))
            .filter(|(_, name)| apps.contains(name))
            .collect();
        rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        rows.into_iter().map(|(_, name)| name).collect()
    }

    /// What a screen reader says of the control named `name` after its name.
    fn said_of(&self, name: &str) -> &str {
        self.node(Role::Button, name).description().unwrap_or("")
    }

    /// The middle of the Details' search: the text field at the top; the ports' fields come after it.
    fn search(&self) -> Pos2 {
        let fields = self.nodes.iter().map(|(_, node)| node).filter(|node| node.role() == Role::TextInput).filter_map(|node| node.bounds());
        middle(fields.min_by(|a, b| a.y0.partial_cmp(&b.y0).unwrap_or(std::cmp::Ordering::Equal)).expect("the search"))
    }

    /// The windows (dialogs) or menus open, each with the widgets in it.
    fn groups(&self, role: Role) -> Vec<(String, egui::accesskit::Rect, Vec<&Node>)> {
        let by_id: HashMap<NodeId, &Node> = self.nodes.iter().map(|(id, node)| (*id, node)).collect();
        self.nodes
            .iter()
            .filter(|(_, node)| node.role() == role)
            .map(|(_, group)| {
                let mut inside = Vec::new();
                let mut next: Vec<NodeId> = group.children().to_vec();
                while let Some(id) = next.pop() {
                    if let Some(node) = by_id.get(&id) {
                        inside.push(*node);
                        next.extend(node.children());
                    }
                }
                let bounds = group.bounds().unwrap_or(egui::accesskit::Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 });
                (Driver::name(group).unwrap_or("").to_string(), bounds, inside)
            })
            .collect()
    }

    fn dialog(&self) -> Option<String> {
        self.groups(Role::Dialog).into_iter().next().map(|(name, _, _)| name)
    }

    fn menu_open(&self) -> bool {
        !self.groups(Role::Menu).is_empty()
    }

    /// The widgets of the panel itself, not those of a window or menu over it.
    fn panel_widgets(&self) -> Vec<&Node> {
        let mut over: Vec<*const Node> = Vec::new();
        for role in [Role::Dialog, Role::Menu] {
            for (_, _, inside) in self.groups(role) {
                over.extend(inside.into_iter().map(|node| node as *const Node));
            }
        }
        self.nodes.iter().map(|(_, node)| node).filter(|node| !over.contains(&(*node as *const Node))).collect()
    }
}

fn middle(bounds: egui::accesskit::Rect) -> Pos2 {
    pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32)
}

/// Words and controls among `nodes` that cover each other by more than a pixel each way; one
/// that holds another whole (a card and its button) is the other's place, not an overlap.
fn overlaps(nodes: &[&Node]) -> Vec<String> {
    let shown: Vec<(&str, egui::accesskit::Rect)> = nodes
        .iter()
        .filter(|node| matches!(node.role(), Role::Label | Role::Button | Role::ComboBox | Role::CheckBox | Role::RadioButton | Role::TextInput | Role::Link))
        .filter_map(|node| Some((Driver::name(node).unwrap_or(""), node.bounds()?)))
        .filter(|(_, bounds)| bounds.width() > 0.5 && bounds.height() > 0.5)
        .collect();
    let holds = |a: &egui::accesskit::Rect, b: &egui::accesskit::Rect| a.x0 <= b.x0 + 0.5 && a.y0 <= b.y0 + 0.5 && a.x1 >= b.x1 - 0.5 && a.y1 >= b.y1 - 0.5;
    let mut found = Vec::new();
    for (i, (a, ra)) in shown.iter().enumerate() {
        for (b, rb) in &shown[i + 1..] {
            let x = ra.x1.min(rb.x1) - ra.x0.max(rb.x0);
            let y = ra.y1.min(rb.y1) - ra.y0.max(rb.y0);
            if x > 1.0 && y > 1.0 && !holds(ra, rb) && !holds(rb, ra) {
                found.push(format!("{a:?} and {b:?} at ({:.0}, {:.0})", ra.x0.max(rb.x0), ra.y0.max(rb.y0)));
            }
        }
    }
    found
}

/// The widgets among `nodes` that reach past the left or right edge of `width`.
fn past_the_edges(nodes: &[&Node], width: f32) -> Vec<String> {
    let edge = f64::from(width);
    nodes
        .iter()
        .filter(|node| !matches!(node.role(), Role::Window | Role::GenericContainer | Role::Dialog | Role::Menu | Role::ScrollView))
        .filter(|node| node.bounds().is_some_and(|bounds| bounds.x1 > edge + 0.5 || bounds.x0 < -0.5))
        .map(|node| format!("{:?} {:?} at {:?}", node.role(), Driver::name(node), node.bounds()))
        .collect()
}

/// Runs `check` in a test program of its own, the panel in `language` ("" for English): the
/// language is the whole program's, and the other tests read English.
fn alone(test: &str, language: &str, check: impl FnOnce()) {
    alone_in(&format!("ui_tests::{test}"), None, || {
        if !language.is_empty() {
            lang::choose(language);
        }
        check();
    });
}

/// Whether this program is the one running the test at `path` (`module::test`) alone.
pub(crate) fn running_alone(path: &str) -> bool {
    std::env::var("CRAFTHUB_PANEL_TEST_ALONE").as_deref() == Ok(path)
}

/// Runs the test at `path` in a test program of its own, and fails when it fails; in that program,
/// runs `check`. With a `scratch` folder, the program has a hub of its own there, in English, and
/// sees none of this computer's apps and AI clients.
pub(crate) fn alone_in(path: &str, scratch: Option<&Path>, check: impl FnOnce()) {
    if running_alone(path) {
        check();
        return;
    }
    let exe = std::env::current_exe().expect("the test program");
    let mut alone = std::process::Command::new(exe);
    alone.args(["--exact", path, "--nocapture", "--test-threads=1"]).env("CRAFTHUB_PANEL_TEST_ALONE", path);
    if let Some(scratch) = scratch {
        isolate(&mut alone, &scratch.join("hub"), &scratch.join("user")).env("CRAFTHUB_LANG", "en");
    }
    let run = alone.output().expect("the run of its own");
    let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}

const WIDTHS: [f32; 5] = [480.0, 640.0, 860.0, 1000.0, 1400.0];

/// A made-up scene starts no program and saves nothing: drawn in a hub folder of its own, it
/// leaves the folder empty. (Asking an app's tool what it can do does both.)
#[test]
fn the_scenes_run_and_save_nothing() {
    let scratch = Folder::new("scenes");
    std::fs::create_dir(scratch.join("hub")).unwrap();
    alone_in("ui_tests::the_scenes_run_and_save_nothing", Some(&scratch), || {
        for scene in [Scene::Main, Scene::Details, Scene::ManyDetails, Scene::Uninstalled] {
            Driver::new(scene, 860.0, 700.0).frames(3);
        }
        let left: Vec<_> = std::fs::read_dir(crafthub::paths::hub_home()).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert!(left.is_empty(), "{left:?}");
    });
}

// ---------------------------------------------------------------- how it looks, everywhere

/// What a scene has open over the panel: a window, a menu, or nothing.
fn open_in(scene: Scene) -> Option<Role> {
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
            let mut panel = Driver::new(scene, width, 1400.0);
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
    alone("nothing_overlaps_in_italian_either", "it", sweep_screens);
}

#[test]
fn every_window_and_menu_fits_and_nothing_in_it_overlaps() {
    sweep_windows_and_menus();
}

#[test]
fn every_window_and_menu_fits_in_italian_too() {
    alone("every_window_and_menu_fits_in_italian_too", "it", sweep_windows_and_menus);
}

// ---------------------------------------------------------------- the overview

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
    alone("no_words_run_under_links_at_any_width_in_italian", "it", the_overview_fits_at_every_width);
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
    alone("the_band_leaves_room_in_a_small_window_in_italian", "it", the_band_leaves_room_in_a_small_window);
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
    alone("the_hub_menu_switches_the_panel_to_italian", "", || {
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

// ---------------------------------------------------------------- the details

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
    alone("the_details_describe_the_apps_in_the_panel_s_language", "it", || {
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

// ---------------------------------------------------------------- the windows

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
