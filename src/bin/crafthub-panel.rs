//! `crafthub-panel`: the control panel window.
//!
//! The window never waits on anything: a worker thread refreshes what the apps are doing every
//! couple of seconds and runs the actions the buttons ask for, one at a time.
//!
//! It is drawn in the icon's colours, Ink & Jade: solid fills, no shadows or gradients, and egui's
//! own fonts in their one weight, so strong text is ivory rather than heavier. Green means turning
//! something on and nothing else; ivory confirms in a window; red is only for uninstalling.

#![cfg_attr(windows, windows_subsystem = "windows")]

use crafthub::clients::Snapshot;
use crafthub::config::Config;
use crafthub::doctor::{self, Check, Fix, Mark, Topic};
use crafthub::hub::{self, valid_id, AddOptions, App, AppState, Hub, Origin, StateKind};
use crafthub::update_check::{self, Newer};
use crafthub::{catalog, clients, paths, profiles, uninstall};
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

#[path = "../panel/lang.rs"]
mod lang;

/// The panel's own text in its language: the English given, translated when the language has it,
/// with the words in braces filled in from the names given after it.
macro_rules! tr {
    ($text:literal) => {
        lang::text($text)
    };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {
        lang::fill(&lang::text($text), &[$((stringify!($name), &$value as &dyn std::fmt::Display)),+])
    };
}

#[path = "../panel/theme.rs"]
mod theme;
use theme::th;

#[path = "../panel/model.rs"]
mod model;
#[path = "../panel/overview.rs"]
mod overview;
use overview::Tab;

// ---------------------------------------------------------------- look

const LAUNCHER_URL: &str = "https://getartcraft.com";

/// The type scale. egui's default fonts have one weight: Ubuntu Light, and Hack for numbers.
const TITLE_SIZE: f32 = 24.0;
const BODY_SIZE: f32 = 13.0;
const SMALL_SIZE: f32 = 11.5;
const CAPTION_SIZE: f32 = 10.5;

/// Puts Ink & Jade in place of egui's own dark look.
/// The panel's text sizes and spacing, and egui's widgets in each theme's colours. The theme is
/// the system's, or the one chosen in the panel.
fn style_panel(ctx: &egui::Context, chosen: Option<&str>) {
    for (which, palette, dark) in [(egui::Theme::Light, &theme::LIGHT, false), (egui::Theme::Dark, &theme::DARK, true)] {
        ctx.style_mut_of(which, |style| {
            use egui::TextStyle;
            style.text_styles = [
                (TextStyle::Heading, FontId::proportional(TITLE_SIZE)),
                (TextStyle::Body, FontId::proportional(BODY_SIZE)),
                (TextStyle::Button, FontId::proportional(BODY_SIZE)),
                (TextStyle::Small, FontId::proportional(SMALL_SIZE)),
                (TextStyle::Monospace, FontId::monospace(BODY_SIZE)),
            ]
            .into();
            style.spacing.item_spacing = vec2(8.0, 6.0);
            style.spacing.button_padding = vec2(12.0, 6.0);
            style.spacing.interact_size.y = 26.0;
            style.spacing.menu_margin = Margin::same(6);
            // Scroll bars that take their own space, so they never cover a card's buttons.
            style.spacing.scroll = egui::style::ScrollStyle::solid();
            style.visuals = theme::visuals(palette, dark);
        });
    }
    ctx.set_theme(theme::preference(chosen));
    theme::follow(ctx);
}

/// A heading in small capitals, over the columns and before the clients.
fn caption(text: &str) -> RichText {
    RichText::new(text).size(CAPTION_SIZE).color(th().caption).extra_letter_spacing(1.2)
}

fn line_height(ui: &Ui, size: f32) -> f32 {
    ui.fonts(|fonts| fonts.row_height(&FontId::proportional(size)))
}

/// How a button looks, by what it does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    /// The usual button: a flat fill a shade lighter than what it sits on.
    Plain,
    /// Turning something on, when it is the thing to do: solid jade.
    Primary,
    /// Turning something on: a jade outline.
    Outline,
    /// A button in a window over the panel, to cancel or close: a shade apart from the window.
    Raised,
    /// Uninstalling, once asked: solid red.
    Danger,
    /// On the jade band: a shade deeper than it.
    OnBand,
    /// The band's main button: ink, as the icon's lines.
    Ink,
}

impl Look {
    /// The fill, the border and the text, as it is and under the pointer.
    fn colors(self, hovered: bool) -> (Color32, Color32, Color32) {
        let none = Color32::TRANSPARENT;
        let p = th();
        match (self, hovered) {
            (Look::Plain, false) => (p.button, none, p.text),
            (Look::Plain, true) => (p.button_hover, none, p.strong),
            (Look::Primary, false) => (p.jade, none, theme::INK),
            (Look::Primary, true) => (p.jade_hover, none, theme::INK),
            (Look::Outline, false) => (p.wash, none, p.jade_text),
            (Look::Outline, true) => (p.wash_hover, none, p.jade_text),
            (Look::Raised, false) => (p.raised, none, p.text),
            (Look::Raised, true) => (p.raised_hover, none, p.strong),
            (Look::Danger, false) => (p.red, none, p.window),
            (Look::Danger, true) => (p.red_hover, none, p.window),
            (Look::OnBand, false) => (theme::BAND_SOFT, none, theme::INK),
            (Look::OnBand, true) => (theme::BAND_SOFT_HOVER, none, theme::INK),
            (Look::Ink, false) => (theme::INK, none, theme::IVORY),
            (Look::Ink, true) => (Color32::from_rgb(0x22, 0x22, 0x24), none, theme::IVORY),
        }
    }
}

/// A window's button: a little taller and wider than a row's.
fn window_button(text: impl Into<String>, look: Look) -> Flat {
    Flat::new(text, look).height(32.0).padding(16.0)
}

/// A flat button. Painted here rather than by egui's own, which keeps a set fill and text colour
/// the same under the pointer.
struct Flat {
    text: String,
    look: Look,
    size: f32,
    height: f32,
    min_width: f32,
    padding: f32,
}

impl Flat {
    fn new(text: impl Into<String>, look: Look) -> Flat {
        Flat { text: text.into(), look, size: BODY_SIZE, height: 30.0, min_width: 0.0, padding: 12.0 }
    }

    /// The smaller button that goes with a value in a row: Change…, Release.
    fn small(self) -> Self {
        Flat { size: 12.0, height: 20.0, padding: 7.0, ..self }
    }

    fn height(self, height: f32) -> Self {
        Flat { height, ..self }
    }

    fn min_width(self, min_width: f32) -> Self {
        Flat { min_width, ..self }
    }

    fn padding(self, padding: f32) -> Self {
        Flat { padding, ..self }
    }
}

impl egui::Widget for Flat {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        let galley = ui.painter().layout_no_wrap(self.text.clone(), FontId::proportional(self.size), th().text);
        let size = vec2((galley.size().x + 2.0 * self.padding).max(self.min_width), self.height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &self.text));
        let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
        if ui.is_rect_visible(rect) {
            // Disabled, egui fades it as it does everything disabled.
            let (fill, border, text) = self.look.colors(enabled && (response.hovered() || response.has_focus()));
            let painter = ui.painter();
            painter.rect(rect, CornerRadius::same(6), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
            painter.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, text);
        }
        response
    }
}

/// A tick, drawn: egui's default fonts have none that thin.
fn paint_check(painter: &egui::Painter, center: Pos2, width: f32, color: Color32) {
    let (w, h) = (width, width * 0.72);
    let points = vec![center + vec2(-w / 2.0, 0.0), center + vec2(-w * 0.15, h / 2.0), center + vec2(w / 2.0, -h / 2.0)];
    painter.add(egui::Shape::line(points, Stroke::new(1.4_f32, color)));
}

fn paint_spinner(ui: &Ui, center: Pos2, radius: f32, width: f32) {
    ui.ctx().request_repaint();
    ui.painter().circle_stroke(center, radius, Stroke::new(width, th().line_hover));
    let start = ui.input(|input| input.time) as f32 * std::f32::consts::TAU * 0.8;
    let arc = (0..=16).map(|step| start + step as f32 / 16.0 * 1.7).map(|angle| center + radius * vec2(angle.cos(), angle.sin())).collect();
    ui.painter().add(egui::Shape::line(arc, Stroke::new(width, th().jade_text)));
}

/// A status dot: filled, or a ring for what is off.
fn dot(ui: &mut Ui, color: Color32, ring: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    if ring {
        ui.painter().circle_stroke(rect.center(), 3.8, Stroke::new(1.5_f32, color));
    } else {
        ui.painter().circle_filled(rect.center(), 4.5, color);
    }
}

/// A path with the home folder written `~`, and cut at the front, where it matters least, when it
/// is longer than `max` characters.
fn home_as_tilde(path: &std::path::Path) -> String {
    let home = paths::home_dir();
    let text = match path.strip_prefix(&home) {
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        Err(_) => path.display().to_string(),
    };
    const MAX: usize = 54;
    let count = text.chars().count();
    if count <= MAX {
        return text;
    }
    let tail: String = text.chars().skip(count - (MAX - 1)).collect();
    format!("…{tail}")
}

/// A label that takes what its text needs, up to `max_width`, and is cut with an ellipsis beyond.
fn label_up_to(ui: &mut Ui, max_width: f32, text: RichText) -> egui::Response {
    ui.scope(|ui| {
        ui.set_max_width(max_width.max(30.0));
        ui.label(text)
    })
    .inner
}

/// A part of a row: from `x` across it, `width` wide, with content `height` high centred in it.
fn cell(ui: &mut Ui, row: Rect, x: f32, width: f32, height: f32, layout: Layout) -> Ui {
    let top = row.top() + ((row.height() - height) / 2.0).max(0.0);
    let rect = Rect::from_min_size(pos2(row.left() + x, top), vec2(width.max(0.0), height));
    let mut cell = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    // A label that doesn't fit its column is cut with an ellipsis instead of pushing the others.
    cell.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    cell
}

// ---------------------------------------------------------------- what the worker shares

#[derive(Clone)]
struct Row {
    app: App,
    state: AppState,
    /// For an app whose port another program has: a free one to move it to, as the hub picks them.
    free_port: Option<u16>,
    /// The app's live server has been set up: it has a row of its own.
    live_set_up: bool,
}

/// What a check found: a few words for the row, and the whole answer for its tooltip.
#[derive(Clone)]
struct CheckResult {
    ok: bool,
    short: String,
    text: String,
    at: Instant,
}

/// An app's diagnosis in its window: the checks as they come in, and the full report once done.
#[derive(Clone)]
struct DiagnosisView {
    id: String,
    name: String,
    /// Whether the app is on: one that is off is expected to be in no client.
    on: bool,
    /// The checks to come, by topic and name, shown as waiting.
    planned: Vec<(Topic, String)>,
    checks: Vec<Check>,
    /// `None` while the checks run.
    report: Option<String>,
}

/// What went wrong, for its window.
#[derive(Clone)]
struct Failure {
    /// "PhotoCraft couldn't turn on".
    title: String,
    /// Why, and what is free when the fix is another port.
    text: String,
    /// The app it is about, for Diagnose.
    app: Option<String>,
    /// The fix, as the window's main button: its words, and the port it moves the app to.
    fix: Option<(String, u16)>,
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

/// Uninstalling, as its window shows it.
#[derive(Clone)]
struct Uninstalling {
    /// How many apps it turns off.
    apps: usize,
    /// The parts it has to do, and the one under way.
    stages: Vec<uninstall::Stage>,
    stage: Option<uninstall::Stage>,
    /// What was done, step by step, once it is over.
    done: Vec<(uninstall::Stage, String, Result<(), String>)>,
    /// What is left to do by hand.
    left_over: Option<String>,
    finished: bool,
}

/// An AI client the hub can register apps with, for the chips at the top.
#[derive(Clone)]
struct ClientRow {
    id: &'static str,
    name: &'static str,
    found: bool,
    enabled: bool,
    needs_restart: bool,
    /// Its settings file, with the home folder as `~`: where turning it on writes.
    file: String,
}

/// How the status line starts: a tick for what is done, a dot for a problem, or for news that is
/// neither.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Done,
    Problem,
    Plain,
}

/// Where the status line's link leads.
#[derive(Clone)]
enum Link {
    /// An app's diagnosis.
    Diagnose(String),
    /// Back to the window that said what went wrong.
    Error,
}

/// What the last action did, in the status line until the next one: a sentence for what happened,
/// one for what to do next, and a link when there is a problem.
#[derive(Clone)]
struct Note {
    tone: Tone,
    text: String,
    next: String,
    link: Option<(String, Link)>,
}

impl Note {
    fn done(text: impl Into<String>, next: impl Into<String>) -> Note {
        Note { tone: Tone::Done, text: text.into(), next: next.into(), link: None }
    }

    fn plain(text: impl Into<String>, next: impl Into<String>) -> Note {
        Note { tone: Tone::Plain, ..Note::done(text, next) }
    }

    fn problem(text: impl Into<String>, link: &str, to: Link) -> Note {
        Note { tone: Tone::Problem, text: text.into(), next: String::new(), link: Some((link.to_string(), to)) }
    }
}

/// What the worker is doing.
#[derive(Clone)]
struct Busy {
    /// For the status line: "Turning on PhotoCraft…".
    text: String,
    /// For the app's row, next to a spinner: "Turning on…".
    doing: String,
    /// The app it works on, whose row waits meanwhile.
    app: Option<String>,
    /// How far along an action on several apps is: this one of so many.
    step: Option<(usize, usize)>,
}

#[derive(Default)]
struct Shared {
    rows: Vec<Row>,
    /// Whether the apps have been looked for: until then the panel says it is looking.
    loaded: bool,
    clients: Vec<ClientRow>,
    /// What the last action did.
    note: Option<Note>,
    /// What the worker is doing right now. The row it works on waits, and so do the buttons that
    /// act on every app.
    busy: Option<Busy>,
    checks: HashMap<String, CheckResult>,
    diagnosis: Option<DiagnosisView>,
    /// What went wrong, for its window. The last such stays, for the status line's link back to it.
    failure: Option<Failure>,
    last_failure: Option<Failure>,
    /// Uninstalling, once it has begun: the panel then only says how far along it is, and closes.
    uninstalling: Option<Uninstalling>,
    /// A newer Craft MCP Hub on GitHub, once the check has found one.
    newer: Option<Newer>,
    /// The folders the hub also looks in for apps, as the settings have them.
    app_folders: Vec<String>,
}

#[derive(Debug)]
enum Job {
    Add(String),
    AddCustom {
        id: String,
        options: AddOptions,
    },
    Remove(String),
    TurnOn(String),
    TurnOff(String),
    Restart(String),
    SetPort(String, u16),
    /// The folders an app may use (none: any file), and the one it saves into, for an app that
    /// saves into one folder only.
    SetRoots(String, Vec<String>, Option<String>),
    /// The folders the hub also looks in for apps: all of them, as the window leaves them.
    SetAppFolders(Vec<String>),
    CloseLibrary(String),
    Diagnose(String),
    /// Moves an app to a free port, then turns it on.
    MoveAndTurnOn(String, u16),
    /// Keeps the panel's language, by its code, in the hub's settings.
    SetLanguage(String),
    /// Keeps the panel's theme (`light`, `dark`, or none for the system's) in the hub's settings.
    SetTheme(Option<String>),
    SetUpNew,
    AllOn,
    AllOff,
    CheckAll,
    UpdateCatalog,
    /// Looks for the apps again, with the launcher's newest list of them.
    LookAgain,
    SetClient(&'static str, bool),
    Uninstall,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Names in a sentence: "Codex", "Codex and Cursor", "Codex, Cursor and VS Code".
fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => tr!("{rest} and {last}", rest = rest.join(", "), last = last),
    }
}

/// "1 app", "2 apps".
fn apps(n: usize) -> String {
    if n == 1 {
        tr!("1 app")
    } else {
        tr!("{n} apps", n = n)
    }
}

/// A failed check in a few words, for the row. The whole answer goes in its tooltip.
fn short_failure(why: &str, took: Duration) -> String {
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

// ---------------------------------------------------------------- worker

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
            Row { app, state, free_port, live_set_up }
        })
        .collect();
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
    let mut shared = lock(shared);
    shared.rows = rows;
    shared.clients = client_rows;
    shared.app_folders = hub.config.app_folders.clone();
    shared.loaded = true;
}

