//! Tests that drive the control panel as a person would: a demo scene, frame by frame, with
//! clicks, typing and keys, read back through what the panel tells screen readers (AccessKit).
//! Each window and menu is a group there, so it can be checked on its own. Nothing here runs
//! the hub: what the panel asks for is a job, caught by the test.

mod details;
mod looks;
mod octopus;
mod overview;
mod windows;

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
    /// What was drawn in the last frame.
    shapes: Vec<egui::epaint::ClippedShape>,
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
            shapes: Vec::new(),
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
        self.shapes = output.shapes;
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
