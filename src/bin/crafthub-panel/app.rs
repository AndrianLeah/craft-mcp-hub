//! The panel itself: what it keeps from one frame to the next, and how a frame is put together.

use crate::actions::ThisHub;
use crate::demo::{self, Scene};
use crate::jobs::Job;
use crate::lang;
use crate::model::{self, Card, Overview};
use crate::motion;
use crate::octopus::{Fit, Octopus};
use crate::shared::{Busy, CheckResult, ClientRow, Failure, Note, Row, Shared};
use crate::theme::{self, th};
use crate::widgets::{focus_ring, style_panel};
use crate::windows::Window;
use crate::worker::worker;
use crafthub::config::{Config, Theme};
use crafthub::hub::{self, StateKind};
use crafthub::sync::lock;
use crafthub::update_check::{self, Newer};
use eframe::egui::{self, Margin};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// The two tabs under the band.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Details,
}

/// How things are now, for one frame: read once, so all of it agrees.
pub struct Now {
    pub rows: Vec<Row>,
    pub clients: Vec<ClientRow>,
    pub overview: Overview,
    /// The apps were looked for: until then there is nothing to say about them.
    pub loaded: bool,
    /// There is an app on this computer.
    pub has_apps: bool,
    /// The Details have an app to list.
    pub has_details: bool,
    /// How many of them were never added to the hub.
    pub new_apps: usize,
    /// The first run: apps found, none added yet. One button then sets them all up, and the rows'
    /// Add buttons step back to an outline.
    pub first_run: bool,
    /// The job under way.
    pub busy: Option<Busy>,
    pub note: Option<Note>,
    /// What Check all found, by app, for as long as it is news.
    pub checks: HashMap<String, CheckResult>,
    pub newer: Option<Newer>,
    pub languages: Vec<lang::Language>,
}

impl Now {
    fn of(shared: &Mutex<Shared>) -> Now {
        let mut shared = lock(shared);
        shared.checks.retain(|_, check| check.at.elapsed() < Duration::from_secs(90));
        let (rows, clients) = (shared.rows.clone(), shared.clients.clone());
        let new_apps = rows.iter().filter(|row| model::present(row) && row.state.kind == StateKind::New).count();
        Now {
            overview: model::overview(&rows, &clients),
            loaded: shared.loaded,
            has_apps: rows.iter().any(model::present),
            has_details: rows.iter().any(model::listed),
            new_apps,
            // Not even one added and uninstalled since.
            first_run: shared.loaded && new_apps >= 2 && rows.iter().all(|row| !row.app.configured),
            busy: shared.busy.clone(),
            note: shared.note.clone(),
            checks: shared.checks.clone(),
            newer: shared.newer.clone(),
            languages: shared.languages.clone(),
            rows,
            clients,
        }
    }

    /// A job is under way, or asked for: whatever starts another waits, in the panel and in its
    /// windows. What only opens a window, or asks for something that is over at once, doesn't.
    pub fn working(&self) -> bool {
        self.busy.is_some()
    }

    /// The job under way, when it is on this app's server.
    pub fn busy_with(&self, app: &str) -> Option<&Busy> {
        self.busy.as_ref().filter(|busy| busy.app.as_deref() == Some(app))
    }

    /// The job under way, when it is on this card's app: on its server or its window's.
    pub fn busy_on(&self, card: &Card) -> Option<&Busy> {
        self.busy_with(&card.id).or_else(|| self.busy_with(&hub::live_id(&card.id)))
    }
}