fn worker(shared: Arc<Mutex<Shared>>, jobs: Receiver<Job>, ctx: egui::Context) {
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

fn run(job: Job, shared: &Mutex<Shared>, ctx: &egui::Context) {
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
    let use_it = tr!("Open a new AI session to use it.");
    let use_them = |n: usize| if n == 1 { tr!("Open a new AI session to use it.") } else { tr!("Open a new AI session to use them.") };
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
            let note = Note::done(tr!("{name} is on port {port} now.", name = name, port = port), tr!("Open sessions follow it by themselves."));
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
                        CheckResult { ok: false, short: short_failure(&why, started.elapsed()), text: why, at: Instant::now() }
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
        Job::SetLanguage(code) => {
            let saved = crafthub::config::lock().and_then(|_lock| {
                let mut config = Config::load();
                config.language = Some(code);
                config.save()
            });
            (saved.map(|()| None), tr!("The language couldn't be kept for next time."))
        }
        Job::SetTheme(theme) => {
            let saved = crafthub::config::lock().and_then(|_lock| {
                let mut config = Config::load();
                config.theme = theme;
                config.save()
            });
            (saved.map(|()| None), tr!("The theme couldn't be kept for next time."))
        }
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
                        tr!("Open a new session in {client} to use it.", client = client_name),
                    ),
                    (n, true) => Note::done(
                        tr!("{client} has your {n} apps now.", client = client_name, n = n),
                        tr!("Restart {client} to load them.", client = client_name),
                    ),
                    (n, false) => Note::done(
                        tr!("{client} has your {n} apps now.", client = client_name, n = n),
                        tr!("Open a new session in {client} to use them.", client = client_name),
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

// ---------------------------------------------------------------- window

/// The custom-app window: the tool, and the names filled in from it.
#[derive(Default)]
struct CustomForm {
    cli: String,
    id: String,
    name: String,
    like: String,
    settings: String,
    /// More options are unfolded.
    more: bool,
    /// Whether the tool has an `mcp` command; `None` while that is being found out.
    recognized: Arc<Mutex<Option<bool>>>,
}

impl CustomForm {
    /// Takes the tool at `path`, names the app after it, and finds out in the background whether
    /// the hub can run it.
    fn choose(&mut self, path: &std::path::Path) {
        self.cli = path.to_string_lossy().into_owned();
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.id = stem.trim_end_matches("-cli").replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-");
        self.name = self.id.split('-').filter(|word| !word.is_empty()).map(sentence).collect::<Vec<_>>().join(" ");
        let recognized = Arc::new(Mutex::new(None));
        self.recognized = recognized.clone();
        let cli = vec![self.cli.clone()];
        thread::spawn(move || *lock(&recognized) = Some(profiles::has_mcp(&cli)));
    }

    /// Asks for the tool with the system's own file dialog.
    fn pick(&mut self) {
        if let Some(file) = rfd::FileDialog::new().set_title(tr!("The app's command-line tool")).pick_file() {
            self.choose(&file);
        }
    }
}

/// The window for choosing the files an app's engine may use.
struct RootEdit {
    id: String,
    name: String,
    folders: Vec<String>,
    /// Any file, rather than only the folders.
    any: bool,
    /// Whether the engine takes more than one folder.
    several: bool,
    /// Whether the engine saves into one folder only.
    single_save: bool,
    /// Whether any file is every drive: the engine has no file access at all without folders.
    every_drive: bool,
    /// For an engine that saves into one folder only: that folder. With folders, the first of them
    /// unless it is one of them.
    save: String,
    /// Whether the app is on, so it restarts to apply the change.
    running: bool,
}

impl RootEdit {
    /// Adds a folder, or puts it in place of the one folder an engine can have.
    fn add(&mut self, folder: String) {
        if !self.several {
            self.folders.clear();
        }
        if !self.folders.contains(&folder) {
            self.folders.push(folder);
        }
        self.any = false;
    }

    /// The folder it saves into, for an engine that saves into one folder only and is given one.
    fn saving(&self) -> Option<&str> {
        if !self.single_save {
            return None;
        }
        if self.any {
            return self.every_drive.then_some(self.save.as_str());
        }
        self.folders.iter().find(|folder| **folder == self.save).or(self.folders.first()).map(String::as_str)
    }
}

struct Panel {
    shared: Arc<Mutex<Shared>>,
    jobs: Sender<Job>,
    /// The hub's icon, for the header.
    icon: Option<egui::TextureHandle>,
    /// The tab open under the band.
    tab: Tab,
    /// The assistant under the pointer on the map, whose lines stand out.
    focus: Option<String>,
    /// The app the Details open on, when a card was clicked.
    details_focus: Option<String>,
    /// The Details' search, quick filter, and the assistant picked there (by its key).
    details_search: String,
    /// The states and the assistants picked in the Details' filters: none picked lets every app through.
    details_show: Vec<model::Show>,
    details_by: Vec<String>,
    /// The note shown at the bottom, and since when.
    note_seen: Option<(String, Instant)>,
    /// The theme chosen in the panel: `light`, `dark`, or none for the system's.
    theme: Option<String>,
    /// Port fields being edited, by app: what is typed so far.
    ports: HashMap<String, String>,
    custom: Option<CustomForm>,
    /// The file-folder window: app id, app name, the folder being typed.
    root_edit: Option<RootEdit>,
    /// The window of the folders the hub also looks in for apps: the folders as they are being
    /// edited.
    app_folders_edit: Option<Vec<String>>,
    /// The uninstall confirmation: what uninstalling would do, in short and in full.
    uninstall: Option<(uninstall::Summary, Vec<String>)>,
    /// The diagnosis shows its full report.
    show_report: bool,
    /// The languages there are, as the language menu last found them.
    languages: Vec<lang::Language>,
    /// The new-version notice was put away until the panel is next opened.
    newer_dismissed: bool,
    /// The first run: apps found, none added yet. One button then sets them all up, and the rows'
    /// Add buttons step back to an outline.
    first_run: bool,
    /// The apps that aren't installed are unfolded, and all of them are listed.
    absent_open: bool,
    absent_all: bool,
    /// The panel shows made-up apps, for pictures.
    demo: bool,
    /// For taking a picture of the panel: where to save it, and how far along we are.
    screenshot: Option<PathBuf>,
    frames: u32,
    shot_requested: bool,
}

impl Panel {
    fn new(cc: &eframe::CreationContext<'_>) -> Panel {
        lang::choose(&lang::initial());
        style_panel(&cc.egui_ctx, Config::load().theme.as_deref());
        // Made-up apps for the pictures: nothing runs and nothing is saved.
        let scene = std::env::var("CRAFTHUB_PANEL_DEMO").ok().filter(|scene| !scene.is_empty());
        let (mut panel, queue) = Panel::with(&cc.egui_ctx, scene.as_deref());
        if scene.is_none() {
            let (for_worker, ctx) = (panel.shared.clone(), cc.egui_ctx.clone());
            thread::spawn(move || worker(for_worker, queue, ctx));
            // Whether a newer hub is out: asked in the background, at most once a day.
            let (for_check, ctx) = (panel.shared.clone(), cc.egui_ctx.clone());
            thread::spawn(move || {
                if let Ok(Some(newer)) = update_check::newer(false) {
                    lock(&for_check).newer = Some(newer);
                    ctx.request_repaint();
                }
            });
        }
        // Used to take the pictures in the README: save one of the window and close, optionally
        // with an app's diagnosis open.
        panel.screenshot = std::env::var_os("CRAFTHUB_PANEL_SCREENSHOT").map(PathBuf::from);
        let diagnose = std::env::var("CRAFTHUB_PANEL_DIAGNOSE").ok().filter(|_| panel.screenshot.is_some());
        if let Some(id) = diagnose {
            panel.diagnose(&id);
        }
        panel
    }

    /// The panel, with the apps of a demo scene or (none) waiting for the hub's, and where the
    /// jobs it asks for go: to the worker, or to a test.
    fn with(ctx: &egui::Context, scene: Option<&str>) -> (Panel, Receiver<Job>) {
        let icon = decode_png(include_bytes!("../../assets/icons/linux/hicolor/96x96/apps/craft-mcp-hub.png")).map(|(rgba, width, height)| {
            let image = egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
            let smooth = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            ctx.load_texture("icon", image, smooth)
        });
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (jobs, queue) = mpsc::channel();
        if let Some(scene) = scene {
            *lock(&shared) = demo::shared(scene);
        }
        let theme = match scene {
            Some(_) => std::env::var("CRAFTHUB_PANEL_THEME").ok(),
            None => Config::load().theme,
        };
        let mut panel = Panel {
            shared,
            jobs,
            icon,
            tab: Tab::Overview,
            focus: None,
            details_focus: None,
            details_search: String::new(),
            details_show: Vec::new(),
            details_by: Vec::new(),
            note_seen: None,
            theme,
            ports: HashMap::new(),
            custom: None,
            root_edit: None,
            app_folders_edit: None,
            uninstall: None,
            show_report: false,
            languages: lang::available(),
            newer_dismissed: false,
            first_run: false,
            absent_open: false,
            absent_all: false,
            demo: scene.is_some(),
            screenshot: None,
            frames: 0,
            shot_requested: false,
        };
        if let Some(scene) = scene {
            ctx.set_theme(theme::preference(panel.theme.as_deref()));
            theme::follow(ctx);
            demo::arrange(&mut panel, ctx, scene);
        }
        (panel, queue)
    }

    fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// What the engine works on: the open library with its Release button, or the folders it may
    /// use with their Change button.
    fn files_value(&mut self, ui: &mut Ui, app: &App, state: &AppState, busy: bool) {
        ui.spacing_mut().item_spacing.x = 8.0;
        let none = |ui: &mut Ui| drop(ui.label(RichText::new("—").color(th().muted)));
        if !app.configured {
            return none(ui);
        }
        // The text gives way to its button, which stays at the column's right edge.
        let button_room = |ui: &Ui, text: &str| ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.0), th().text).size().x + 14.0 + 8.0;
        if app.profile.library {
            match &state.library {
                Some(library) => {
                    let name = std::path::Path::new(library).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| library.clone());
                    let room = ui.available_width() - button_room(ui, &tr!("Release"));
                    label_up_to(ui, room, RichText::new(tr!("Library: {name}", name = name)).color(th().text)).on_hover_text(library);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(!busy, Flat::new(tr!("Release"), Look::Plain).small())
                            .on_hover_text(tr!("Close it, so the desktop app can open it"))
                            .clicked()
                        {
                            self.send(Job::CloseLibrary(app.id.clone()));
                        }
                    });
                }
                None => {
                    drop(ui.label(RichText::new(tr!("Library: none open")).color(th().muted)).on_hover_text(tr!("The AI client opens the library it needs")))
                }
            }
        } else if let Some(files) = app.files() {
            let room = ui.available_width() - button_room(ui, &tr!("Change…"));
            // Where an app that saves into one folder only saves, when that isn't plain to see.
            let saving = files.save.as_ref().filter(|_| files.folders.len() != 1).map(|save| tr!("It saves only into {folder}.", folder = save));
            match files.folders.as_slice() {
                [] => {
                    let (label, tip) = match &files.drive {
                        // It takes one folder only: for any file, one drive.
                        Some(drive) => (
                            tr!("Any file on {drive}", drive = drive),
                            tr!("This engine takes one folder only, so it is given the drive of your home folder: an AI client can have it open or save any file there."),
                        ),
                        None => (tr!("Any file you can open"), tr!("Not restricted: an AI client can have this engine open or save any file you can.")),
                    };
                    let tip = saving.map_or(tip.clone(), |saving| format!("{tip} {saving}"));
                    label_up_to(ui, room, RichText::new(label).color(th().amber_text)).on_hover_text(tip);
                }
                [only] => drop(label_up_to(ui, room, RichText::new(only).color(th().text)).on_hover_text(only)),
                [first, more @ ..] => {
                    let tip = [Some(files.folders.join("\n")), saving].into_iter().flatten().collect::<Vec<_>>().join("\n");
                    // The count has its own place, so it stays when the first folder is cut short.
                    let count = format!("+{}", more.len());
                    let count_width = ui.painter().layout_no_wrap(count.clone(), FontId::proportional(BODY_SIZE), th().text).size().x + 8.0;
                    label_up_to(ui, room - count_width, RichText::new(first).color(th().text)).on_hover_text(&tip);
                    ui.label(RichText::new(count).color(th().text)).on_hover_text(&tip);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!busy, Flat::new(tr!("Change…"), Look::Plain).small()).clicked() {
                    self.root_edit = Some(RootEdit {
                        id: app.id.clone(),
                        name: app.name.clone(),
                        any: files.any(),
                        several: app.profile.multi_root,
                        single_save: app.profile.single_write_root,
                        every_drive: app.profile.root_required,
                        save: files.save.clone().unwrap_or_else(paths::home_drive),
                        folders: files.folders,
                        running: state.is_on(),
                    });
                }
            });
        } else {
            none(ui);
        }
    }

    /// The port, in a field: typed, then taken on Enter or when the field is left.
    fn port_field(&mut self, ui: &mut Ui, app: &App, busy: bool) {
        if app.port == 0 || !app.installed() {
            ui.label(RichText::new("—").color(th().muted));
            return;
        }
        let mut text = self.ports.get(&app.id).cloned().unwrap_or_else(|| app.port.to_string());
        let field = ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut text)
                .font(FontId::monospace(BODY_SIZE))
                .text_color(th().strong)
                .margin(Margin::symmetric(9, 5))
                .desired_width(45.0)
                .char_limit(5),
        );
        text.retain(|c| c.is_ascii_digit());
        if field.lost_focus() {
            self.ports.remove(&app.id);
            let cancelled = ui.input(|input| input.key_pressed(egui::Key::Escape));
            match text.parse::<u16>() {
                Ok(port) if port != app.port && !cancelled => self.send(Job::SetPort(app.id.clone(), port)),
                _ => {}
            }
        } else if field.has_focus() {
            self.ports.insert(app.id.clone(), text);
        } else {
            self.ports.remove(&app.id);
        }
    }

    /// The windows over the panel, each an `egui::Modal` over the dimmed panel. The last one shown
    /// is on top: what went wrong comes last.
    fn windows(&mut self, ctx: &egui::Context, busy: bool) {
        let diagnosis = lock(&self.shared).diagnosis.clone();
        match diagnosis {
            Some(view) => self.diagnosis_window(ctx, &view, busy),
            None => self.show_report = false,
        }
        self.files_window(ctx, busy);
        self.app_folders_window(ctx, busy);
        self.custom_window(ctx, busy);
        self.uninstall_windows(ctx, busy);
        let failure = lock(&self.shared).failure.clone();
        if let Some(failure) = failure {
            self.failure_window(ctx, &failure);
        }
    }

    /// Opens an app's diagnosis at once, with its checks waiting, and has the worker run them.
    fn diagnose(&mut self, id: &str) {
        let row = lock(&self.shared).rows.iter().find(|row| row.app.id == id).map(|row| (row.app.name.clone(), row.state.is_on()));
        let (name, on) = row.unwrap_or_else(|| (id.to_string(), false));
        lock(&self.shared).diagnosis = Some(DiagnosisView { id: id.to_string(), name, on, planned: doctor::planned(id), checks: Vec::new(), report: None });
        self.send(Job::Diagnose(id.to_string()));
    }

    /// Diagnose: the checks as a list, the fix for what failed in its line, and the full report
    /// one click away.
    fn diagnosis_window(&mut self, ctx: &egui::Context, view: &DiagnosisView, busy: bool) {
        let name = &view.name;
        let running = view.report.is_none();
        // What is wrong: what failed, and what has a fix. Not being in a client is no problem for an
        // app that is off.
        let problem = |check: &Check| check.mark == Mark::Fail || (check.fix.is_some() && (view.on || check.topic != Topic::Client));
        let problems: Vec<&Check> = view.checks.iter().filter(|check| problem(check)).collect();
        let server_up = view.checks.iter().any(|check| check.topic == Topic::Server && check.mark == Mark::Ok);
        let (badge, title, about) = if running {
            (Some(Badge::Working), tr!("Checking {name}…", name = name), tr!("This takes a few seconds."))
        } else if let Some(first) = problems.first() {
            let title = match first.topic {
                Topic::Program => tr!("{name} can't be found", name = name),
                Topic::Client => tr!("{name} is missing from an AI client", name = name),
                Topic::Settings => tr!("{name} runs with old settings", name = name),
                _ => tr!("{name} doesn't answer", name = name),
            };
            let about = if problems.len() == 1 { tr!("One thing to fix.") } else { tr!("{n} things to fix.", n = problems.len()) };
            // What needs the person (a client without it, older settings) is amber, as on its card;
            // what failed is red.
            let needs_you = problems.iter().all(|check| check.mark != Mark::Fail && matches!(check.topic, Topic::Client | Topic::Settings));
            (Some(if needs_you { Badge::Notice } else { Badge::Problem }), title, about)
        } else if !view.on {
            (Some(Badge::Off), tr!("{name} is off", name = name), tr!("Turn it on to use it in your AI clients."))
        } else if server_up {
            (Some(Badge::Good), tr!("{name} is working", name = name), tr!("AI sessions you open now connect to it."))
        } else {
            (Some(Badge::Good), tr!("{name} is ready", name = name), tr!("It starts with the next AI session."))
        };

        let mut close = false;
        let mut fix_clicked: Option<Job> = None;
        let mut turn_on = false;
        let shown = modal(ctx, "diagnosis", DIAGNOSE_WIDTH, |ui| {
            close |= modal_head(ui, badge, &title, &about, true);
            list_box(ui, |ui| {
                for check in &view.checks {
                    let fix = check.fix.as_ref().filter(|_| problem(check)).map(|fix| match fix {
                        Fix::Port(port) => (tr!("Use port {port}", port = port), Job::SetPort(view.id.clone(), *port)),
                        Fix::Restart => (tr!("Restart it"), Job::Restart(view.id.clone())),
                        Fix::TurnOn => (tr!("Add it"), Job::TurnOn(view.id.clone())),
                    });
                    let mark = match check.mark {
                        Mark::Ok => LineMark::Done,
                        Mark::Fail => LineMark::Failed,
                        Mark::Warn | Mark::Unknown => LineMark::Warned,
                        Mark::Off => LineMark::Skipped,
                        Mark::Pending => LineMark::Current,
                    };
                    // What the doctor found comes from the hub, in English: translated as shown.
                    let (name, found) = (lang::any(&check.name), lang::any(&check.found));
                    if check_line(ui, mark, &name, &found, fix.as_ref().map(|(label, _)| label.as_str()), busy) {
                        fix_clicked = fix.map(|(_, job)| job);
                    }
                }
                // While the checks run, the ones still to come: the next is being checked.
                if running {
                    let pending = view.planned.iter().filter(|(topic, name)| !view.checks.iter().any(|check| check.topic == *topic && &check.name == name));
                    for (index, (_, name)) in pending.enumerate() {
                        let (mark, found) = if index == 0 { (LineMark::Current, tr!("checking…")) } else { (LineMark::Waiting, tr!("waiting")) };
                        check_line(ui, mark, &lang::any(name), &found, None, true);
                    }
                }
            });
            // What the fixes do, and what else to know, in a sentence or two.
            if !running && !problems.is_empty() {
                let mut advice: Vec<String> = Vec::new();
                for check in &problems {
                    let line = match (&check.fix, check.topic) {
                        (Some(Fix::Port(_)), _) => tr!("Move {name} to a free port and it starts by itself.", name = name),
                        (Some(Fix::Restart), Topic::Settings) => tr!("Restart it to apply the current settings."),
                        (Some(Fix::Restart), _) => tr!("Restart it to try again: the full report has the engine's last lines."),
                        (Some(Fix::TurnOn), _) => tr!("Add it to every AI client that is on."),
                        (None, Topic::Program) => tr!("Install or update {name} with the ArtCraft launcher.", name = name),
                        (None, _) => continue,
                    };
                    if !advice.contains(&line) {
                        advice.push(line);
                    }
                }
                if problems.iter().any(|check| matches!(check.topic, Topic::Port | Topic::Server | Topic::Engine)) {
                    advice.push(tr!("AI sessions that were open while it wasn't working need to be restarted to reconnect."));
                }
                if !advice.is_empty() {
                    ui.add(egui::Label::new(RichText::new(advice.join(" ")).color(th().text)).wrap());
                }
            }
            if self.show_report {
                if let Some(report) = &view.report {
                    egui::Frame::new().fill(th().window).corner_radius(10).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::both().max_height(220.0).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(report).monospace().size(11.5).color(th().text)).extend());
                        });
                    });
                }
            }
            // The last line: the report's link, and the buttons. An app that is off has Turn on.
            let toggle = if self.show_report { tr!("Hide the full report") } else { tr!("Show the full report") };
            let settled = !running && problems.is_empty();
            let off = settled && !view.on;
            let buttons = match (settled, off) {
                (true, true) => [tr!("Close"), tr!("Turn on")],
                (true, false) => [tr!("Copy report"), tr!("Close")],
                _ => [tr!("Copy report"), tr!("Check again")],
            };
            let stacked = !foot_fits(ui, &toggle, &[&buttons[0], &buttons[1]]);
            if stacked && ui.add_enabled_ui(!running, |ui| window_link(ui, &toggle)).inner.clicked() {
                self.show_report = !self.show_report;
            }
            ui.horizontal(|ui| {
                if !stacked && ui.add_enabled_ui(!running, |ui| window_link(ui, &toggle)).inner.clicked() {
                    self.show_report = !self.show_report;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if off {
                        turn_on = ui.add_enabled(!busy, window_button(tr!("Turn on"), Look::Primary)).clicked();
                        close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                        return;
                    }
                    if settled {
                        close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                    } else if ui.add_enabled(!running && !busy, window_button(tr!("Check again"), Look::Raised)).clicked() {
                        self.diagnose(&view.id);
                    }
                    if ui.add_enabled(!running, window_button(tr!("Copy report"), Look::Raised)).clicked() {
                        ctx.copy_text(view.report.clone().unwrap_or_default());
                        lock(&self.shared).note = Some(Note::done(tr!("Report copied."), tr!("Paste it wherever you ask for help.")));
                    }
                });
            });
        });
        if turn_on {
            // Turned on, then checked again.
            self.send(Job::TurnOn(view.id.clone()));
            self.diagnose(&view.id);
            return;
        }
        if let Some(job) = fix_clicked {
            // Fixed, then checked again.
            self.send(job);
            self.diagnose(&view.id);
        } else if close || shown.should_close() {
            lock(&self.shared).diagnosis = None;
        }
    }

    /// Files it may use: any file, which is where it starts, or only some folders, which can be
    /// added and taken away. An app that saves into one folder only has that folder chosen too.
    fn files_window(&mut self, ctx: &egui::Context, busy: bool) {
        let Some(edit) = &mut self.root_edit else { return };
        // A folder dropped on the window is added to the list (or takes the place of the one
        // folder an engine can have).
        for dropped in ctx.input(|input| input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect::<Vec<_>>()) {
            if dropped.is_dir() {
                edit.add(dropped.to_string_lossy().into_owned());
            }
        }
        let pick = |title: String| rfd::FileDialog::new().set_title(title).pick_folder().map(|folder| folder.to_string_lossy().into_owned());
        let (mut close, mut save) = (false, false);
        let shown = modal(ctx, "files", WINDOW_WIDTH, |ui| {
            let (title, about) = (tr!("Files {name} may use", name = edit.name), tr!("AI clients can open and save files only where you allow it."));
            close |= modal_head(ui, None, &title, &about, true);
            let any = choice(ui, edit.any, &tr!("Any file I can open"), |ui, selected| {
                ui.label(RichText::new(tr!("Any file I can open")).size(14.0).color(th().text));
                ui.add(
                    egui::Label::new(
                        RichText::new(tr!("An AI client could open or overwrite any of your files with {name}.", name = edit.name))
                            .size(12.5)
                            .color(th().amber_text),
                    )
                    .wrap(),
                );
                // It takes one folder only: the drive of the home folder.
                if selected && edit.every_drive && !edit.several {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr!("{name} takes one folder only, so it is given this drive:", name = edit.name)).size(12.5).color(th().muted),
                        )
                        .wrap(),
                    );
                    folder_line(ui, &paths::home_drive(), None, false);
                }
                // It reads from every drive, but saves into one folder.
                if selected && edit.single_save && edit.every_drive {
                    ui.label(RichText::new(tr!("{name} saves into one folder only:", name = edit.name)).size(12.5).color(th().muted));
                    folder_line(ui, &edit.save, None, false);
                    if ui.add(Flat::new(tr!("Choose another folder…"), Look::Raised).height(26.0).padding(11.0)).clicked() {
                        if let Some(folder) = pick(tr!("The folder the app saves into")) {
                            edit.save = folder;
                        }
                    }
                }
            });
            if any {
                edit.any = true;
            }
            let only = choice(ui, !edit.any, &tr!("Only these folders"), |ui, selected| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Only these folders")).size(14.0).color(th().text));
                    let everything = if edit.several { tr!("and everything in them") } else { tr!("and everything in it") };
                    ui.label(RichText::new(everything).size(12.5).color(th().muted));
                });
                if !selected {
                    return;
                }
                if edit.folders.is_empty() {
                    ui.label(RichText::new(tr!("No folder yet: add the first one.")).size(12.5).color(th().muted));
                }
                // Of two folders or more, the one it saves into is marked, and another can be.
                let saving = edit.saving().filter(|_| edit.folders.len() > 1).map(str::to_owned);
                let mut clicked = None;
                for (index, folder) in edit.folders.iter().enumerate() {
                    let here = saving.as_ref().map(|saving| saving == folder);
                    if let Some(click) = folder_line(ui, folder, here, true) {
                        clicked = Some((index, click));
                    }
                }
                match clicked {
                    Some((index, FolderClick::Remove)) => {
                        edit.folders.remove(index);
                    }
                    Some((index, FolderClick::SaveHere)) => edit.save = edit.folders[index].clone(),
                    None => {}
                }
                let add = if edit.several || edit.folders.is_empty() { tr!("+ Add a folder…") } else { tr!("Choose another folder…") };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if window_link(ui, &add).clicked() {
                        if let Some(folder) = pick(tr!("A folder the app may use")) {
                            edit.add(folder);
                        }
                    }
                    ui.label(RichText::new(tr!("or drop one on this window")).size(12.0).color(th().caption));
                });
            });
            if only {
                edit.any = false;
            }
            let note = if edit.running { tr!("{name} restarts to apply it.", name = edit.name) } else { String::new() };
            let stacked = !foot_fits(ui, &note, &[&tr!("Cancel"), &tr!("Save")]);
            let say = |ui: &mut Ui| drop(ui.add(egui::Label::new(RichText::new(&note).size(12.5).color(th().muted)).wrap()));
            if stacked && !note.is_empty() {
                say(ui);
            }
            ui.horizontal(|ui| {
                if !stacked && !note.is_empty() {
                    say(ui);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let ready = edit.any || !edit.folders.is_empty();
                    save = ui.add_enabled(!busy && ready, window_button(tr!("Save"), Look::Primary)).clicked();
                    close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
                });
            });
        });
        if save {
            let folders = if edit.any { Vec::new() } else { edit.folders.clone() };
            let _ = self.jobs.send(Job::SetRoots(edit.id.clone(), folders, edit.saving().map(str::to_owned)));
        }
        if save || close || shown.should_close() {
            self.root_edit = None;
        }
    }

    /// Opens the window of the folders the hub also looks in for apps, with the folders it has.
    pub(crate) fn open_app_folders(&mut self) {
        self.app_folders_edit = Some(lock(&self.shared).app_folders.clone());
    }

    /// Where else to look for apps: portable apps, or apps installed somewhere unusual. Folders are
    /// added (chosen or dropped) and taken away, and kept with Save.
    fn app_folders_window(&mut self, ctx: &egui::Context, busy: bool) {
        let Some(folders) = &mut self.app_folders_edit else { return };
        for dropped in ctx.input(|input| input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect::<Vec<_>>()) {
            let dropped = dropped.to_string_lossy().into_owned();
            if Path::new(&dropped).is_dir() && !folders.contains(&dropped) {
                folders.push(dropped);
            }
        }
        let (mut close, mut save) = (false, false);
        let shown = modal(ctx, "app-folders", WINDOW_WIDTH, |ui| {
            let about = tr!("The hub finds the apps the ArtCraft launcher installs by itself. For portable apps, or apps installed somewhere else, add the folder they are in: the hub looks in it, and in the folders inside it.");
            close |= modal_head(ui, None, &tr!("Where to look for apps"), &about, true);
            if folders.is_empty() {
                ui.label(RichText::new(tr!("No folder yet: the hub looks only where apps are installed.")).size(12.5).color(th().muted));
            }
            let mut taken = None;
            for (index, folder) in folders.iter().enumerate() {
                if let Some(FolderClick::Remove) = folder_line(ui, folder, None, true) {
                    taken = Some(index);
                }
            }
            if let Some(index) = taken {
                folders.remove(index);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if window_link(ui, &tr!("+ Add a folder…")).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().set_title(tr!("A folder with apps")).pick_folder() {
                        let folder = folder.to_string_lossy().into_owned();
                        if !folders.contains(&folder) {
                            folders.push(folder);
                        }
                    }
                }
                ui.label(RichText::new(tr!("or drop one on this window")).size(12.0).color(th().caption));
            });
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    save = ui.add_enabled(!busy, window_button(tr!("Save"), Look::Primary)).clicked();
                    close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
                });
            });
        });
        if save {
            let _ = self.jobs.send(Job::SetAppFolders(folders.clone()));
        }
        if save || close || shown.should_close() {
            self.app_folders_edit = None;
        }
    }

    /// Add a custom app: its command-line tool, dropped or chosen, then its names, filled in from
    /// the file. How to start it is folded away under More options.
    fn custom_window(&mut self, ctx: &egui::Context, busy: bool) {
        let Some(form) = &mut self.custom else { return };
        // A file dropped on the window is the app's command-line tool.
        if let Some(dropped) = ctx.input(|input| input.raw.dropped_files.first().and_then(|file| file.path.clone())) {
            form.choose(&dropped);
        }
        let hovering = ctx.input(|input| !input.raw.hovered_files.is_empty());
        let recognized = *lock(&form.recognized);
        let (mut close, mut add) = (false, false);
        let shown = modal(ctx, "custom", WINDOW_WIDTH, |ui| {
            close |= modal_head(ui, None, &tr!("Add a custom app"), &tr!("A fork or your own build of an ArtCraft app."), true);
            if form.cli.is_empty() {
                if drop_zone(ui, hovering) {
                    form.pick();
                }
                ui.add(
                    egui::Label::new(RichText::new(tr!("It's the file whose name ends in -cli, next to the app's main program.")).size(12.5).color(th().muted))
                        .wrap(),
                );
            } else {
                if chosen_file(ui, &form.cli, recognized) {
                    form.pick();
                }
                // Its names: side by side, or one over the other in a narrow window.
                let hint = tr!("lowercase letters, numbers and dashes");
                let hint_color = if form.id.is_empty() || valid_id(&form.id) { th().caption } else { th().red_text };
                if ui.available_width() < 440.0 {
                    window_field(ui, &tr!("Name"), &mut form.name, false, None);
                    window_field(ui, &tr!("Name the AI clients see"), &mut form.id, true, Some((&hint, hint_color)));
                } else {
                    ui.columns(2, |columns| {
                        window_field(&mut columns[0], &tr!("Name"), &mut form.name, false, None);
                        window_field(&mut columns[1], &tr!("Name the AI clients see"), &mut form.id, true, Some((&hint, hint_color)));
                    });
                }
                if fold(ui, form.more, &tr!("More options"), &tr!("how to start it, where it lists recent libraries")) {
                    form.more = !form.more;
                }
                if form.more {
                    egui::Grid::new("more-options").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                        ui.label(RichText::new(tr!("Start it like")).color(th().text));
                        egui::ComboBox::from_id_salt("like")
                            .width(260.0)
                            .selected_text(if form.like.is_empty() { tr!("work it out from its --help") } else { form.like.clone() })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut form.like, String::new(), tr!("work it out from its --help"));
                                for known in ["lightcraft", "vectorcraft", "photocraft", "figcraft"] {
                                    ui.selectable_value(&mut form.like, known.to_string(), known);
                                }
                            });
                        ui.end_row();
                        ui.label(RichText::new(tr!("Settings folder")).color(th().text));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.settings)
                                .hint_text(tr!("where a photo app lists its recent libraries"))
                                .background_color(th().surface)
                                .margin(Margin::symmetric(12, 9))
                                .desired_width(260.0),
                        );
                        ui.end_row();
                    });
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ready = !form.cli.is_empty() && valid_id(&form.id) && recognized != Some(false);
                add = ui.add_enabled(!busy && ready, window_button(tr!("Add and turn on"), Look::Primary)).clicked();
                close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
            });
        });
        if add {
            let text = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
            let options = AddOptions {
                cli: text(&form.cli.replace('"', "")),
                desktop: None,
                name: text(&form.name),
                like: text(&form.like),
                port: None,
                settings: text(&form.settings).into_iter().collect(),
            };
            let _ = self.jobs.send(Job::AddCustom { id: form.id.trim().to_string(), options });
        }
        if add || close || shown.should_close() {
            self.custom = None;
        }
    }

    /// What went wrong, with the fix as the main button when there is one.
    fn failure_window(&mut self, ctx: &egui::Context, failure: &Failure) {
        let (mut close, mut fix, mut diagnose) = (false, false, false);
        let shown = modal(ctx, "failure", FAILURE_WIDTH, |ui| {
            close |= modal_head(ui, Some(Badge::Problem), &failure.title, "", true);
            // Why comes from the hub, in English: translated as shown.
            ui.add(egui::Label::new(RichText::new(lang::any(&failure.text)).color(th().text)).wrap());
            let link = if failure.app.is_some() { tr!("Diagnose") } else { String::new() };
            let close_label = tr!("Close");
            let mut buttons: Vec<&str> = failure.fix.iter().map(|(label, _)| label.as_str()).collect();
            buttons.push(&close_label);
            let stacked = !foot_fits(ui, &link, &buttons);
            if stacked && !link.is_empty() {
                diagnose = window_link(ui, &link).clicked();
            }
            ui.horizontal(|ui| {
                if !stacked && !link.is_empty() {
                    diagnose = window_link(ui, &link).clicked();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if let Some((label, _)) = &failure.fix {
                        fix = ui.add(window_button(label, Look::Primary)).clicked();
                    }
                    close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                });
            });
        });
        if fix || diagnose || close || shown.should_close() {
            lock(&self.shared).failure = None;
        }
        if let (true, Some(app), Some((_, port))) = (fix, &failure.app, &failure.fix) {
            self.send(Job::MoveAndTurnOn(app.clone(), *port));
        }
        if let (true, Some(app)) = (diagnose, &failure.app) {
            self.diagnose(app);
        }
    }

    /// Uninstalling: first what it will do, then how far along it is, then what it did.
    fn uninstall_windows(&mut self, ctx: &egui::Context, busy: bool) {
        let progress = lock(&self.shared).uninstalling.clone();
        if let Some(progress) = progress {
            return uninstall_progress(ctx, &progress);
        }
        let Some((summary, plan)) = &self.uninstall else { return };
        let (mut close, mut confirm) = (false, false);
        let steps = uninstall_steps(summary);
        let shown = modal(ctx, "uninstall", WINDOW_WIDTH, |ui| {
            if steps.is_empty() {
                close |= modal_head(ui, Some(Badge::Off), &tr!("Uninstall Craft MCP Hub?"), "", true);
                ui.label(RichText::new(tr!("There is nothing to remove.")).color(th().text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                });
                return;
            }
            // Asking first needs the person: amber; the button that removes is the red one.
            close |= modal_head(ui, Some(Badge::Notice), &tr!("Uninstall Craft MCP Hub?"), &tr!("Here is what happens:"), true);
            {
                list_box(ui, |ui| {
                    for (index, (_, step)) in steps.iter().enumerate() {
                        step_line(ui, LineMark::Number(index + 1), step, th().text);
                    }
                })
                .on_hover_text(plan.join("\n"));
            }
            step_line(ui, LineMark::Done, &tr!("Your ArtCraft apps and their files stay as they are."), th().text);
            let note = tr!("Open AI sessions lose these servers.");
            let stacked = !foot_fits(ui, &note, &[&tr!("Cancel"), &tr!("Uninstall")]);
            let say = |ui: &mut Ui| drop(ui.add(egui::Label::new(RichText::new(&note).size(12.5).color(th().muted)).wrap()));
            if stacked {
                say(ui);
            }
            ui.horizontal(|ui| {
                if !stacked {
                    say(ui);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    confirm = ui.add_enabled(!busy, window_button(tr!("Uninstall"), Look::Danger)).clicked();
                    close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
                });
            });
        });
        if confirm {
            let stages = steps.iter().map(|(stage, _)| *stage).collect();
            lock(&self.shared).uninstalling =
                Some(Uninstalling { apps: summary.apps, stages, stage: None, done: Vec::new(), left_over: None, finished: false });
            self.send(Job::Uninstall);
        }
        if confirm || close || shown.should_close() {
            self.uninstall = None;
        }
    }

    /// Saves a picture of the window once it has something to show, then closes it.
    fn take_screenshot(&mut self, ctx: &egui::Context, ready: bool) {
        let Some(path) = self.screenshot.clone() else { return };
        self.frames += 1;
        if ready && self.frames > 40 && !self.shot_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            self.shot_requested = true;
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            if let Ok(file) = std::fs::File::create(&path) {
                let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.size[0] as u32, image.size[1] as u32);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                if let Ok(mut writer) = encoder.write_header() {
                    let _ = writer.write_image_data(image.as_raw());
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

// ---------------------------------------------------------------- windows

/// A window's width, by what it holds.
const DIAGNOSE_WIDTH: f32 = 580.0;
const WINDOW_WIDTH: f32 = 540.0;
const FAILURE_WIDTH: f32 = 500.0;

/// The round mark at the top of a window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Badge {
    Working,
    Good,
    /// Something failed: red.
    Problem,
    /// Something needs the person: amber.
    Notice,
    /// It is off.
    Off,
}

/// A window over the dimmed panel, `width` wide, or as wide as the panel's window lets it be;
/// what doesn't fit in the window's height scrolls. For screen readers it is one dialog, `id`.
fn modal<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> egui::ModalResponse<R> {
    let screen = ctx.screen_rect();
    let narrow = screen.width() < width + 32.0;
    let width = width.min(screen.width() - 24.0);
    let margin = if narrow { 18 } else { 24 };
    let frame = egui::Frame::new().fill(th().popup).corner_radius(14).inner_margin(Margin::same(margin)).shadow(egui::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: th().shadow,
    });
    let group = egui::Id::new(id).with("dialog");
    let shown = egui::Modal::new(egui::Id::new(id)).frame(frame).backdrop_color(Color32::from_black_alpha(130)).show(ctx, |ui| {
        ui.set_width(width - 2.0 * f32::from(margin));
        ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
        let ctx = ui.ctx().clone();
        let height = (screen.height() - 2.0 * f32::from(margin) - 32.0).max(120.0);
        accessible_group(&ctx, group, egui::accesskit::Role::Dialog, id, || scroll_up_to(ui, group.with("scroll"), height, add))
    });
    set_group_bounds(ctx, group, shown.response.rect);
    shown
}

