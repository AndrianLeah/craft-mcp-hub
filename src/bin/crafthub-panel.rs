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
use crafthub::hub::{self, valid_id, AddOptions, App, AppState, Hub, Origin, PortConflict, StateKind};
use crafthub::update_check::{self, Newer};
use crafthub::{catalog, clients, discover, paths, profiles, uninstall};
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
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
use crafthub::sync::lock;
use overview::Tab;
#[path = "../panel/widgets.rs"]
mod widgets;
use widgets::*;
#[path = "../panel/windows.rs"]
mod windows;
#[path = "../panel/worker.rs"]
mod worker;
use worker::*;

// ---------------------------------------------------------------- look

const LAUNCHER_URL: &str = "https://getartcraft.com";

// ---------------------------------------------------------------- what the worker shares

#[derive(Clone)]
struct Row {
    app: App,
    state: AppState,
    /// For an app whose port another program has: a free one to move it to, as the hub picks them.
    free_port: Option<u16>,
    /// The app's live server has been set up: it has a row of its own.
    live_set_up: bool,
    /// The app's tool can drive its open window. Kept here because finding out may run the tool,
    /// which the worker does.
    can_go_live: bool,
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
        if let Some(conflict) = hub::port_conflict(&config, id, app.port).filter(|conflict| !matches!(conflict, PortConflict::Reserved(_))) {
            let free = hub::free_port(&config, None);
            let why = lang::any(conflict.to_string().trim_end_matches('.'));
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

// ---------------------------------------------------------------- worker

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
                    drop(ui.label(RichText::new(tr!("Library: none open")).color(th().muted)).on_hover_text(tr!("The assistant opens the library it needs")))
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
                            tr!("This engine takes one folder only, so it is given the drive of your home folder: an assistant can have it open or save any file there."),
                        ),
                        None => (tr!("Any file you can open"), tr!("Not restricted: an assistant can have this engine open or save any file you can.")),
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
#[path = "../panel/demo.rs"]
mod demo;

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
#[path = "../panel/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod testing;