/// The panel: what it shows, and what the person has open in it.
pub struct Panel {
    pub shared: Arc<Mutex<Shared>>,
    pub jobs: Sender<Job>,
    /// The hub's icon, for the header.
    pub icon: Option<egui::TextureHandle>,
    /// The octopus at the water line, and its arms.
    pub octopus: Octopus,
    /// The person asked the system for less movement.
    pub still: Arc<AtomicBool>,
    /// The tab open under the band.
    pub tab: Tab,
    /// The assistant whose lines stand out on the map: the one under the pointer, or whose menu is
    /// open.
    pub focus: Option<String>,
    /// The app the Details open on, when a card was clicked.
    pub details_focus: Option<String>,
    /// What is searched for in the Details.
    pub details_search: String,
    /// The states and the assistants (by their keys) picked in the Details' filters: none picked
    /// lets every app through.
    pub details_show: Vec<model::Show>,
    pub details_by: Vec<String>,
    /// The theme chosen in the panel; none is the system's.
    pub theme: Option<Theme>,
    /// Port fields being edited, by app: what is typed so far.
    pub ports: HashMap<String, String>,
    /// The window opened over the panel.
    pub window: Option<Window>,
    /// A form whose job was asked for, out of sight until that is over: it comes back if the job
    /// couldn't be done, with all that was typed.
    pub sent: Option<(Window, Job)>,
    /// Why the job of the form that is open couldn't be done, when it has come back.
    pub refused: Option<Failure>,
    /// The diagnosis shows its full report.
    pub show_report: bool,
    /// The new-version notice was put away until the panel is next opened.
    pub newer_dismissed: bool,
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
        style_panel(&cc.egui_ctx, Config::load().theme);
        // Made-up apps for the pictures: nothing runs and nothing is saved.
        let scene = std::env::var("CRAFTHUB_PANEL_DEMO").ok().filter(|scene| !scene.is_empty()).map(|scene| Scene::named(&scene));
        let (mut panel, queue) = Panel::with(&cc.egui_ctx, scene);
        let (still, ctx) = (panel.still.clone(), cc.egui_ctx.clone());
        thread::spawn(move || {
            still.store(motion::less_movement(), Ordering::Relaxed);
            ctx.request_repaint();
        });
        if scene.is_none() {
            let (for_worker, ctx) = (panel.shared.clone(), cc.egui_ctx.clone());
            thread::spawn(move || worker(for_worker, queue, ctx, &ThisHub));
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
    pub fn with(ctx: &egui::Context, scene: Option<Scene>) -> (Panel, Receiver<Job>) {
        let picture = |name: &str, png: &[u8]| {
            decode_png(png).map(|(rgba, width, height)| {
                let image = egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
                let smooth = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
                ctx.load_texture(name, image, smooth)
            })
        };
        let icon = picture("icon", include_bytes!("../../../assets/icons/linux/hicolor/96x96/apps/craft-mcp-hub.png"));
        let head = picture("octopus", include_bytes!("../../../assets/panel/head.png"));
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (jobs, queue) = mpsc::channel();
        if let Some(scene) = scene {
            *lock(&shared) = demo::shared(scene);
        }
        lock(&shared).languages = lang::available();
        let theme = match scene {
            Some(_) => std::env::var("CRAFTHUB_PANEL_THEME").ok().and_then(|name| Theme::named(&name)),
            None => Config::load().theme,
        };
        let mut panel = Panel {
            shared,
            jobs,
            icon,
            octopus: Octopus::new(head),
            still: Arc::default(),
            tab: Tab::Overview,
            focus: None,
            details_focus: None,
            details_search: String::new(),
            details_show: Vec::new(),
            details_by: Vec::new(),
            theme,
            ports: HashMap::new(),
            window: None,
            sent: None,
            refused: None,
            show_report: false,
            newer_dismissed: false,
            absent_open: false,
            absent_all: false,
            demo: scene.is_some(),
            screenshot: None,
            frames: 0,
            shot_requested: false,
        };
        if let Some(scene) = scene {
            ctx.set_theme(theme::preference(panel.theme));
            theme::follow(ctx);
            demo::arrange(&mut panel, ctx, scene);
        }
        (panel, queue)
    }

    /// Asks the worker for a job, unless the same one is already asked for and not over: a second
    /// click on its button isn't a second job. A demo has no worker, and nothing is waited for.
    pub fn send(&self, job: Job) {
        let mut shared = lock(&self.shared);
        if !shared.asked.contains(&job) && self.jobs.send(job.clone()).is_ok() {
            shared.ask(job);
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

impl eframe::App for Panel {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
    }
}

impl Panel {
    /// One frame of the panel.
    pub fn draw(&mut self, ctx: &egui::Context) {
        theme::follow(ctx);
        let now = Now::of(&self.shared);
        let fit = Fit::of(&now, self.tab == Tab::Details, ctx.screen_rect().size());
        self.octopus.still = self.still.load(Ordering::Relaxed);
        self.octopus.begin(ctx, &fit);
        let side = fit.side as i8;
        let band = egui::Frame::new().fill(th().sky).inner_margin(Margin { left: side, right: side, top: if fit.side < 20.0 { 14 } else { 16 }, bottom: 0 });
        let band = egui::TopBottomPanel::top("band").show_separator_line(false).frame(band).show(ctx, |ui| self.band(ui, &now, &fit));
        self.octopus.level = band.response.rect.bottom();

        // A newer version: at the window's foot when the arms come down where it would be.
        let mut foot = 0.0;
        if let Some(newer) = now.newer.as_ref().filter(|_| fit.map && !self.newer_dismissed) {
            let frame = egui::Frame::new().fill(th().window).inner_margin(Margin { left: side, right: side, top: 8, bottom: 12 });
            let news = egui::TopBottomPanel::bottom("news").show_separator_line(false).frame(frame).show(ctx, |ui| self.update_notice(ui, newer));
            foot = news.response.rect.height();
        }

        // Under the strokes on the water.
        let top = if fit.lowest { 20 } else { 26 };
        let body = egui::Frame::new().fill(th().window).inner_margin(Margin { left: side, right: side, top, bottom: if foot > 0.0 { 0 } else { 12 } });
        egui::CentralPanel::default().frame(body).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if fit.details {
                    self.details_tab(ui, &now);
                } else {
                    self.overview_tab(ui, &now, &fit);
                }
                ui.add_space(30.0);
            });
        });
        self.octopus.paint(ctx, &fit, &now);

        self.note(ctx, now.note.as_ref(), foot);
        self.windows(ctx, &now);
        focus_ring(ctx);
        // Uninstalling can't be taken up again where it stopped: the window waits for its end.
        let uninstalling = lock(&self.shared).asked.contains(&Job::Uninstall);
        if uninstalling && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.take_screenshot(ctx, self.demo || (now.loaded && !now.working()));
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