/// What `add` draws, as tall as it is, or `max_height` and scrolling when it is taller. A scroll
/// area in a window or menu over the panel takes its height from the last frame, so it is given
/// the height its content had then, and the panel is drawn again when that changes.
fn scroll_up_to<R>(ui: &mut Ui, id: egui::Id, max_height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let key = id.with("content height");
    let last = ui.ctx().data(|data| data.get_temp::<f32>(key)).unwrap_or(0.0);
    ui.scope(|ui| {
        // When it scrolls, its bar has a place of its own beside it, not over its buttons.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        // A pixel to spare, so what fits doesn't count as scrolling.
        let shown = egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(max_height)
            .min_scrolled_height((last + 1.0).min(max_height))
            .auto_shrink([false, true])
            .show(ui, add);
        if (shown.content_size.y - last).abs() > 0.5 {
            ui.ctx().data_mut(|data| data.insert_temp(key, shown.content_size.y));
            ui.ctx().request_repaint();
        }
        shown.inner
    })
    .inner
}

/// What `add` draws, as one group of this role for screen readers: a window, a menu.
fn accessible_group<R>(ctx: &egui::Context, id: egui::Id, role: egui::accesskit::Role, name: &str, add: impl FnOnce() -> R) -> R {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(role);
        node.set_label(name.to_string());
    });
    ctx.with_accessibility_parent(id, add)
}

