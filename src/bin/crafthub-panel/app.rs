//! The panel itself: what it keeps from one frame to the next, and how a frame is put together.

use crate::forms::{CustomForm, RootEdit};
use crate::jobs::Job;
use crate::model;
use crate::shared::Shared;
use crate::theme::{self, th};
use crate::widgets::style_panel;
use crate::worker::worker;
use crate::{demo, lang};
use crafthub::config::Config;
use crafthub::hub::StateKind;
use crafthub::sync::lock;
use crafthub::{uninstall, update_check};
use eframe::egui::{self, Margin};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// The two tabs under the band.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Details,
}

/// The panel: what it shows, and what the person has open in it.
pub struct Panel {
    pub shared: Arc<Mutex<Shared>>,
    pub jobs: Sender<Job>,
    /// The hub's icon, for the header.
    pub icon: Option<egui::TextureHandle>,
    /// The tab open under the band.
    pub tab: Tab,
    /// The assistant under the pointer on the map, whose lines stand out.
    pub focus: Option<String>,
    /// The app the Details open on, when a card was clicked.
    pub details_focus: Option<String>,
    /// The Details' search, quick filter, and the assistant picked there (by its key).
    pub details_search: String,
    /// The states and the assistants picked in the Details' filters: none picked lets every app through.
    pub details_show: Vec<model::Show>,
    pub details_by: Vec<String>,
    /// The note shown at the bottom, and since when.
    pub note_seen: Option<(String, Instant)>,
    /// The theme chosen in the panel: `light`, `dark`, or none for the system's.
    pub theme: Option<String>,
    /// Port fields being edited, by app: what is typed so far.
    pub ports: HashMap<String, String>,
    pub custom: Option<CustomForm>,
    /// The file-folder window: app id, app name, the folder being typed.
    pub root_edit: Option<RootEdit>,
    /// The window of the folders the hub also looks in for apps: the folders as they are being
    /// edited.
    pub app_folders_edit: Option<Vec<String>>,
    /// The uninstall confirmation: what uninstalling would do, in short and in full.
    pub uninstall: Option<(uninstall::Summary, Vec<String>)>,
    /// The diagnosis shows its full report.
    pub show_report: bool,
    /// The languages there are, as the language menu last found them.
    pub languages: Vec<lang::Language>,
    /// The new-version notice was put away until the panel is next opened.
    pub newer_dismissed: bool,
    /// The first run: apps found, none added yet. One button then sets them all up, and the rows'
    /// Add buttons step back to an outline.
    pub first_run: bool,
    /// The apps that aren't installed are unfolded, and all of them are listed.
    pub absent_open: bool,
    pub absent_all: bool,
    /// The panel shows made-up apps, for pictures.
    pub demo: bool,
    /// For taking a picture of the panel: where to save it, and how far along we are.
    pub screenshot: Option<PathBuf>,
    pub frames: u32,
    pub shot_requested: bool,
}

impl Panel {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Panel {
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
    pub fn with(ctx: &egui::Context, scene: Option<&str>) -> (Panel, Receiver<Job>) {
        let icon = decode_png(include_bytes!("../../../assets/icons/linux/hicolor/96x96/apps/craft-mcp-hub.png")).map(|(rgba, width, height)| {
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

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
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

impl eframe::App for Panel {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
    }
}

impl Panel {
    /// One frame of the panel.
    pub fn draw(&mut self, ctx: &egui::Context) {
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

/// A PNG built into the program, as RGBA pixels with its width and height.
pub fn decode_png(picture: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut reader = png::Decoder::new(picture).read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut rgba).ok()?;
    rgba.truncate(frame.buffer_size());
    let plain = frame.color_type == png::ColorType::Rgba && frame.bit_depth == png::BitDepth::Eight;
    plain.then_some((rgba, frame.width, frame.height))
}