/// Where a group is on the screen, once it is drawn.
fn set_group_bounds(ctx: &egui::Context, id: egui::Id, rect: Rect) {
    let scale = f64::from(ctx.pixels_per_point());
    ctx.accesskit_node_builder(id, |node| {
        node.set_bounds(egui::accesskit::Rect {
            x0: f64::from(rect.min.x) * scale,
            y0: f64::from(rect.min.y) * scale,
            x1: f64::from(rect.max.x) * scale,
            y1: f64::from(rect.max.y) * scale,
        })
    });
}

/// The top of a window: its round mark if it has one, its title and a line about it, and × to
/// close it. Returns whether × was clicked.
fn modal_head(ui: &mut Ui, badge: Option<Badge>, title: &str, about: &str, closable: bool) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        if let Some(badge) = badge {
            let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            let center = rect.center();
            let sign = |fill: Color32, color: Color32| {
                ui.painter().circle_filled(center, 20.0, fill);
                ui.painter().text(center, egui::Align2::CENTER_CENTER, "!", FontId::proportional(19.0), color);
            };
            match badge {
                Badge::Working => {
                    ui.painter().circle_filled(center, 20.0, th().raised);
                    paint_spinner(ui, center, 9.0, 2.0);
                }
                Badge::Good => {
                    ui.painter().circle_filled(center, 20.0, th().wash);
                    paint_check(ui.painter(), center, 14.0, th().jade_text);
                }
                Badge::Problem => sign(th().tile_red, th().red_text),
                Badge::Notice => sign(th().tile_amber, th().amber_text),
                Badge::Off => {
                    ui.painter().circle_filled(center, 20.0, th().surface);
                    ui.painter().circle_stroke(center, 6.0, Stroke::new(1.5_f32, th().caption));
                }
            }
        }
        // The title takes what the × leaves it.
        let room = ui.available_width() - if closable { 42.0 } else { 0.0 };
        ui.vertical(|ui| {
            ui.set_max_width(room);
            ui.spacing_mut().item_spacing.y = 3.0;
            // A title alone sits level with the mark.
            if about.is_empty() && badge.is_some() {
                ui.add_space(8.0);
            }
            ui.add(egui::Label::new(RichText::new(title).size(19.0).color(th().strong)).wrap());
            if !about.is_empty() {
                ui.add(egui::Label::new(RichText::new(about).size(13.0).color(th().muted)).wrap());
            }
        });
        if closable {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let (rect, cross) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                cross.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Close")));
                if cross.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(7), th().raised);
                }
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "×", FontId::proportional(18.0), th().muted);
                close = cross.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Close")).clicked();
            });
        }
    });
    close
}

/// The surface a window lists its lines on.
fn list_box(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> egui::Response {
    egui::Frame::new()
        .fill(th().surface)
        .corner_radius(12)
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            add(ui);
        })
        .response
}

/// How a line of a window's list is marked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineMark {
    Done,
    Failed,
    /// Needs the person, or something left to do by hand.
    Warned,
    /// Not there or not running, which may be as it should.
    Skipped,
    /// Being done now.
    Current,
    Waiting,
    /// A step to come, by its number.
    Number(usize),
}

fn paint_mark(ui: &Ui, center: Pos2, mark: LineMark) {
    let painter = ui.painter();
    let glyph = |text: &str, size: f32, color: Color32| {
        painter.text(center, egui::Align2::CENTER_CENTER, text, FontId::proportional(size), color);
    };
    match mark {
        LineMark::Done => paint_check(painter, center, 11.0, th().jade_text),
        LineMark::Failed => glyph("×", 17.0, th().red_text),
        LineMark::Warned => glyph("!", 15.0, th().amber_text),
        LineMark::Skipped => {
            painter.line_segment([center - vec2(4.5, 0.0), center + vec2(4.5, 0.0)], Stroke::new(1.6_f32, th().caption));
        }
        LineMark::Current => paint_spinner(ui, center, 5.5, 1.6),
        LineMark::Waiting => {
            painter.circle_stroke(center, 3.5, Stroke::new(1.3_f32, th().caption));
        }
        LineMark::Number(n) => {
            painter.circle_filled(center, 10.0, th().raised);
            glyph(&n.to_string(), 11.5, th().text);
        }
    }
}

/// A line of a checklist: its mark, its name, what was found, and the button for its fix; tinted
/// red when it failed, amber when it needs the person and has a fix. Returns whether the button
/// was clicked.
fn check_line(ui: &mut Ui, mark: LineMark, name: &str, found: &str, fix: Option<&str>, busy: bool) -> bool {
    let height = 38.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let tint = match mark {
        LineMark::Failed => Some(th().tile_red),
        LineMark::Warned if fix.is_some() => Some(th().tile_amber),
        _ => None,
    };
    if let Some(tint) = tint {
        ui.painter().rect_filled(rect, CornerRadius::same(8), tint);
    }
    paint_mark(ui, pos2(rect.left() + 18.0, rect.center().y), mark);
    let (name_color, found_color) = match mark {
        LineMark::Failed => (th().red_text, th().red_text),
        LineMark::Warned => (th().text, th().amber_text),
        LineMark::Done => (th().text, th().text),
        LineMark::Waiting => (th().text, th().caption),
        _ => (th().text, th().muted),
    };
    let name_width = if rect.width() < 440.0 { 96.0 } else { 116.0 };
    let body = line_height(ui, BODY_SIZE);
    let mut label = cell(ui, rect, 36.0, name_width, body, Layout::left_to_right(Align::Center));
    label.label(RichText::new(name).color(name_color));
    let mut clicked = false;
    let button = fix.map_or(0.0, |fix| ui.painter().layout_no_wrap(fix.to_string(), FontId::proportional(BODY_SIZE), th().text).size().x + 22.0 + 8.0);
    let x = 36.0 + name_width + 10.0;
    let mut value = cell(ui, rect, x, rect.width() - x - button - 8.0, body, Layout::left_to_right(Align::Center));
    value.label(RichText::new(found).color(found_color)).on_hover_text(found);
    if let Some(fix) = fix {
        let mut action = cell(ui, rect, rect.width() - button, button - 8.0, height, Layout::right_to_left(Align::Center));
        clicked = action.add_enabled(!busy, Flat::new(fix, Look::Outline).height(26.0).padding(11.0)).clicked();
    }
    clicked
}

/// A line that says a step in a sentence, after its mark.
fn step_line(ui: &mut Ui, mark: LineMark, text: &str, color: Color32) {
    egui::Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (rect, _) = ui.allocate_exact_size(vec2(20.0, line_height(ui, BODY_SIZE)), Sense::hover());
            paint_mark(ui, rect.center(), mark);
            ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
        });
    });
}

/// Something left to do by hand, in amber, after its mark.
fn left_to_do(ui: &mut Ui, text: &str) {
    egui::Frame::new().fill(th().tile_amber).corner_radius(12).inner_margin(Margin { left: 8, right: 14, top: 10, bottom: 10 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (rect, _) = ui.allocate_exact_size(vec2(20.0, line_height(ui, BODY_SIZE)), Sense::hover());
            paint_mark(ui, rect.center(), LineMark::Warned);
            ui.add(egui::Label::new(RichText::new(text).color(th().text)).wrap());
        });
    });
}

/// A link in jade words, as the panel's own, for what a window also offers.
fn window_link(ui: &mut Ui, text: &str) -> egui::Response {
    link(ui, RichText::new(text).color(th().jade_text), true)
}

/// Words that do something when clicked: a hand over them when they can be, and a link to
/// screen readers.
fn link(ui: &mut Ui, text: RichText, enabled: bool) -> egui::Response {
    let name = text.text().to_string();
    let response = ui.add_enabled(enabled, egui::Label::new(text).sense(Sense::click()));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, enabled, &name));
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// How wide a window's button is, for its words.
fn window_button_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(BODY_SIZE), th().text).size().x + 32.0
}

/// Whether a window's last line holds `note` at the left and these buttons at the right; when it
/// doesn't, the note goes over them.
fn foot_fits(ui: &Ui, note: &str, buttons: &[&str]) -> bool {
    let note = if note.is_empty() { 0.0 } else { ui.painter().layout_no_wrap(note.to_string(), FontId::proportional(BODY_SIZE), th().text).size().x + 16.0 };
    let buttons: f32 = buttons.iter().map(|text| window_button_width(ui, text) + 8.0).sum();
    note + buttons <= ui.available_width()
}

/// A choice in a card: a round button, and what `add` says about it. The chosen card is washed
/// in jade, the others a shade apart. Returns whether the card was clicked. Only a card not chosen
/// yet can be: sensed over the chosen card's buttons, which come before it, the card would take
/// their clicks.
fn choice(ui: &mut Ui, selected: bool, name: &str, add: impl FnOnce(&mut Ui, bool)) -> bool {
    let fill = if selected { th().wash } else { th().surface };
    let card = egui::Frame::new().fill(fill).corner_radius(12).inner_margin(Margin { left: 14, right: 16, top: 14, bottom: 14 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, line_height(ui, 14.0)), Sense::hover());
            if selected {
                ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.5_f32, th().jade));
                ui.painter().circle_filled(rect.center(), 4.0, th().jade);
            } else {
                ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.5_f32, th().caption));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                add(ui, selected);
            });
        });
    });
    // Only the card not chosen takes a click: the chosen one's buttons take their own.
    let response = if selected { card.response } else { card.response.interact(Sense::click()) };
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, name));
    !selected && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// What was clicked in a folder's line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FolderClick {
    Remove,
    SaveHere,
}

/// A folder in the list of those an app may use. `saving`, for an app that saves into one of
/// its folders: whether it saves into this one, said, or could, with a link to make it so.
/// `removable`: with × to take it away.
fn folder_line(ui: &mut Ui, folder: &str, saving: Option<bool>, removable: bool) -> Option<FolderClick> {
    let mut clicked = None;
    egui::Frame::new().fill(th().popup).corner_radius(8).inner_margin(Margin { left: 12, right: 6, top: 2, bottom: 2 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(30.0);
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            let mark = saving.map(|here| if here { tr!("saves here") } else { tr!("Save here") });
            let mark_width =
                mark.as_ref().map_or(0.0, |mark| ui.painter().layout_no_wrap(mark.clone(), FontId::proportional(SMALL_SIZE), th().muted).size().x + 12.0);
            let room = ui.available_width() - if removable { 30.0 } else { 0.0 } - mark_width;
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            label_up_to(ui, room, RichText::new(folder).font(FontId::monospace(12.5)).color(th().text)).on_hover_text(folder);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if removable {
                    let (rect, cross) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                    cross.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Take it away")));
                    if cross.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), th().raised);
                    }
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "×", FontId::proportional(15.0), th().muted);
                    if cross.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Take it away")).clicked() {
                        clicked = Some(FolderClick::Remove);
                    }
                }
                match (saving, mark) {
                    (Some(true), Some(mark)) => drop(ui.label(RichText::new(mark).size(SMALL_SIZE).color(th().jade_text))),
                    (Some(false), Some(mark)) => {
                        let response = link(ui, RichText::new(mark).size(SMALL_SIZE).color(th().muted).underline(), true);
                        let response = response.on_hover_text(tr!("Save what it makes into this folder"));
                        if response.clicked() {
                            clicked = Some(FolderClick::SaveHere);
                        }
                    }
                    _ => {}
                }
            });
        });
    });
    clicked
}

/// A heading that folds what is under it, with a word about what that is when there is room.
/// Returns whether it was clicked.
fn fold(ui: &mut Ui, open: bool, heading: &str, about: &str) -> bool {
    let roomy = ui.available_width() >= 440.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let galley = ui.painter().layout_no_wrap(heading.to_string(), FontId::proportional(BODY_SIZE), th().text);
        let (rect, response) = ui.allocate_exact_size(vec2(16.0 + galley.size().x, 22.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, heading));
        let color = if response.hovered() { th().strong } else { th().text };
        paint_fold(ui.painter(), pos2(rect.left() + 4.0, rect.center().y), open, color);
        ui.painter().galley_with_override_text_color(pos2(rect.left() + 16.0, rect.center().y - galley.size().y / 2.0), galley, color);
        if roomy {
            ui.label(RichText::new(about).size(SMALL_SIZE).color(th().caption));
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    })
    .inner
}

/// Where to drop an app's command-line tool, with a button to choose it instead. Washed in jade
/// while a file is dragged over the window. Returns whether the button was clicked.
fn drop_zone(ui: &mut Ui, hovering: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(12), if hovering { th().wash } else { th().surface });
    dashed_rect(ui.painter(), rect.shrink(0.5), 12.0, Stroke::new(1.2_f32, if hovering { th().jade } else { th().caption }));
    // An arrow pointing down, into the box.
    let arrow = pos2(rect.center().x, rect.top() + 44.0);
    let stroke = Stroke::new(1.6_f32, if hovering { th().jade } else { th().muted });
    ui.painter().line_segment([arrow - vec2(0.0, 9.0), arrow + vec2(0.0, 9.0)], stroke);
    ui.painter().line_segment([arrow + vec2(-6.0, 3.0), arrow + vec2(0.0, 9.0)], stroke);
    ui.painter().line_segment([arrow + vec2(6.0, 3.0), arrow + vec2(0.0, 9.0)], stroke);
    let below = rect.with_min_y(rect.top() + 64.0).with_max_y(rect.bottom() - 16.0);
    let mut inside = cell(ui, below, 0.0, rect.width(), below.height(), Layout::top_down(Align::Center));
    inside.spacing_mut().item_spacing.y = 10.0;
    inside.label(RichText::new(tr!("Drop the app's command-line tool here")).size(14.0).color(th().text));
    inside.add(Flat::new(tr!("or choose the file…"), Look::Raised).height(26.0).padding(11.0)).clicked()
}

/// The tool that was dropped or chosen: its name, whether the hub can run it, and where it is,
/// with a button to choose another. Returns whether that was clicked.
fn chosen_file(ui: &mut Ui, cli: &str, recognized: Option<bool>) -> bool {
    let path = std::path::Path::new(cli);
    let file = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| cli.to_string());
    let folder = path.parent().map(|folder| folder.display().to_string()).unwrap_or_default();
    egui::Frame::new()
        .fill(th().surface)
        .corner_radius(12)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                let center = rect.center();
                match recognized {
                    Some(true) => {
                        ui.painter().circle_filled(center, 15.0, th().wash);
                        paint_check(ui.painter(), center, 11.0, th().jade_text);
                    }
                    Some(false) => {
                        ui.painter().circle_filled(center, 15.0, th().tile_red);
                        ui.painter().text(center, egui::Align2::CENTER_CENTER, "×", FontId::proportional(17.0), th().red_text);
                    }
                    None => {
                        ui.painter().circle_filled(center, 15.0, th().raised);
                        paint_spinner(ui, center, 6.5, 1.6);
                    }
                }
                let change_width = window_button_width(ui, &tr!("Change…"));
                let mut change = false;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.set_max_width(ui.available_width() - change_width - 8.0);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    ui.label(RichText::new(&file).font(FontId::monospace(BODY_SIZE)).color(th().strong));
                    let (verdict, color) = match recognized {
                        Some(true) => (tr!("It has an mcp command, so the hub can run it."), th().jade_text),
                        Some(false) => (tr!("It has no mcp command: the hub can't run it."), th().red_text),
                        None => (tr!("Looking at it…"), th().muted),
                    };
                    ui.add(egui::Label::new(RichText::new(verdict).size(12.5).color(color)).wrap());
                    ui.label(RichText::new(&folder).font(FontId::monospace(11.5)).color(th().caption)).on_hover_text(cli);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    change = ui.add(Flat::new(tr!("Change…"), Look::Raised).height(26.0).padding(11.0)).clicked();
                });
                change
            })
            .inner
        })
        .inner
}

/// A field of a window: its label over it, the field on a fill a shade apart, and a hint under it.
fn window_field(ui: &mut Ui, label: &str, value: &mut String, mono: bool, hint: Option<(&str, Color32)>) -> egui::Response {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.label(RichText::new(label).size(12.0).color(th().muted));
        let font = if mono { FontId::monospace(BODY_SIZE) } else { FontId::proportional(BODY_SIZE) };
        let field =
            ui.add(egui::TextEdit::singleline(value).font(font).background_color(th().surface).margin(Margin::symmetric(12, 9)).desired_width(f32::INFINITY));
        if let Some((hint, color)) = hint {
            ui.add(egui::Label::new(RichText::new(hint).size(SMALL_SIZE).color(color)).wrap());
        }
        field
    })
    .inner
}

/// A sentence from a message that may start in lower case.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The outline of a rounded box in dashes.
fn dashed_rect(painter: &egui::Painter, rect: Rect, radius: f32, stroke: Stroke) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let corners = [
        (pos2(rect.right() - radius, rect.top() + radius), -FRAC_PI_2),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (pos2(rect.left() + radius, rect.bottom() - radius), FRAC_PI_2),
        (pos2(rect.left() + radius, rect.top() + radius), PI),
    ];
    let mut points = vec![pos2(rect.left() + radius, rect.top())];
    for (center, from) in corners {
        for step in 0..=6 {
            let angle = from + FRAC_PI_2 * step as f32 / 6.0;
            points.push(center + radius * vec2(angle.cos(), angle.sin()));
        }
    }
    points.push(points[0]);
    painter.extend(egui::Shape::dashed_line(&points, stroke, 5.0, 4.0));
}

/// What uninstalling will do, in the three parts it does it in, as they read before it begins.
fn uninstall_steps(summary: &uninstall::Summary) -> Vec<(uninstall::Stage, String)> {
    let mut steps = Vec::new();
    if summary.apps > 0 {
        let step = match (summary.apps, summary.clients.as_slice()) {
            (1, []) => tr!("Turn off your app"),
            (n, []) => tr!("Turn off your {n} apps", n = n),
            (1, clients) => tr!("Turn off your app and take it out of {clients}", clients = and_list(clients)),
            (n, clients) => tr!("Turn off your {n} apps and take them out of {clients}", n = n, clients = and_list(clients)),
        };
        steps.push((uninstall::Stage::Apps, step));
    }
    if summary.programs {
        steps.push((uninstall::Stage::Programs, tr!("Delete the Craft MCP Hub app and its programs")));
    }
    if summary.data {
        steps.push((uninstall::Stage::Data, tr!("Delete its settings, logs and downloaded tools")));
    }
    steps
}

/// A part of uninstalling as it reads while it is under way, once done, and before.
fn uninstall_stage(stage: uninstall::Stage, apps: usize) -> [String; 3] {
    match (stage, apps) {
        (uninstall::Stage::Apps, 1) => [
            tr!("Turning off your app and taking it out of your AI clients…"),
            tr!("Turned off your app and took it out of your AI clients"),
            tr!("Turn off your app and take it out of your AI clients"),
        ],
        (uninstall::Stage::Apps, n) => [
            tr!("Turning off your {n} apps and taking them out of your AI clients…", n = n),
            tr!("Turned off your {n} apps and took them out of your AI clients", n = n),
            tr!("Turn off your {n} apps and take them out of your AI clients", n = n),
        ],
        (uninstall::Stage::Programs, _) => {
            [tr!("Deleting the app and its programs…"), tr!("Deleted the app and its programs"), tr!("Delete the app and its programs")]
        }
        (uninstall::Stage::Data, _) => [
            tr!("Deleting its settings, logs and downloaded tools…"),
            tr!("Deleted its settings, logs and downloaded tools"),
            tr!("Delete its settings, logs and downloaded tools"),
        ],
    }
}

/// Uninstalling under way, then what it did.
fn uninstall_progress(ctx: &egui::Context, progress: &Uninstalling) {
    let failures: Vec<&String> = progress.done.iter().filter_map(|(_, _, outcome)| outcome.as_ref().err()).collect();
    let (badge, title, about) = match (progress.finished, failures.is_empty()) {
        (false, _) => (Badge::Working, tr!("Uninstalling Craft MCP Hub…"), tr!("This takes a few seconds.")),
        (true, true) => (Badge::Good, tr!("Craft MCP Hub is uninstalled"), tr!("Thanks for trying it.")),
        (true, false) => (Badge::Problem, tr!("Not everything could be deleted"), tr!("What is left is below.")),
    };
    let mut close = false;
    modal(ctx, "uninstalling", WINDOW_WIDTH, |ui| {
        modal_head(ui, Some(badge), &title, &about, false);
        list_box(ui, |ui| {
            for &stage in &progress.stages {
                let [doing, done, to_do] = uninstall_stage(stage, progress.apps);
                let failed: Vec<&String> =
                    progress.done.iter().filter(|(part, _, _)| *part == stage).filter_map(|(_, _, outcome)| outcome.as_ref().err()).collect();
                if !failed.is_empty() {
                    for why in failed {
                        step_line(ui, LineMark::Failed, &lang::any(&sentence(why)), th().red);
                    }
                } else if progress.finished || progress.stage.is_some_and(|current| current > stage) {
                    step_line(ui, LineMark::Done, &done, th().text);
                } else if progress.stage == Some(stage) {
                    step_line(ui, LineMark::Current, &doing, th().text);
                } else {
                    step_line(ui, LineMark::Waiting, &to_do, th().muted);
                }
            }
        });
        if let Some(left) = &progress.left_over {
            // The fonts have no arrow for "Settings → …".
            left_to_do(ui, &lang::any(&left.replace(" → ", ", then ")));
        }
        if progress.finished {
            step_line(ui, LineMark::Done, &tr!("Your ArtCraft apps are still here."), th().text);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
            });
        } else {
            ui.label(RichText::new(tr!("Keep this window open until it's done.")).size(12.5).color(th().muted));
        }
    });
    if close {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// The menu under a row's ⋯, opened at the button's right edge.
fn more_menu(ui: &Ui, id: egui::Id, button: &egui::Response, add: impl FnOnce(&mut Ui)) {
    menu(ui, id, button, false, add);
}

/// A menu at a button's right edge, under it or, at the bottom of the window, over it.
fn menu(ui: &Ui, id: egui::Id, button: &egui::Response, above: bool, add: impl FnOnce(&mut Ui)) {
    let (at, pivot) = match above {
        true => (button.rect.right_top() - vec2(0.0, 4.0), egui::Align2::RIGHT_BOTTOM),
        false => (button.rect.right_bottom() + vec2(0.0, 4.0), egui::Align2::RIGHT_TOP),
    };
    popup(ui, id, button, at, pivot, 228.0, add);
}

/// A menu `width` wide, whose `pivot` corner is `at`, while `id` is the open popup. A click in it,
/// outside it, or Escape closes it.
fn popup(ui: &Ui, id: egui::Id, button: &egui::Response, at: Pos2, pivot: egui::Align2, width: f32, add: impl FnOnce(&mut Ui)) {
    shown_popup(ui, id, button, at, pivot, width, false, add);
}

/// A menu where several things can be picked: a click in it leaves it open; one outside it, or
/// Escape, closes it.
fn checklist(ui: &Ui, id: egui::Id, button: &egui::Response, at: Pos2, pivot: egui::Align2, width: f32, add: impl FnOnce(&mut Ui)) {
    shown_popup(ui, id, button, at, pivot, width, true, add);
}

#[allow(clippy::too_many_arguments)]
fn shown_popup(ui: &Ui, id: egui::Id, button: &egui::Response, at: Pos2, pivot: egui::Align2, width: f32, keep_open: bool, add: impl FnOnce(&mut Ui)) {
    if !ui.memory(|memory| memory.is_popup_open(id)) {
        return;
    }
    let area = egui::Area::new(id).kind(egui::UiKind::Popup).order(egui::Order::Foreground).fixed_pos(at).pivot(pivot);
    let group = id.with("menu group");
    let shown = area.show(ui.ctx(), |ui| {
        egui::Frame::new().fill(th().surface).stroke(Stroke::new(1.0_f32, th().line)).corner_radius(8).inner_margin(Margin::same(4)).show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            let ctx = ui.ctx().clone();
            let height = (ctx.screen_rect().height() - 24.0).max(120.0);
            accessible_group(&ctx, group, egui::accesskit::Role::Menu, "menu", || scroll_up_to(ui, id.with("scroll"), height, add));
        });
    });
    set_group_bounds(ui.ctx(), group, shown.response.rect);
    let inside = shown.response.contains_pointer();
    let clicked_inside = inside && ui.input(|input| input.pointer.any_click());
    let clicked_outside = button.clicked_elsewhere() && !(keep_open && inside);
    if ui.input(|input| input.key_pressed(egui::Key::Escape)) || clicked_outside || (clicked_inside && !keep_open) {
        ui.memory_mut(|memory| memory.close_popup());
    }
}

/// A line of a menu, lit up under the pointer, with a note under it when it can't be used.
fn menu_item(ui: &mut Ui, text: &str, color: Color32, note: Option<&str>, enabled: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(BODY_SIZE), color);
    let note = note.map(|note| ui.painter().layout_no_wrap(note.to_string(), FontId::proportional(10.5), th().caption));
    let height = if note.is_some() { 42.0 } else { 31.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text));
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), th().button);
    }
    let color = if enabled { color } else { color.gamma_multiply(0.75) };
    match note {
        Some(note) => {
            ui.painter().galley_with_override_text_color(pos2(rect.left() + 12.0, rect.top() + 6.0), galley, color);
            ui.painter().galley(pos2(rect.left() + 12.0, rect.bottom() - 6.0 - note.size().y), note, th().caption);
        }
        None => ui.painter().galley_with_override_text_color(pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0), galley, color),
    }
    response
}

/// A small triangle: pointing down when what it heads is unfolded, right when it is folded.
fn paint_fold(painter: &egui::Painter, center: Pos2, open: bool, color: Color32) {
    let points = if open {
        vec![center + vec2(-4.0, -2.0), center + vec2(4.0, -2.0), center + vec2(0.0, 3.0)]
    } else {
        vec![center + vec2(-2.0, -4.0), center + vec2(3.0, 0.0), center + vec2(-2.0, 4.0)]
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Puts what `add` draws, about `height` high, in the middle of what is left of the window.
fn in_the_middle(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    ui.add_space(((ui.available_height() - height) / 2.0).max(0.0));
    ui.vertical_centered(add);
}

impl eframe::App for Panel {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
    }
}

impl Panel {
    /// One frame of the panel.
    fn draw(&mut self, ctx: &egui::Context) {
        theme::follow(ctx);
        let (rows, loaded, client_rows, note, busy, checks) = {
            let mut shared = lock(&self.shared);
            shared.checks.retain(|_, check| check.at.elapsed() < Duration::from_secs(90));
            (shared.rows.clone(), shared.loaded, shared.clients.clone(), shared.note.clone(), shared.busy.clone(), shared.checks.clone())
        };
        let new_apps = rows.iter().filter(|r| model::present(r) && r.state.kind == StateKind::New).count();
        // The first run: apps found, and none added yet (not even one uninstalled since).
        self.first_run = loaded && new_apps >= 2 && rows.iter().all(|row| !row.app.configured);
        let overview = model::overview(&rows, &client_rows);
        let newer = if self.newer_dismissed { None } else { lock(&self.shared).newer.clone() };
        let has_apps = rows.iter().any(model::present);

        let small = ctx.screen_rect().width() < 600.0;
        let (side, top) = if small { (16, 14) } else { (24, 16) };
        let band = egui::Frame::new().fill(theme::JADE).inner_margin(Margin { left: side, right: side, top, bottom: if small { 18 } else { 24 } });
        egui::TopBottomPanel::top("band").frame(band).show(ctx, |ui| self.band(ui, &overview, loaded, has_apps, new_apps, busy.as_ref(), &client_rows));

        let body = egui::Frame::new().fill(th().window).inner_margin(Margin { left: side, right: side, top: 20, bottom: 12 });
        egui::CentralPanel::default().frame(body).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                match self.tab {
                    Tab::Details if loaded && has_apps => self.details_tab(ui, &rows, &overview, busy.as_ref()),
                    _ => self.overview_tab(ui, &overview, loaded, has_apps, busy.as_ref(), &checks, newer.as_ref(), &client_rows),
                }
                ui.add_space(30.0);
            });
        });

        self.note(ctx, note.as_ref());
        self.windows(ctx, busy.is_some());
        self.take_screenshot(ctx, self.demo || (loaded && busy.is_none()));
    }
}

// ---------------------------------------------------------------- pictures

/// Made-up apps for pictures of the panel: `CRAFTHUB_PANEL_DEMO=<scene>` fills it with them instead
/// of this computer's. Nothing is run and nothing is saved meanwhile. `CRAFTHUB_PANEL_THEME=light`
/// or `dark` draws it in that theme.
///
/// The scenes: `main` (a busy afternoon, with the update notice), `readme` (the same without it,
/// whose version numbers would soon be out of date), `quiet` (nobody using the apps), `many`
/// (thirteen apps in use by five assistants, one window failing), `details`
/// (the Details tab), `menu` (the hub's ··· open), `assistant` (an assistant's menu, its lines
/// standing out), `app-menu` (an app's ··· in Details), `absent` (the apps that aren't installed,
/// unfolded), `rows-1` and `rows-2` (more states an app can be in), `first-run-looking`,
/// `first-run-none` and `first-run-found`, `feedback-working`, `feedback-done`, `feedback-client`,
/// `feedback-checked`, `feedback-problem` and `feedback-copied` (what the hub is doing, and the
/// note after an action), and the windows: `diagnose-checking`, `diagnose-problem`,
/// `diagnose-good`, `diagnose-live`, `files`, `files-any`, `custom-start`, `custom-chosen`,
/// `error`, `uninstall-confirm`, `uninstall-working` and `uninstall-done`; `languages` (the menu
/// with the languages), `clients-more` (adding an assistant), `clients-none`, `clients-gone`,
/// `clients-many` and `clients-hidden` (assistants in other numbers), and `live` (apps with their
/// windows, in Details, with the ··· that adds one).
mod demo {
    use super::*;
    use crafthub::config::{AppConfig, Config, LiveConfig};
    use crafthub::control::Status;

    /// An app as a scene has it.
    #[derive(Clone, Copy)]
    struct Made {
        id: &'static str,
        /// Another id, for a second row of the same app.
        alias: Option<&'static str>,
        port: u16,
        /// The folders it may use: none chosen, or these (none at all for any file).
        roots: Option<&'static [&'static str]>,
        /// Give it folders even though its profile has none.
        confinable: bool,
        kind: StateKind,
        detail: &'static str,
        tip: &'static str,
        sessions: usize,
        library: Option<&'static str>,
        stale: bool,
        missing_from: &'static [&'static str],
        /// Uninstalled (`kind` NotInstalled) while it was on: the clients that still have it.
        left_in: &'static [&'static str],
        free_port: Option<u16>,
        /// What a check found: whether it answered, in a few words.
        check: Option<(bool, &'static str)>,
        /// The row is the app's live server, with this control port; `port` is the live server's.
        live: Option<u16>,
        /// Its chats on the shared engine (or in the window): the client's name as it gives it,
        /// whether it is working, and the seconds since its last request.
        chats: &'static [(&'static str, bool, u64)],
        /// The chats on a private engine of its own, `w1`.
        private: &'static [(&'static str, bool, u64)],
        /// The shape of its work in the last hour: `busy`, `steady`, `earlier`, `crashed`, or none.
        activity: &'static str,
        /// How long its engine has run, in minutes.
        minutes: u64,
    }

    const APP: Made = Made {
        id: "",
        alias: None,
        port: 0,
        roots: None,
        confinable: false,
        kind: StateKind::On,
        detail: "",
        tip: "",
        sessions: 0,
        library: None,
        stale: false,
        missing_from: &[],
        left_in: &[],
        free_port: None,
        check: None,
        live: None,
        chats: &[],
        private: &[],
        activity: "",
        minutes: 0,
    };

    const CLAUDE_CODE: &str = "claude-code 2.1.4";
    const CLAUDE_DESKTOP: &str = "claude-ai 0.14.10";
    const CODEX: &str = "codex-mcp-client 0.46.0";
    const VS_CODE: &str = "Visual Studio Code 1.105.0";
    const CURSOR: &str = "cursor-vscode 1.7.0";

    const PICTURES: Option<&[&str]> = Some(&["C:\\Users\\Public\\Pictures"]);
    const DOCUMENTS: Option<&[&str]> = Some(&["C:\\Users\\Public\\Documents"]);
    const DESKTOP: Option<&[&str]> = Some(&["C:\\Users\\Public\\Desktop\\Designs"]);
    const MUSIC: Option<&[&str]> = Some(&["C:\\Users\\Public\\Music"]);
    const NEW: Made = Made { kind: StateKind::New, detail: "installed, not added yet", ..APP };

    /// Two apps uninstalled after they were added: one no AI client has any more, one Claude
    /// Desktop still has.
    const UNINSTALLED: &[Made] = &[
        Made { id: "photocraft", port: 7801, roots: PICTURES, sessions: 1, chats: &[(CLAUDE_CODE, true, 0)], activity: "busy", minutes: 12, ..APP },
        Made { id: "vectorcraft", port: 7802, kind: StateKind::Off, ..APP },
        Made { id: "cadcraft", port: 7816, kind: StateKind::NotInstalled, detail: "its command-line tool is gone", ..APP },
        Made {
            id: "texturecraft",
            port: 7817,
            kind: StateKind::NotInstalled,
            detail: "its command-line tool is gone, but it is still in Claude Desktop: `crafthub off texturecraft` takes it out",
            left_in: &["Claude Desktop"],
            ..APP
        },
    ];

    /// A busy afternoon: three assistants in four apps, one app that failed and one that isn't in
    /// every assistant yet.
    const MAIN: &[Made] = &[
        Made {
            id: "photocraft",
            port: 7801,
            roots: PICTURES,
            sessions: 3,
            chats: &[(CLAUDE_CODE, true, 0), (CLAUDE_DESKTOP, true, 0)],
            private: &[(CODEX, false, 300)],
            activity: "busy",
            minutes: 52,
            ..APP
        },
        Made { id: "figcraft", port: 7805, roots: DESKTOP, sessions: 1, chats: &[(CLAUDE_CODE, false, 420)], activity: "earlier", minutes: 64, ..APP },
        Made { id: "figcraft", live: Some(7705), port: 7905, sessions: 1, chats: &[(CLAUDE_DESKTOP, false, 300)], activity: "earlier", minutes: 40, ..APP },
        Made { id: "solidcraft", port: 7812, sessions: 1, chats: &[(CODEX, true, 0)], activity: "steady", minutes: 21, ..APP },
        Made {
            id: "wordcraft",
            port: 7806,
            roots: DOCUMENTS,
            sessions: 1,
            chats: &[(CLAUDE_CODE, true, 0)],
            missing_from: &["Codex"],
            activity: "busy",
            minutes: 14,
            ..APP
        },
        Made {
            id: "pdfcraft",
            port: 7804,
            roots: DOCUMENTS,
            kind: StateKind::Error,
            tip: "The engine exits at once: see Diagnose.",
            sessions: 1,
            chats: &[(CLAUDE_CODE, false, 120)],
            activity: "crashed",
            ..APP
        },
        Made { id: "vectorcraft", port: 7802, roots: DOCUMENTS, kind: StateKind::Ready, ..APP },
        Made { id: "lightcraft", port: 7803, kind: StateKind::Off, ..APP },
        Made { id: "gridcraft", port: 7808, ..NEW },
    ];

    /// A busy day for every app and five assistants: how the map holds up with many lines.
    const MANY: &[Made] = &[
        Made {
            id: "photocraft",
            port: 7801,
            sessions: 3,
            chats: &[(CLAUDE_CODE, true, 0), (CLAUDE_DESKTOP, true, 0), (CURSOR, false, 200)],
            activity: "busy",
            minutes: 70,
            ..APP
        },
        Made { id: "vectorcraft", port: 7802, sessions: 2, chats: &[(CLAUDE_CODE, true, 0), (VS_CODE, false, 600)], activity: "steady", minutes: 44, ..APP },
        Made { id: "filmcraft", port: 7811, sessions: 1, chats: &[(CODEX, true, 0)], activity: "busy", minutes: 12, ..APP },
        Made {
            id: "lightcraft",
            port: 7803,
            sessions: 1,
            chats: &[(CLAUDE_DESKTOP, false, 900)],
            library: Some("D:\\Photos\\Holidays 2026"),
            activity: "earlier",
            minutes: 33,
            ..APP
        },
        Made { id: "pdfcraft", port: 7804, sessions: 2, chats: &[(CLAUDE_CODE, true, 0), (CODEX, false, 60)], activity: "busy", minutes: 25, ..APP },
        Made { id: "effectcraft", port: 7813, sessions: 1, chats: &[(VS_CODE, true, 0)], activity: "steady", minutes: 9, ..APP },
        Made { id: "designcraft", port: 7809, sessions: 2, chats: &[(CLAUDE_CODE, false, 300), (CURSOR, true, 0)], activity: "earlier", minutes: 51, ..APP },
        Made { id: "figcraft", port: 7805, sessions: 2, chats: &[(CLAUDE_CODE, true, 0), (CODEX, true, 0)], activity: "busy", minutes: 80, ..APP },
        Made {
            id: "figcraft",
            live: Some(7705),
            port: 7905,
            kind: StateKind::Error,
            tip: "The app closed while it was in use.",
            sessions: 1,
            chats: &[(CLAUDE_DESKTOP, false, 30)],
            ..APP
        },
        Made { id: "wordcraft", port: 7806, sessions: 2, chats: &[(CLAUDE_DESKTOP, true, 0), (VS_CODE, false, 120)], activity: "busy", minutes: 18, ..APP },
        Made { id: "soundcraft", port: 7810, sessions: 1, chats: &[(CURSOR, false, 400)], activity: "earlier", minutes: 40, ..APP },
        Made { id: "deckcraft", port: 7807, sessions: 1, chats: &[(CLAUDE_CODE, true, 0)], activity: "steady", minutes: 6, ..APP },
        Made { id: "gridcraft", port: 7808, sessions: 2, chats: &[(CODEX, true, 0), (CLAUDE_DESKTOP, false, 240)], activity: "busy", minutes: 15, ..APP },
        Made { id: "solidcraft", port: 7812, sessions: 1, chats: &[(CURSOR, true, 0)], activity: "steady", minutes: 22, ..APP },
        Made { id: "anicraft", port: 7814, kind: StateKind::Ready, ..APP },
        Made { id: "cadcraft", port: 7815, kind: StateKind::Off, ..APP },
    ];

    /// The same apps with nobody using them.
    /// One engine that many chats connected to, most of them only connected, as AI clients connect
    /// to every app they know: their names must keep to their column.
    const CROWDED: &[Made] = &[
        Made {
            id: "figcraft",
            port: 7805,
            roots: DESKTOP,
            sessions: 8,
            chats: &[
                (CLAUDE_DESKTOP, false, u64::MAX),
                (CLAUDE_CODE, true, 0),
                (CLAUDE_DESKTOP, false, u64::MAX),
                (CODEX, false, u64::MAX),
                (VS_CODE, false, u64::MAX),
                (CLAUDE_DESKTOP, false, u64::MAX),
                (CURSOR, false, u64::MAX),
                (CLAUDE_CODE, false, u64::MAX),
            ],
            minutes: 18,
            ..APP
        },
        Made { id: "photocraft", port: 7801, roots: PICTURES, kind: StateKind::Ready, ..APP },
        Made { id: "wordcraft", port: 7806, roots: DOCUMENTS, sessions: 1, chats: &[(CLAUDE_DESKTOP, false, 7200)], ..APP },
    ];

    const QUIET: &[Made] = &[
        Made { id: "photocraft", port: 7801, roots: PICTURES, kind: StateKind::Ready, ..APP },
        Made { id: "figcraft", port: 7805, roots: DESKTOP, kind: StateKind::Ready, ..APP },
        Made { id: "wordcraft", port: 7806, roots: DOCUMENTS, sessions: 1, chats: &[(CLAUDE_DESKTOP, false, 7200)], ..APP },
        Made { id: "vectorcraft", port: 7802, roots: DOCUMENTS, kind: StateKind::Ready, ..APP },
        Made { id: "lightcraft", port: 7803, kind: StateKind::Off, ..APP },
    ];

    const ROWS_1: &[Made] = &[
        Made { id: "photocraft", port: 7801, roots: PICTURES, detail: "2 sessions", sessions: 2, check: Some((true, "24 tools, 180 ms")), ..APP },
        Made { id: "vectorcraft", port: 7802, roots: DOCUMENTS, detail: "no sessions", check: Some((false, "no answer in 10 s")), ..APP },
        Made { id: "pdfcraft", port: 7804, roots: DOCUMENTS, kind: StateKind::Ready, detail: "starts with the next session", ..APP },
        Made { id: "wordcraft", port: 7806, roots: DOCUMENTS, kind: StateKind::Starting, detail: "the engine is getting ready", ..APP },
        Made { id: "figcraft", port: 7805, roots: DESKTOP, kind: StateKind::Error, tip: "The engine exits at once: see Diagnose.", ..APP },
        Made { id: "lightcraft", port: 7803, kind: StateKind::PortBusy, tip: "Port 7803 is used by another program.", free_port: Some(7811), ..APP },
    ];

    const ROWS_2: &[Made] = &[
        Made { id: "gridcraft", port: 7808, detail: "no sessions", stale: true, ..APP },
        Made { id: "deckcraft", port: 7807, roots: DOCUMENTS, detail: "no sessions", missing_from: &["Codex"], ..APP },
        Made {
            id: "lightcraft",
            alias: Some("lightcraft-holidays"),
            port: 7803,
            detail: "1 session",
            sessions: 1,
            library: Some("D:\\Photos\\Holidays 2026"),
            ..APP
        },
        Made { id: "designcraft", port: 7809, roots: Some(&[]), confinable: true, kind: StateKind::Off, ..APP },
        Made { id: "soundcraft", port: 7810, roots: MUSIC, confinable: true, kind: StateKind::Off, ..APP },
        Made { id: "photocraft", alias: Some("photocraft-menu"), port: 7801, roots: PICTURES, detail: "2 sessions", sessions: 2, ..APP },
    ];

    const LIVE: &[Made] = &[
        Made { id: "photocraft", port: 7801, roots: PICTURES, sessions: 1, chats: &[(CLAUDE_CODE, true, 0)], activity: "busy", minutes: 35, ..APP },
        Made { id: "figcraft", port: 7805, roots: DESKTOP, sessions: 1, chats: &[(CLAUDE_CODE, false, 600)], activity: "earlier", minutes: 80, ..APP },
        Made { id: "figcraft", live: Some(7705), port: 7905, sessions: 1, chats: &[(CLAUDE_DESKTOP, true, 0)], activity: "steady", minutes: 22, ..APP },
        Made { id: "wordcraft", port: 7806, roots: DOCUMENTS, sessions: 1, chats: &[(CODEX, false, 240)], activity: "earlier", minutes: 51, ..APP },
        Made { id: "wordcraft", live: Some(7706), port: 7906, kind: StateKind::Ready, ..APP },
        Made { id: "vectorcraft", port: 7802, roots: DOCUMENTS, kind: StateKind::Ready, ..APP },
    ];

    const FOUND: &[Made] = &[
        Made { id: "photocraft", port: 7801, ..NEW },
        Made { id: "vectorcraft", port: 7802, ..NEW },
        Made { id: "lightcraft", port: 7803, ..NEW },
        Made { id: "pdfcraft", port: 7804, ..NEW },
        Made { id: "figcraft", port: 7805, ..NEW },
        Made { id: "wordcraft", port: 7806, ..NEW },
        Made { id: "gridcraft", port: 7808, ..NEW },
        Made { id: "shapecraft", port: 7821, ..NEW },
    ];

    /// Apps in the catalog that the made-up computer doesn't have.
    const ABSENT: &[&str] = &[
        "filmcraft",
        "effectcraft",
        "anicraft",
        "cadcraft",
        "texturecraft",
        "materialcraft",
        "solidcraft",
        "mailcraft",
        "craft-anything",
        "figcraft",
        "wordcraft",
    ];

    fn label(kind: StateKind) -> &'static str {
        match kind {
            StateKind::NotInstalled => "Not installed",
            StateKind::New => "New",
            StateKind::Off => "Off",
            StateKind::Other => "Other setup",
            StateKind::Ready => "Ready",
            StateKind::Starting => "Starting",
            StateKind::On => "On",
            StateKind::Error => "Error",
            StateKind::PortBusy => "Port in use",
        }
    }

    fn state(kind: StateKind) -> AppState {
        AppState {
            kind,
            label: label(kind).to_string(),
            detail: String::new(),
            tip: String::new(),
            library: None,
            status: None,
            stale: false,
            partial: None,
            missing_from: Vec::new(),
            left_in: Vec::new(),
        }
    }

    /// The work of the last hour, minute by minute, in a shape.
    fn activity(shape: &str, seed: u64) -> Vec<u32> {
        let step = |state: u64| state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let mut state = step(seed);
        (0..60)
            .map(|minute| {
                state = step(state);
                let noise = 0.55 + (state >> 33) as f64 / (1u64 << 31) as f64 * 0.9;
                let t = f64::from(minute) / 59.0;
                let level = match shape {
                    "busy" => 2.0 + 10.0 * t.powf(1.5),
                    "steady" => 5.0,
                    "earlier" if t < 0.8 => 9.0 * (1.0 - (t - 0.45).abs() * 2.0).max(0.0),
                    "crashed" if minute < 57 => 3.0 + 6.0 * t,
                    _ => 0.0,
                };
                (level * noise).round() as u32
            })
            .collect()
    }

    /// What a made-up app's server says about itself.
    fn status(id: &str, made: &Made) -> Status {
        use crafthub::control::{ChatStatus, EngineStatus, ProgramStatus, WorkspaceStatus};
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let chats = |list: &[(&str, bool, u64)]| {
            list.iter().map(|(client, working, idle)| ChatStatus { client: client.to_string(), working: *working, idle_for: Some(*idle) }).collect::<Vec<_>>()
        };
        let pid = 3000 + u32::from(made.port) % 1000 * 7;
        let workspaces = if made.private.is_empty() {
            Vec::new()
        } else {
            let chats = chats(made.private);
            vec![WorkspaceStatus {
                name: "w1".to_string(),
                state: "ready".to_string(),
                pid: pid + 1096,
                sessions: chats.len(),
                chats,
                memory: 236 << 20,
                started_at: now.saturating_sub(8 * 60),
                ..WorkspaceStatus::default()
            }]
        };
        let failed = made.kind == StateKind::Error;
        // Memory as the apps hold it, roughly; SolidCraft's engine starts a modelling kernel.
        let memory = if failed { 0 } else { (180 + u64::from(made.port % 9) * 37) << 20 };
        let programs = if id == "solidcraft" {
            vec![ProgramStatus { pid: pid + 128, name: "solidcraft-kernel".to_string(), memory: 88 << 20, started_at: now.saturating_sub(made.minutes * 60) }]
        } else {
            Vec::new()
        };
        Status {
            app: id.to_string(),
            port: made.port,
            pid,
            started_at: now.saturating_sub(made.minutes * 60 + 4800),
            engine: EngineStatus {
                state: if failed { "failed" } else { "ready" }.to_string(),
                pid: if failed { 0 } else { pid + 120 },
                started_at: now.saturating_sub(made.minutes * 60),
                memory,
                programs,
                ..EngineStatus::default()
            },
            memory: 6 << 20,
            sessions: made.sessions,
            chats: chats(made.chats),
            activity: activity(made.activity, u64::from(made.port)),
            workspaces,
            ..Status::default()
        }
    }

    /// The rows of the made-up apps, and of the ones the computer doesn't have.
    fn rows(made: &[Made], absent: &[&str]) -> Vec<Row> {
        // The apps' names, taglines and colours come from the catalog; the rest is made up here.
        let program = std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned();
        let mut config = Config::default();
        for app in made.iter().filter(|app| app.live.is_none()) {
            let saved = AppConfig {
                port: app.port,
                cli: vec![program.clone()],
                roots: app.roots.map(|roots| roots.iter().map(|root| root.to_string()).collect()),
                root_flags: app.confinable.then(|| vec!["--read-root".to_string(), "--write-root".to_string()]),
                ..AppConfig::default()
            };
            config.apps.insert(app.id.to_string(), saved);
        }
        for app in made {
            if let (Some(control), Some(saved)) = (app.live, config.apps.get_mut(app.id)) {
                saved.live = Some(LiveConfig { port: app.port, control });
            }
        }
        let hub = Hub { config, catalog: catalog::load() };
        let mut rows: Vec<Row> = made
            .iter()
            .filter_map(|made| {
                let id = if made.live.is_some() { hub::live_id(made.id) } else { made.id.to_string() };
                let mut app = hub.app(&id)?;
                app.configured = made.kind != StateKind::New;
                if let Some(alias) = made.alias {
                    app.id = alias.to_string();
                }
                let mut state = state(made.kind);
                state.detail = made.detail.to_string();
                state.tip = made.tip.to_string();
                state.library = made.library.map(str::to_string);
                state.stale = made.stale;
                state.missing_from = made.missing_from.to_vec();
                state.left_in = made.left_in.to_vec();
                if made.kind == StateKind::NotInstalled {
                    (app.cli, app.fetchable) = (None, false);
                }
                if made.kind == StateKind::On || made.live.is_some() || !made.chats.is_empty() {
                    state.status = Some(status(&app.id, made));
                }
                let live_set_up = made.live.is_none() && hub.config.apps.get(made.id).is_some_and(|saved| saved.live.is_some());
                Some(Row { app, state, free_port: made.free_port, live_set_up })
            })
            .collect();
        let plain = Hub { config: Config::default(), catalog: catalog::load() };
        for id in absent {
            if let Some(mut app) = plain.app(id) {
                (app.cli, app.fetchable, app.configured) = (None, false, false);
                rows.push(Row { app, state: state(StateKind::NotInstalled), free_port: None, live_set_up: false });
            }
        }
        rows
    }

    /// The panel as the scene shows it.
    pub(super) fn shared(scene: &str) -> Shared {
        let (made, absent): (&[Made], &[&str]) = match scene {
            "rows-1" => (ROWS_1, &[]),
            "rows-2" => (ROWS_2, ABSENT),
            "first-run-looking" => (&[], &[]),
            "first-run-none" => (&[], ABSENT),
            "first-run-found" => (FOUND, &[]),
            "live" => (LIVE, &[]),
            "quiet" => (QUIET, ABSENT),
            "many" | "many-details" => (MANY, &[]),
            "crowded" => (CROWDED, &[]),
            "uninstalled" => (UNINSTALLED, &["filmcraft", "anicraft"]),
            _ => (MAIN, ABSENT),
        };
        let checks = made
            .iter()
            .filter_map(|made| {
                let (ok, short) = made.check?;
                let short = lang::any(short);
                Some((made.id.to_string(), CheckResult { ok, short: short.clone(), text: short, at: Instant::now() }))
            })
            .collect();
        let busy = match scene {
            "rows-2" => {
                Some(Busy {
                    text: tr!("Turning on {name}…", name = "SoundCraft"), doing: tr!("Turning on…"), app: Some("soundcraft".to_string()), step: None
                })
            }
            "feedback-working" => Some(Busy {
                text: tr!("Turning on {name}…", name = "GridCraft"),
                doing: tr!("Turning on…"),
                app: Some("gridcraft".to_string()),
                step: Some((1, 2)),
            }),
            _ => None,
        };
        let note = match scene {
            "feedback-done" => Some(Note::done(tr!("{n} new apps are on.", n = 2), tr!("Open a new AI session to use them."))),
            "feedback-client" => Some(Note::done(
                tr!("{client} has your {n} apps now.", client = "Claude Desktop", n = 4),
                tr!("Restart {client} to load them.", client = "Claude Desktop"),
            )),
            "feedback-checked" => Some(Note::done(tr!("All {n} apps that are on answer.", n = 4), "")),
            "feedback-problem" => {
                Some(Note::problem(tr!("{name} doesn't answer.", name = "VectorCraft"), &tr!("See what's wrong"), Link::Diagnose("vectorcraft".to_string())))
            }
            "feedback-copied" => Some(Note::done(tr!("Update command copied."), tr!("Paste it into a terminal, then come back here."))),
            _ => None,
        };
        let newer = !matches!(scene, "readme" | "live" | "first-run-looking" | "first-run-none" | "first-run-found");
        // The built-in clients, a few of them found and turned on, or none for "clients-none".
        let (found, on): (&[&str], &[&str]) = match scene {
            "clients-none" => (&[], &[]),
            "clients-gone" => (&["claude-code"], &["claude-code", "cursor"]),
            "many" => (&["claude-code", "claude-desktop", "vscode", "codex", "cursor"], &["claude-code", "claude-desktop", "codex", "vscode", "cursor"]),
            "clients-many" | "clients-hidden" => (
                &["claude-code", "claude-desktop", "vscode", "codex", "gemini-cli", "antigravity", "copilot-cli"],
                &["claude-code", "claude-desktop", "vscode", "codex", "antigravity", "copilot-cli", "zed"],
            ),
            _ => (&["claude-code", "claude-desktop", "vscode", "codex"], &["claude-code", "claude-desktop", "codex"]),
        };
        let clients = clients::all_in(&Config::default())
            .into_iter()
            .map(|client| ClientRow {
                id: client.id,
                name: client.name,
                found: found.contains(&client.id),
                enabled: on.contains(&client.id),
                needs_restart: client.needs_restart,
                file: home_as_tilde(&client.settings_file()),
            })
            .collect();
        Shared {
            rows: rows(made, absent),
            loaded: scene != "first-run-looking",
            clients,
            note,
            busy,
            checks,
            diagnosis: diagnosis(scene),
            failure: (scene == "error").then(|| Failure {
                title: tr!("{name} couldn't turn on.", name = "PhotoCraft").trim_end_matches('.').to_string(),
                text: tr!(
                    "{why}, so its server can't start there. Port {free} is free.",
                    why = lang::any("Port 7801 is already used by another program"),
                    free = 7811
                ),
                app: Some("photocraft".to_string()),
                fix: Some((tr!("Use port {port} and turn on", port = 7811), 7811)),
            }),
            uninstalling: uninstalling(scene),
            newer: newer.then(|| Newer { version: "0.7.0".to_string(), url: update_check::RELEASES_URL.to_string() }),
            ..Shared::default()
        }
    }

    /// The diagnosis a scene shows: under way, with a problem, or with all well.
    fn diagnosis(scene: &str) -> Option<DiagnosisView> {
        let check = |topic, name: &str, mark, found: &str, fix| Check { topic, name: name.to_string(), mark, found: found.to_string(), fix };
        let program = |version: &str| check(Topic::Program, "Program", Mark::Ok, version, None);
        let files = |folder: &str| check(Topic::Files, "Files", Mark::Ok, &format!("only {folder}"), None);
        let clients = || [check(Topic::Client, "Claude Code", Mark::Ok, "has it", None), check(Topic::Client, "Codex", Mark::Ok, "has it", None)];
        let topics = [Topic::Program, Topic::Files, Topic::Server, Topic::Engine, Topic::Client, Topic::Client];
        let names = ["Program", "Files", "Server", "Engine", "Claude Code", "Codex"];
        let planned: Vec<(Topic, String)> = topics.into_iter().zip(names.map(str::to_string)).collect();
        let report = |name: &str| Some(format!("DIAGNOSIS  {name}  ·  made up for a picture\n\n[OK]  Program   …\n[OK]  Files     …"));
        let view = |id: &str, name: &str, checks: Vec<Check>, report: Option<String>| DiagnosisView {
            id: id.to_string(),
            name: name.to_string(),
            on: true,
            planned: planned.clone(),
            checks,
            report,
        };
        match scene {
            "diagnose-checking" => Some(view("photocraft", "PhotoCraft", vec![program("photocraft-cli 0.23.1"), files("C:\\Users\\Public\\Pictures")], None)),
            "diagnose-problem" => {
                let mut checks = vec![
                    program("vectorcraft-cli 0.24.1"),
                    files("C:\\Users\\Public\\Documents"),
                    check(Topic::Port, "Port 7802", Mark::Fail, "used by another program", Some(Fix::Port(7812))),
                    check(Topic::Server, "Server", Mark::Off, "not running: it can't start on a busy port", None),
                ];
                checks.extend(clients());
                Some(view("vectorcraft", "VectorCraft", checks, report("VectorCraft")))
            }
            "diagnose-live" => {
                let mut checks = vec![
                    program("figcraft-cli 0.18.1"),
                    check(Topic::App, "App", Mark::Ok, "open, on control port 7705", None),
                    files(DESKTOP.unwrap_or_default()[0]),
                    check(Topic::Server, "Server", Mark::Ok, "running on port 7905, for 5 minutes", None),
                    check(Topic::Engine, "Engine", Mark::Ok, "ready, with 20 tools", None),
                ];
                checks.extend(clients());
                let mut view = view("figcraft-live", "FigCraft Live", checks, report("FigCraft Live"));
                view.planned.insert(1, (Topic::App, "App".to_string()));
                Some(view)
            }
            "diagnose-client" => {
                let mut checks = vec![
                    program("wordcraft-cli 0.20.1"),
                    files(r"C:\Users\Public\Documents"),
                    check(Topic::Server, "Server", Mark::Ok, "running on port 7806, for 2 hours", None),
                    check(Topic::Engine, "Engine", Mark::Ok, "ready, with 31 tools", None),
                    check(Topic::Client, "Claude Code", Mark::Ok, "has it", None),
                ];
                checks.push(check(Topic::Client, "Codex", Mark::Warn, "doesn't have it", Some(Fix::TurnOn)));
                Some(view("wordcraft", "WordCraft", checks, report("WordCraft")))
            }
            "diagnose-off" => {
                let checks = vec![
                    program("lightcraft-cli 0.12.0"),
                    check(Topic::Files, "Files", Mark::Ok, "any file you can open", None),
                    check(Topic::Server, "Server", Mark::Off, "not running", None),
                    check(Topic::Client, "Claude Code", Mark::Off, "doesn't have it", Some(Fix::TurnOn)),
                ];
                let mut view = view("lightcraft", "LightCraft", checks, report("LightCraft"));
                view.on = false;
                Some(view)
            }
            "diagnose-good" => {
                let mut checks = vec![
                    program("photocraft-cli 0.23.1"),
                    files("C:\\Users\\Public\\Pictures"),
                    check(Topic::Server, "Server", Mark::Ok, "running on port 7801, for 2 hours", None),
                    check(Topic::Engine, "Engine", Mark::Ok, "ready, with 24 tools", None),
                ];
                checks.extend(clients());
                Some(view("photocraft", "PhotoCraft", checks, report("PhotoCraft")))
            }
            _ => None,
        }
    }

    /// Uninstalling as a scene shows it: under way, or done.
    fn uninstalling(scene: &str) -> Option<Uninstalling> {
        use uninstall::Stage;
        let stages = vec![Stage::Apps, Stage::Programs, Stage::Data];
        match scene {
            "uninstall-working" => Some(Uninstalling { apps: 4, stages, stage: Some(Stage::Programs), done: Vec::new(), left_over: None, finished: false }),
            "uninstall-done" => {
                let done = stages.iter().map(|stage| (*stage, String::new(), Ok(()))).collect();
                let bin = "C:\\Users\\Public\\.crafthub\\bin";
                let left_over = format!(
                    "Delete {bin} once this window is closed, and take it out of your PATH (Settings → \"Edit environment variables for your account\")."
                );
                Some(Uninstalling { apps: 4, stages, stage: None, done, left_over: Some(left_over), finished: true })
            }
            _ => None,
        }
    }

    /// What the scene has open: a row's ⋯ menu, the apps that aren't installed, a window.
    pub(super) fn arrange(panel: &mut Panel, ctx: &egui::Context, scene: &str) {
        match scene {
            "rows-2" => {
                panel.tab = Tab::Details;
                ctx.memory_mut(|memory| memory.open_popup(egui::Id::new(("more", "photocraft-menu"))));
            }
            "absent" => panel.absent_open = true,
            "languages" | "menu" => ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("hub menu"))),
            "details" | "many-details" | "crowded" => panel.tab = Tab::Details,
            "details-states" => {
                panel.tab = Tab::Details;
                panel.details_show = vec![model::Show::InUse, model::Show::NeedYou];
                ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("details states")));
            }
            "details-assistants" => {
                panel.tab = Tab::Details;
                panel.details_by = vec!["codex".to_string()];
                ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("details assistants")));
            }
            "app-menu" | "live" => {
                panel.tab = Tab::Details;
                ctx.memory_mut(|memory| memory.open_popup(egui::Id::new(("more", "photocraft"))));
            }
            "assistant" => {
                panel.focus = Some("claude-code".to_string());
                ctx.memory_mut(|memory| memory.open_popup(egui::Id::new(("assistant", "claude-code")).with("menu")));
            }
            "clients-more" | "clients-none" | "clients-hidden" => ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("add an assistant"))),
            "files" => {
                panel.root_edit = Some(RootEdit {
                    id: "photocraft".to_string(),
                    name: "PhotoCraft".to_string(),
                    folders: vec!["C:\\Users\\Public\\Pictures".to_string(), "D:\\Photos\\Edits".to_string()],
                    any: false,
                    several: true,
                    single_save: true,
                    every_drive: true,
                    save: "D:\\Photos\\Edits".to_string(),
                    running: true,
                })
            }
            "files-any" => {
                panel.root_edit = Some(RootEdit {
                    id: "photocraft".to_string(),
                    name: "PhotoCraft".to_string(),
                    folders: Vec::new(),
                    any: true,
                    several: true,
                    single_save: true,
                    every_drive: true,
                    save: "C:\\".to_string(),
                    running: true,
                })
            }
            "app-folders" => {
                let folders = vec!["D:\\Portable\\ArtCraft".to_string(), "E:\\Apps".to_string()];
                lock(&panel.shared).app_folders = folders;
                panel.open_app_folders();
            }
            "app-folders-none" => panel.open_app_folders(),
            "custom-start" => panel.custom = Some(CustomForm::default()),
            "custom-chosen" => {
                panel.custom = Some(CustomForm {
                    cli: "C:\\Tools\\Chromaforge\\chromaforge-cli.exe".to_string(),
                    id: "chromaforge".to_string(),
                    name: "Chromaforge".to_string(),
                    recognized: Arc::new(Mutex::new(Some(true))),
                    ..CustomForm::default()
                })
            }
            "uninstall-confirm" => {
                let summary = uninstall::Summary { apps: 4, clients: vec!["Claude Code", "Claude Desktop", "Codex"], programs: true, data: true };
                panel.uninstall = Some((summary, Vec::new()));
            }
            "uninstall-nothing" => {
                let summary = uninstall::Summary { apps: 0, clients: Vec::new(), programs: false, data: false };
                panel.uninstall = Some((summary, Vec::new()));
            }
            _ => {}
        }
    }
}

/// A PNG built into the program, as RGBA pixels with its width and height.
fn decode_png(picture: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut reader = png::Decoder::new(picture).read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut rgba).ok()?;
    rgba.truncate(frame.buffer_size());
    let plain = frame.color_type == png::ColorType::Rgba && frame.bit_depth == png::BitDepth::Eight;
    plain.then_some((rgba, frame.width, frame.height))
}

/// The hub's icon, from the picture built into the program.
fn window_icon() -> Option<egui::IconData> {
    // On macOS the icon sits on the system's icon grid, with a margin, so it is the size of the
    // other apps' icons in the Dock. Elsewhere it is the rounded square Windows and Linux use (the
    // same picture as the largest size in the Windows icon file).
    #[cfg(target_os = "macos")]
    let picture = &include_bytes!("../../assets/icons/macos/craft-mcp-hub-512.png")[..];
    #[cfg(not(target_os = "macos"))]
    let picture = &include_bytes!("../../assets/icons/linux/hicolor/256x256/apps/craft-mcp-hub.png")[..];
    let (rgba, width, height) = decode_png(picture)?;
    Some(egui::IconData { rgba, width, height })
}

fn main() -> eframe::Result {
    // `CRAFTHUB_PANEL_SIZE=800x500` opens the window at that size, to take a picture of it small.
    let size = std::env::var("CRAFTHUB_PANEL_SIZE").ok().and_then(|size| {
        let (width, height) = size.split_once('x')?;
        Some([width.parse::<f32>().ok()?, height.parse::<f32>().ok()?])
    });
    // The app id (Wayland) and window class (X11) are the name of the desktop file `crafthub
    // install-app` makes on Linux, so the desktop gives the window that entry's name and icon.
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Craft MCP Hub")
        .with_app_id(crafthub::linuxapp::APP_ID)
        .with_inner_size(size.unwrap_or([1000.0, 804.0]))
        .with_min_inner_size([480.0, 320.0]);
    // The window's own icon: its title bar, the taskbar, the dock.
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(crafthub::linuxapp::APP_ID, options, Box::new(|cc| Ok(Box::new(Panel::new(cc)))))
}

#[cfg(test)]
#[path = "../panel/ui_tests.rs"]
mod ui_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn names(cards: &[model::Card]) -> Vec<&str> {
        cards.iter().map(|card| card.name.as_str()).collect()
    }

    /// An app uninstalled after it was added waits with the apps not installed; one an AI client
    /// still has is on the map with what to do, and said in words at the top.
    #[test]
    fn an_uninstalled_app_is_shown_only_while_a_client_still_has_it() {
        let shared = demo::shared("uninstalled");
        let overview = model::overview(&shared.rows, &shared.clients);
        let absent: Vec<&str> = overview.not_installed.iter().map(|(name, _)| name.as_str()).collect();
        assert!(absent.contains(&"CADCraft") && !absent.contains(&"TextureCraft"), "{absent:?}");
        assert_eq!(names(&overview.in_use), ["PhotoCraft", "TextureCraft"]);
        assert_eq!(names(&overview.not_in_use), ["VectorCraft"]);
        let texturecraft = &overview.in_use[1];
        assert_eq!(texturecraft.state, model::CardState::Uninstalled);
        assert_eq!(texturecraft.problem, Some(model::Problem::Uninstalled(vec!["Claude Desktop"])));
        assert_eq!(model::fix_words(texturecraft.problem.as_ref().unwrap()), "Turn off");
        assert_eq!(model::in_words(&overview), "TextureCraft is uninstalled but still in Claude Desktop.");
        let present: Vec<&str> = shared.rows.iter().filter(|row| model::present(row)).map(|row| row.app.name.as_str()).collect();
        assert_eq!(present, ["PhotoCraft", "VectorCraft", "TextureCraft"]);
    }

    #[test]
    fn the_overview_shows_who_is_using_what() {
        let shared = demo::shared("readme");
        let overview = model::overview(&shared.rows, &shared.clients);
        // The apps chats are using, and the one that failed, on the map; the rest below it.
        assert_eq!(names(&overview.in_use), ["PhotoCraft", "FigCraft", "SolidCraft", "WordCraft", "PdfCraft"]);
        assert_eq!(names(&overview.not_in_use), ["VectorCraft", "LightCraft", "GridCraft"]);
        let states: Vec<model::CardState> = overview.not_in_use.iter().map(|card| card.state).collect();
        assert_eq!(states, [model::CardState::Ready, model::CardState::Off, model::CardState::New]);
        // FigCraft's chats are one on its engine and one in its window.
        assert_eq!(overview.in_use[1].chats.len(), 2);
        assert_eq!(overview.in_use[1].state, model::CardState::Idle);
        assert_eq!(overview.in_use[0].state, model::CardState::Working);
        // Each assistant, with the apps it is using.
        let assistants: Vec<(&str, Vec<&str>)> = overview.assistants.iter().map(|a| (a.name.as_str(), a.apps.iter().map(String::as_str).collect())).collect();
        assert_eq!(
            assistants,
            [
                ("Claude Code", vec!["PhotoCraft", "FigCraft", "WordCraft", "PdfCraft"]),
                ("Claude Desktop", vec!["PhotoCraft", "FigCraft"]),
                ("Codex", vec!["PhotoCraft", "SolidCraft"]),
            ]
        );
        assert_eq!((overview.apps_working(), overview.chats(), overview.problems()), (3, 8, 2));
        // What needs the person, with its fix.
        assert_eq!(overview.in_use[3].problem, Some(model::Problem::Missing(vec!["Codex"])));
        assert!(matches!(overview.in_use[4].problem, Some(model::Problem::Failed(_))));
        assert_eq!(model::fix_words(overview.in_use[3].problem.as_ref().unwrap()), "Add to Codex");
        // And in words, on the band.
        assert_eq!(model::headline(&overview), "3 assistants are working in 3 apps");
        // FigCraft's chats last worked minutes ago: drawn, not working.
        assert_eq!(overview.in_use[1].state, model::CardState::Idle);
        assert_eq!(model::assistant_words(&overview.assistants[2]), "working in 1 app");
        assert_eq!(model::in_words(&overview), "WordCraft isn't added to Codex yet and PdfCraft isn't working.");
        assert_eq!(overview.not_installed.len(), 11);
    }

    #[test]
    fn a_chat_that_only_connected_or_went_quiet_long_ago_uses_nothing() {
        // The quiet scene: one chat, whose last request was two hours ago.
        let shared = demo::shared("quiet");
        let overview = model::overview(&shared.rows, &shared.clients);
        assert!(overview.in_use.is_empty(), "{:?}", names(&overview.in_use));
        assert_eq!(model::headline(&overview), "Nothing is using the apps right now");
        assert_eq!(model::in_words(&overview), "Each app starts when a chat needs it, and stops when none does.");
        // The assistants are there, not working.
        assert!(overview.assistants.iter().all(|a| a.apps.is_empty()));
        assert_eq!(model::assistant_words(&overview.assistants[0]), "not working now");

        // A chat that never asked for anything (AI clients connect to every app they know) is
        // no use either; one working now is.
        let mut rows = shared.rows.clone();
        let mut chat = |working: bool| {
            let status = rows.iter_mut().find(|row| row.app.id == "wordcraft").and_then(|row| row.state.status.as_mut()).expect("WordCraft runs");
            status.chats[0].idle_for = None;
            status.chats[0].working = working;
            rows.clone()
        };
        assert!(model::overview(&chat(false), &shared.clients).in_use.is_empty());
        let overview = model::overview(&chat(true), &shared.clients);
        assert_eq!(names(&overview.in_use), ["WordCraft"]);
        assert_eq!(model::headline(&overview), "1 assistant is working in 1 app");
    }

    #[test]
    fn an_app_s_window_failing_shows_on_its_card_with_its_fix() {
        let shared = demo::shared("many");
        let overview = model::overview(&shared.rows, &shared.clients);
        let figcraft = overview.in_use.iter().find(|card| card.name == "FigCraft").expect("FigCraft is in use");
        // Its engine works; its window doesn't, and the fix restarts the window's server.
        assert_eq!(figcraft.state, model::CardState::Working);
        assert!(figcraft.in_window && matches!(figcraft.problem, Some(model::Problem::Failed(_))));
        assert_eq!(figcraft.fix_id, "figcraft-live");
        assert_eq!(model::card_problem_words(figcraft).as_deref(), Some("Not working, in its window"));
        assert_eq!(model::in_words(&overview), "FigCraft in its window isn't working.");
        // Every chat on it, the window's too, and every assistant with the apps it uses.
        assert_eq!(figcraft.chats.len(), 3);
        assert_eq!(overview.in_use.len(), 13);
        assert_eq!(overview.assistants.len(), 5);
        assert_eq!(overview.problems(), 1);
    }

    #[test]
    fn the_same_problem_on_several_apps_is_said_once() {
        let mut shared = demo::shared("readme");
        for row in shared.rows.iter_mut().filter(|row| matches!(row.app.id.as_str(), "photocraft" | "figcraft")) {
            row.state.missing_from = vec!["Codex"];
        }
        let overview = model::overview(&shared.rows, &shared.clients);
        assert_eq!(model::in_words(&overview), "PhotoCraft, FigCraft and WordCraft aren't added to Codex yet and PdfCraft isn't working.");
    }

    #[test]
    fn the_apps_not_in_use_are_grouped_by_what_they_wait_for_in_alphabetical_order() {
        let shared = demo::shared("quiet");
        let overview = model::overview(&shared.rows, &shared.clients);
        let groups: Vec<(String, Vec<&str>)> = model::waiting_groups(&overview, false)
            .into_iter()
            .map(|(heading, cards)| (heading, cards.iter().map(|card| card.name.as_str()).collect()))
            .collect();
        assert_eq!(
            groups,
            [
                ("READY · EACH STARTS WHEN A CHAT NEEDS IT".to_string(), vec!["FigCraft", "PhotoCraft", "VectorCraft", "WordCraft"]),
                ("OFF · TURN ONE ON TO USE IT".to_string(), vec!["LightCraft"]),
            ]
        );
        // The first run: every app found, in one group.
        let shared = demo::shared("first-run-found");
        let overview = model::overview(&shared.rows, &shared.clients);
        let groups = model::waiting_groups(&overview, true);
        assert_eq!(groups.len(), 1);
        let names: Vec<&str> = groups[0].1.iter().map(|card| card.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_by_key(|name| name.to_lowercase());
        assert_eq!(names, sorted);
    }

    #[test]
    fn a_chat_that_worked_minutes_ago_is_drawn_but_not_working() {
        // One chat, its last request five minutes ago: on the map, but nothing is working now.
        let mut shared = demo::shared("quiet");
        let status = shared.rows.iter_mut().find(|row| row.app.id == "wordcraft").and_then(|row| row.state.status.as_mut()).expect("WordCraft runs");
        status.chats[0].idle_for = Some(300);
        let overview = model::overview(&shared.rows, &shared.clients);
        let names: Vec<&str> = overview.in_use.iter().map(|card| card.name.as_str()).collect();
        assert_eq!(names, ["WordCraft"]);
        assert_eq!(overview.in_use[0].state, model::CardState::Idle);
        assert_eq!((overview.apps_working(), overview.chats()), (0, 1));
        assert_eq!(model::headline(&overview), "Nothing is working right now");
        let claude_desktop = overview.assistants.iter().find(|a| a.name == "Claude Desktop").expect("listed");
        assert_eq!(model::assistant_words(claude_desktop), "used 1 app recently");

        // A request a minute ago is working.
        let status = shared.rows.iter_mut().find(|row| row.app.id == "wordcraft").and_then(|row| row.state.status.as_mut()).expect("WordCraft runs");
        status.chats[0].idle_for = Some(60);
        let overview = model::overview(&shared.rows, &shared.clients);
        assert_eq!(model::headline(&overview), "1 assistant is working in 1 app");
    }

    #[test]
    fn the_details_find_apps_by_words_state_and_assistant() {
        let shared = demo::shared("readme");
        let overview = model::overview(&shared.rows, &shared.clients);
        let shown = |states: &[model::Show], search: &str, by: &[&str]| -> Vec<String> {
            let by: Vec<String> = by.iter().map(|key| key.to_string()).collect();
            let mut ids: Vec<String> = shared
                .rows
                .iter()
                .filter(|row| model::present(row))
                .filter(|row| model::shows(row, &overview, states, search, &by))
                .map(|row| row.app.id.clone())
                .collect();
            ids.sort();
            ids
        };
        use model::Show::{InUse, NeedYou, NotAdded, Off};
        assert_eq!(shown(&[], "craft", &[]).len(), 9);
        assert_eq!(shown(&[], "vector", &[]), ["vectorcraft"]);
        // By its tagline too.
        assert_eq!(shown(&[], "pdfs", &[]), ["pdfcraft"]);
        assert_eq!(shown(&[NeedYou], "", &[]), ["pdfcraft", "wordcraft"]);
        assert_eq!(shown(&[Off], "", &[]), ["lightcraft"]);
        assert_eq!(shown(&[NotAdded], "", &[]), ["gridcraft"]);
        // Several states: an app in any of them.
        assert_eq!(shown(&[Off, NotAdded], "", &[]), ["gridcraft", "lightcraft"]);
        // In use: FigCraft's window too, as its app is.
        assert_eq!(shown(&[InUse], "", &[]), ["figcraft", "figcraft-live", "pdfcraft", "photocraft", "solidcraft", "wordcraft"]);
        // Used by Codex: PhotoCraft and SolidCraft; by Codex or Claude Code, what either used.
        assert_eq!(shown(&[], "", &["codex"]), ["photocraft", "solidcraft"]);
        assert_eq!(shown(&[NeedYou], "", &["codex"]), Vec::<String>::new());
        let either = shown(&[], "", &["codex", "claude-code"]);
        assert!(either.len() > 2 && either.contains(&"photocraft".to_string()), "{either:?}");
        // The menus' buttons.
        assert_eq!(model::picked_label(&[], "State".to_string()), "State");
        assert_eq!(model::picked_label(&["Off".to_string()], "State".to_string()), "Off");
        assert_eq!(model::picked_label(&["Off".to_string(), "In use".to_string(), "x".to_string()], "State".to_string()), "Off +2");
    }

    #[test]
    fn an_engine_s_chats_are_listed_once_per_assistant_those_using_it_first() {
        let shared = demo::shared("crowded");
        let status = shared.rows.iter().find(|row| row.app.id == "figcraft").and_then(|row| row.state.status.as_ref()).expect("FigCraft runs");
        let labels: Vec<String> = overview::chat_groups(&status.chats).iter().map(|group| group.label()).collect();
        assert_eq!(labels, ["Claude Code ×2", "Claude Desktop ×3", "Codex", "VS Code", "Cursor"]);
    }

    #[test]
    fn a_client_the_hub_does_not_know_is_shown_by_the_name_it_gives() {
        let mut shared = demo::shared("quiet");
        let status = shared.rows.iter_mut().find(|row| row.app.id == "wordcraft").and_then(|row| row.state.status.as_mut()).expect("WordCraft runs");
        status.chats[0] = crafthub::control::ChatStatus { client: "mystery-agent 3.0".to_string(), working: true, idle_for: Some(0) };
        let overview = model::overview(&shared.rows, &shared.clients);
        let last = overview.assistants.last().expect("an assistant");
        assert_eq!((last.client, last.name.as_str(), last.apps.len()), (None, "mystery-agent", 1));
        assert_eq!(theme::client_color(None), theme::client_color(Some("someone-else")));
    }

    #[test]
    fn names_read_as_a_sentence() {
        assert_eq!(and_list(&["Codex"]), "Codex");
        assert_eq!(and_list(&["Codex", "Cursor"]), "Codex and Cursor");
        assert_eq!(and_list(&["Codex", "Cursor", "VS Code"]), "Codex, Cursor and VS Code");
    }

    #[test]
    fn a_failed_check_is_said_in_a_few_words() {
        assert_eq!(short_failure("no answer to initialize", Duration::from_millis(10_200)), "no answer in 10 s");
        assert_eq!(short_failure("the program on port 7802 does not answer", Duration::from_millis(300)), "no answer in 1 s");
        assert_eq!(short_failure("no server is running on port 7801", Duration::ZERO), "not running");
        assert_eq!(short_failure("Unknown tool", Duration::ZERO), "Unknown tool");
    }

    #[test]
    fn a_button_in_the_chosen_card_takes_its_click() {
        // One frame of a chosen card with a button in it: where the button is, and whether it
        // was clicked.
        let ctx = egui::Context::default();
        let frame = |events: Vec<egui::Event>| {
            let (mut at, mut clicked) = (Pos2::ZERO, false);
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    choice(ui, true, "Only these folders", |ui, _| {
                        let button = ui.button("Choose another folder…");
                        (at, clicked) = (button.rect.center(), button.clicked());
                    });
                });
            });
            (at, clicked)
        };
        let (at, _) = frame(Vec::new());
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        frame(vec![press(true)]);
        assert!(frame(vec![press(false)]).1, "the card took the button's click");
    }
}
