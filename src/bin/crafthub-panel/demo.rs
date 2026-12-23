//! Made-up apps for pictures of the panel: `CRAFTHUB_PANEL_DEMO=<scene>` fills it with them instead
//! of this computer's. Nothing is run and nothing is saved meanwhile. `CRAFTHUB_PANEL_THEME=light`
//! or `dark` draws it in that theme.
//!
//! The scenes are [`Scene`]'s, each by the name beside it; a name that isn't one opens `main`.

use crate::app::{Panel, Tab};
use crate::forms::{CustomForm, RootEdit};
use crate::shared::{Busy, CheckResult, ClientRow, DiagnosisView, Failure, Link, Note, Removal, Row, Shared, Uninstalling};
use crate::text::{from_home, home_as_tilde};
use crate::windows::Window;
use crate::{lang, model};
use crafthub::config::{AppConfig, Config, LiveConfig};
use crafthub::control::{Status, Stranger};
use crafthub::doctor::{Check, Fix, Found, Mark, Topic};
use crafthub::hub::{self, AppState, Hub, StateKind, StateTip};
use crafthub::profiles::Start;
use crafthub::sync::lock;
use crafthub::uninstall;
use crafthub::update_check::{self, Newer};
use crafthub::{catalog, clients};
use eframe::egui;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Declares the scenes, each once: what it shows, as its documentation, and its name.
macro_rules! scenes {
    ($($(#[$shows:meta])+ $scene:ident = $name:literal,)+) => {
        /// What the panel is filled with, and what it has open.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Scene {
            $($(#[$shows])+ $scene,)+
        }

        impl Scene {
            pub const EVERY: &[Scene] = &[$(Scene::$scene),+];

            /// Its name in `CRAFTHUB_PANEL_DEMO`.
            fn name(self) -> &'static str {
                match self {
                    $(Scene::$scene => $name,)+
                }
            }
        }
    };
}

scenes! {
    /// A busy afternoon, with the update notice.
    Main = "main",
    /// The same without the notice, whose version numbers would soon be out of date: the README's picture.
    Readme = "readme",
    /// Nobody using the apps.
    Quiet = "quiet",
    /// Thirteen apps in use by five assistants, one window failing.
    Many = "many",
    /// The Details tab.
    Details = "details",
    /// The Details of `many`.
    ManyDetails = "many-details",
    /// An engine many chats connected to, in the Details: their names keep to their column.
    Crowded = "crowded",
    /// The Details with the menu of states open, two picked.
    DetailsStates = "details-states",
    /// The Details with the menu of assistants open, one picked.
    DetailsAssistants = "details-assistants",
    /// An app's ··· in the Details.
    AppMenu = "app-menu",
    /// Apps with their windows, in the Details, with the ··· that adds one.
    Live = "live",
    /// Apps uninstalled after they were added, one still in an assistant.
    Uninstalled = "uninstalled",
    /// The apps that aren't installed, unfolded.
    Absent = "absent",
    /// More states an app can be in.
    Rows1 = "rows-1",
    /// And more, in the Details, with a ··· open.
    Rows2 = "rows-2",
    /// The first run, while the hub looks for the apps.
    FirstRunLooking = "first-run-looking",
    /// With no app on the computer.
    FirstRunNone = "first-run-none",
    /// With apps found, none added yet.
    FirstRunFound = "first-run-found",
    /// The hub's ··· open.
    Menu = "menu",
    /// An assistant's menu, its lines standing out.
    Assistant = "assistant",
    /// The menu that adds an assistant.
    ClientsMore = "clients-more",
    /// The same with no assistant on the computer.
    ClientsNone = "clients-none",
    /// The same with seven assistants on.
    ClientsHidden = "clients-hidden",
    /// The map with those seven.
    ClientsMany = "clients-many",
    /// An assistant that is on and was uninstalled.
    ClientsGone = "clients-gone",
    /// An assistant whose settings can't be read.
    ClientsUnread = "clients-unread",
    /// What the hub is doing, over the apps.
    FeedbackWorking = "feedback-working",
    /// The note after an action.
    FeedbackDone = "feedback-done",
    /// The note after the apps were added to an assistant.
    FeedbackClient = "feedback-client",
    /// The note after a check that went well.
    FeedbackChecked = "feedback-checked",
    /// The note after one that found something, with its link.
    FeedbackProblem = "feedback-problem",
    /// The note after a copy.
    FeedbackCopied = "feedback-copied",
    /// The window with the folders an app may use.
    Files = "files",
    /// The same with any file allowed.
    FilesAny = "files-any",
    /// The window with the folders the apps are looked for in.
    AppFolders = "app-folders",
    /// The same with none.
    AppFoldersNone = "app-folders-none",
    /// The window that adds a custom app, empty.
    CustomStart = "custom-start",
    /// The same with a tool chosen.
    CustomChosen = "custom-chosen",
    /// Back, with the reason it couldn't be added.
    CustomRefused = "custom-refused",
    /// What failed, with the button that fixes it.
    Error = "error",
    /// A diagnosis under way.
    DiagnoseChecking = "diagnose-checking",
    /// A diagnosis that found a problem.
    DiagnoseProblem = "diagnose-problem",
    /// An app's window's.
    DiagnoseLive = "diagnose-live",
    /// One of an app an assistant doesn't have.
    DiagnoseClient = "diagnose-client",
    /// One of an app that is off.
    DiagnoseOff = "diagnose-off",
    /// One with all well.
    DiagnoseGood = "diagnose-good",
    /// Uninstalling, while the hub works out what to remove.
    UninstallPlanning = "uninstall-planning",
    /// What it will do, before it is asked for.
    UninstallConfirm = "uninstall-confirm",
    /// The same with nothing to remove.
    UninstallNothing = "uninstall-nothing",
    /// Under way.
    UninstallWorking = "uninstall-working",
    /// Done, with what is left to do by hand.
    UninstallDone = "uninstall-done",
}

impl Scene {
    /// The scene of this name. One mistyped still opens made-up apps, not the person's own.
    pub fn named(name: &str) -> Scene {
        Scene::EVERY.iter().copied().find(|scene| scene.name() == name).unwrap_or(Scene::Main)
    }
}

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
const NEW: Made = Made { kind: StateKind::New, ..APP };

/// Two apps uninstalled after they were added: one no AI client has any more, one Claude
/// Desktop still has.
const UNINSTALLED: &[Made] = &[
    Made { id: "photocraft", port: 7801, roots: PICTURES, sessions: 1, chats: &[(CLAUDE_CODE, true, 0)], activity: "busy", minutes: 12, ..APP },
    Made { id: "vectorcraft", port: 7802, kind: StateKind::Off, ..APP },
    Made { id: "cadcraft", port: 7816, kind: StateKind::NotInstalled, ..APP },
    Made { id: "texturecraft", port: 7817, kind: StateKind::NotInstalled, left_in: &["Claude Desktop"], ..APP },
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

/// A few apps with nobody using them.
const QUIET: &[Made] = &[
    Made { id: "photocraft", port: 7801, roots: PICTURES, kind: StateKind::Ready, ..APP },
    Made { id: "figcraft", port: 7805, roots: DESKTOP, kind: StateKind::Ready, ..APP },
    Made { id: "wordcraft", port: 7806, roots: DOCUMENTS, sessions: 1, chats: &[(CLAUDE_DESKTOP, false, 7200)], ..APP },
    Made { id: "vectorcraft", port: 7802, roots: DOCUMENTS, kind: StateKind::Ready, ..APP },
    Made { id: "lightcraft", port: 7803, kind: StateKind::Off, ..APP },
];

const ROWS_1: &[Made] = &[
    Made { id: "photocraft", port: 7801, roots: PICTURES, sessions: 2, check: Some((true, "24 tools, 180 ms")), ..APP },
    Made { id: "vectorcraft", port: 7802, roots: DOCUMENTS, check: Some((false, "no answer in 10 s")), ..APP },
    Made { id: "pdfcraft", port: 7804, roots: DOCUMENTS, kind: StateKind::Ready, ..APP },
    Made { id: "wordcraft", port: 7806, roots: DOCUMENTS, kind: StateKind::Starting, ..APP },
    Made { id: "figcraft", port: 7805, roots: DESKTOP, kind: StateKind::Error, tip: "The engine exits at once: see Diagnose.", ..APP },
    Made { id: "lightcraft", port: 7803, kind: StateKind::PortBusy, tip: "Port 7803 is used by another program.", free_port: Some(7811), ..APP },
];

const ROWS_2: &[Made] = &[
    Made { id: "gridcraft", port: 7808, stale: true, ..APP },
    Made { id: "deckcraft", port: 7807, roots: DOCUMENTS, missing_from: &["Codex"], ..APP },
    Made { id: "lightcraft", alias: Some("lightcraft-holidays"), port: 7803, sessions: 1, library: Some("D:\\Photos\\Holidays 2026"), ..APP },
    Made { id: "designcraft", port: 7809, roots: Some(&[]), confinable: true, kind: StateKind::Off, ..APP },
    Made { id: "soundcraft", port: 7810, roots: MUSIC, confinable: true, kind: StateKind::Off, ..APP },
    Made { id: "photocraft", alias: Some("photocraft-menu"), port: 7801, roots: PICTURES, sessions: 2, ..APP },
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

fn state(kind: StateKind) -> AppState {
    AppState { kind, detail: String::new(), tip: None, library: None, status: None, stale: false, partial: None, missing_from: Vec::new(), left_in: Vec::new() }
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
    use crafthub::control::{ChatStatus, EngineState, EngineStatus, ProgramStatus, WorkspaceStatus};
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
            state: EngineState::Ready,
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
            state: if failed { EngineState::Failed } else { EngineState::Ready },
            pid: if failed { 0 } else { pid + 120 },
            started_at: now.saturating_sub(made.minutes * 60),
            memory,
            programs,
            quiet_stop: 30 * 60,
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
            start: Start { root_flags: app.confinable.then(|| vec!["--read-root".to_string(), "--write-root".to_string()]), ..Start::default() },
            ..AppConfig::default()
        };
        config.apps.insert(app.id.to_string(), saved);
    }
    for app in made {
        if let (Some(control), Some(saved)) = (app.live, config.apps.get_mut(app.id)) {
            saved.live = Some(LiveConfig { port: app.port, control });
        }
    }
    let hub = Hub::made_up(config, catalog::load());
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
            state.tip = (!made.tip.is_empty()).then(|| StateTip::Failed(made.tip.to_string()));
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
            let can_go_live = app.can_go_live();
            Some(Row { app, state, free_port: made.free_port, live_set_up, can_go_live })
        })
        .collect();
    let plain = Hub::made_up(Config::default(), catalog::load());
    for id in absent {
        if let Some(mut app) = plain.app(id) {
            (app.cli, app.fetchable, app.configured) = (None, false, false);
            rows.push(Row { app, state: state(StateKind::NotInstalled), free_port: None, live_set_up: false, can_go_live: false });
        }
    }
    rows
}

/// The panel as the scene shows it.
pub fn shared(scene: Scene) -> Shared {
    let (made, absent): (&[Made], &[&str]) = match scene {
        Scene::Rows1 => (ROWS_1, &[]),
        Scene::Rows2 => (ROWS_2, ABSENT),
        Scene::FirstRunLooking => (&[], &[]),
        Scene::FirstRunNone => (&[], ABSENT),
        Scene::FirstRunFound => (FOUND, &[]),
        Scene::Live => (LIVE, &[]),
        Scene::Quiet => (QUIET, ABSENT),
        Scene::Many | Scene::ManyDetails => (MANY, &[]),
        Scene::Crowded => (CROWDED, &[]),
        Scene::Uninstalled => (UNINSTALLED, &["filmcraft", "anicraft"]),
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
        Scene::Rows2 => {
            Some(Busy { text: tr!("Turning on {name}…", name = "SoundCraft"), doing: tr!("Turning on…"), app: Some("soundcraft".to_string()), step: None })
        }
        Scene::FeedbackWorking => Some(Busy {
            text: tr!("Turning on {name}…", name = "GridCraft"),
            doing: tr!("Turning on…"),
            app: Some("gridcraft".to_string()),
            step: Some((1, 2)),
        }),
        _ => None,
    };
    let note = match scene {
        Scene::FeedbackDone => {
            Some(Note::done(trn!("1 new app is on.", "{n} new apps are on.", 2), trn!("Start a new chat to use it.", "Start a new chat to use them.", 2)))
        }
        Scene::FeedbackClient => Some(Note::done(
            trn!("{client} has your app now.", "{client} has your {n} apps now.", 4, client = "Claude Desktop"),
            trn!("Restart {client} to load it.", "Restart {client} to load them.", 4, client = "Claude Desktop"),
        )),
        Scene::FeedbackChecked => Some(Note::done(trn!("The app that is on answers.", "All {n} apps that are on answer.", 4), "")),
        Scene::FeedbackProblem => {
            Some(Note::problem(tr!("{name} doesn't answer.", name = "VectorCraft"), &tr!("See what's wrong"), Link::Diagnose("vectorcraft".to_string())))
        }
        Scene::FeedbackCopied => Some(Note::done(tr!("Update command copied."), tr!("Paste it into a terminal, then come back here."))),
        _ => None,
    };
    let newer = !matches!(scene, Scene::Readme | Scene::Live | Scene::FirstRunLooking | Scene::FirstRunNone | Scene::FirstRunFound);
    // The built-in clients, a few of them found and turned on, or none for "clients-none".
    let (found, on): (&[&str], &[&str]) = match scene {
        Scene::ClientsNone => (&[], &[]),
        Scene::ClientsGone => (&["claude-code"], &["claude-code", "cursor"]),
        Scene::Many => (&["claude-code", "claude-desktop", "vscode", "codex", "cursor"], &["claude-code", "claude-desktop", "codex", "vscode", "cursor"]),
        Scene::ClientsMany | Scene::ClientsHidden => (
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
            unread: (scene == Scene::ClientsUnread && client.id == "claude-desktop").then(|| from_home(&client.settings_file())),
        })
        .collect();
    Shared {
        rows: rows(made, absent),
        loaded: scene != Scene::FirstRunLooking,
        clients,
        note,
        busy,
        checks,
        diagnosis: diagnosis(scene),
        failure: (scene == Scene::Error).then(|| Failure {
            title: tr!("{name} couldn't turn on.", name = "PhotoCraft").trim_end_matches('.').to_string(),
            text: tr!(
                "{why}, so its server can't start there. Port {free} is free.",
                why = lang::any("Port 7801 is already used by another program"),
                free = 7811
            ),
            app: Some("photocraft".to_string()),
            fix: Some((tr!("Use port {port} and turn on", port = 7811), 7811)),
            job: None,
        }),
        removal: removal(scene),
        uninstalling: uninstalling(scene),
        newer: newer.then(|| Newer { version: "0.7.0".to_string(), url: update_check::RELEASES_URL.to_string() }),
        ..Shared::default()
    }
}

/// The files of an app kept to these folders; to none, for any file.
fn kept_to(folders: &[&str]) -> hub::Files {
    hub::Files { folders: folders.iter().map(|folder| folder.to_string()).collect(), every_drive: false, drive: None, save: None }
}

/// The diagnosis a scene shows: under way, with a problem, or with all well.
fn diagnosis(scene: Scene) -> Option<DiagnosisView> {
    let check = |topic, name: &str, mark, found, fix| Check { topic, name: name.to_string(), mark, found, fix };
    let program = |version: &str| check(Topic::Program, "Program", Mark::Ok, Found::Tool(version.to_string()), None);
    let files = |folder: &str| check(Topic::Files, "Files", Mark::Ok, Found::Files(kept_to(&[folder])), None);
    let clients = || [check(Topic::Client, "Claude Code", Mark::Ok, Found::Added, None), check(Topic::Client, "Codex", Mark::Ok, Found::Added, None)];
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
        Scene::DiagnoseChecking => Some(view("photocraft", "PhotoCraft", vec![program("photocraft-cli 0.23.1"), files("C:\\Users\\Public\\Pictures")], None)),
        Scene::DiagnoseProblem => {
            let mut checks = vec![
                program("vectorcraft-cli 0.24.1"),
                files("C:\\Users\\Public\\Documents"),
                check(Topic::Port, "Port 7802", Mark::Fail, Found::PortUsed(Stranger::Program("another program".to_string())), Some(Fix::Port(7812))),
                check(Topic::Server, "Server", Mark::Off, Found::NoPort, None),
            ];
            checks.extend(clients());
            Some(view("vectorcraft", "VectorCraft", checks, report("VectorCraft")))
        }
        Scene::DiagnoseLive => {
            let mut checks = vec![
                program("figcraft-cli 0.18.1"),
                check(Topic::App, "App", Mark::Ok, Found::Open { port: 7705 }, None),
                files(DESKTOP.unwrap_or_default()[0]),
                check(Topic::Server, "Server", Mark::Ok, Found::Running { port: 7905, for_secs: 5 * 60 }, None),
                check(Topic::Engine, "Engine", Mark::Ok, Found::Ready { tools: 20, in_app: false }, None),
            ];
            checks.extend(clients());
            let mut view = view("figcraft-live", "FigCraft Live", checks, report("FigCraft Live"));
            view.planned.insert(1, (Topic::App, "App".to_string()));
            Some(view)
        }
        Scene::DiagnoseClient => {
            let mut checks = vec![
                program("wordcraft-cli 0.20.1"),
                files(r"C:\Users\Public\Documents"),
                check(Topic::Server, "Server", Mark::Ok, Found::Running { port: 7806, for_secs: 2 * 3600 }, None),
                check(Topic::Engine, "Engine", Mark::Ok, Found::Ready { tools: 31, in_app: false }, None),
                check(Topic::Client, "Claude Code", Mark::Ok, Found::Added, None),
            ];
            checks.push(check(Topic::Client, "Codex", Mark::Warn, Found::NotAdded, Some(Fix::TurnOn)));
            Some(view("wordcraft", "WordCraft", checks, report("WordCraft")))
        }
        Scene::DiagnoseOff => {
            let checks = vec![
                program("lightcraft-cli 0.12.0"),
                check(Topic::Files, "Files", Mark::Ok, Found::Files(kept_to(&[])), None),
                check(Topic::Server, "Server", Mark::Off, Found::NotRunning { starts_with_session: false }, None),
                check(Topic::Client, "Claude Code", Mark::Off, Found::NotAdded, Some(Fix::TurnOn)),
            ];
            let mut view = view("lightcraft", "LightCraft", checks, report("LightCraft"));
            view.on = false;
            Some(view)
        }
        Scene::DiagnoseGood => {
            let mut checks = vec![
                program("photocraft-cli 0.23.1"),
                files("C:\\Users\\Public\\Pictures"),
                check(Topic::Server, "Server", Mark::Ok, Found::Running { port: 7801, for_secs: 2 * 3600 }, None),
                check(Topic::Engine, "Engine", Mark::Ok, Found::Ready { tools: 24, in_app: false }, None),
            ];
            checks.extend(clients());
            Some(view("photocraft", "PhotoCraft", checks, report("PhotoCraft")))
        }
        _ => None,
    }
}

/// What uninstalling would do, as a scene has it.
fn removal(scene: Scene) -> Option<Removal> {
    let summary = match scene {
        Scene::UninstallPlanning => return None,
        Scene::UninstallNothing => uninstall::Summary { apps: 0, clients: Vec::new(), programs: false, data: false },
        _ => uninstall::Summary { apps: 4, clients: vec!["Claude Code", "Claude Desktop", "Codex"], programs: true, data: true },
    };
    Some(Removal { summary, steps: Vec::new() })
}

/// Uninstalling as a scene shows it: under way, or done.
fn uninstalling(scene: Scene) -> Option<Uninstalling> {
    use uninstall::Stage;
    let stages = vec![Stage::Apps, Stage::Programs, Stage::Data];
    match scene {
        Scene::UninstallWorking => Some(Uninstalling { apps: 4, stages, stage: Some(Stage::Programs), done: Vec::new(), left_over: None, finished: false }),
        Scene::UninstallDone => {
            let done = stages.iter().map(|stage| (*stage, String::new(), Ok(()))).collect();
            let bin = "C:\\Users\\Public\\.crafthub\\bin";
            let left_over =
                format!("Delete {bin} once this window is closed, and take it out of your PATH (Settings → \"Edit environment variables for your account\").");
            Some(Uninstalling { apps: 4, stages, stage: None, done, left_over: Some(left_over), finished: true })
        }
        _ => None,
    }
}

/// What the scene has open: a row's ⋯ menu, the apps that aren't installed, a window.
pub fn arrange(panel: &mut Panel, ctx: &egui::Context, scene: Scene) {
    match scene {
        Scene::Rows2 => {
            panel.tab = Tab::Details;
            ctx.memory_mut(|memory| memory.open_popup(egui::Id::new(("more", "photocraft-menu"))));
        }
        Scene::Absent => panel.absent_open = true,
        Scene::Menu => ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("hub menu"))),
        Scene::Details | Scene::ManyDetails | Scene::Crowded => panel.tab = Tab::Details,
        Scene::DetailsStates => {
            panel.tab = Tab::Details;
            panel.details_show = vec![model::Show::InUse, model::Show::NeedYou];
            ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("details states")));
        }
        Scene::DetailsAssistants => {
            panel.tab = Tab::Details;
            panel.details_by = vec!["codex".to_string()];
            ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("details assistants")));
        }
        Scene::AppMenu | Scene::Live => {
            panel.tab = Tab::Details;
            ctx.memory_mut(|memory| memory.open_popup(egui::Id::new(("more", "photocraft"))));
        }
        Scene::Assistant => {
            ctx.memory_mut(|memory| memory.open_popup(egui::Id::new(("assistant", "claude-code")).with("menu")));
        }
        Scene::ClientsMore | Scene::ClientsNone | Scene::ClientsHidden => ctx.memory_mut(|memory| memory.open_popup(egui::Id::new("add an assistant"))),
        Scene::Files => {
            panel.window = Some(Window::Files(RootEdit {
                id: "photocraft".to_string(),
                name: "PhotoCraft".to_string(),
                folders: vec!["C:\\Users\\Public\\Pictures".to_string(), "D:\\Photos\\Edits".to_string()],
                any: false,
                several: true,
                single_save: true,
                every_drive: true,
                save: "D:\\Photos\\Edits".to_string(),
                running: true,
            }))
        }
        Scene::FilesAny => {
            panel.window = Some(Window::Files(RootEdit {
                id: "photocraft".to_string(),
                name: "PhotoCraft".to_string(),
                folders: Vec::new(),
                any: true,
                several: true,
                single_save: true,
                every_drive: true,
                save: "C:\\".to_string(),
                running: true,
            }))
        }
        Scene::AppFolders => {
            let folders = vec!["D:\\Portable\\ArtCraft".to_string(), "E:\\Apps".to_string()];
            lock(&panel.shared).app_folders = folders;
            panel.open_app_folders();
        }
        Scene::AppFoldersNone => panel.open_app_folders(),
        Scene::CustomStart => panel.window = Some(Window::Custom(CustomForm::default())),
        Scene::CustomChosen | Scene::CustomRefused => {
            if scene == Scene::CustomRefused {
                panel.refused = Some(Failure {
                    title: tr!("{name} couldn't be added.", name = "chromaforge").trim_end_matches('.').to_string(),
                    text: "`C:\\Tools\\Chromaforge\\chromaforge-cli.exe` has no `mcp` command, so the hub can't run it.".to_string(),
                    app: None,
                    fix: None,
                    job: None,
                });
            }
            panel.window = Some(Window::Custom(CustomForm {
                cli: "C:\\Tools\\Chromaforge\\chromaforge-cli.exe".to_string(),
                id: "chromaforge".to_string(),
                name: "Chromaforge".to_string(),
                recognized: Arc::new(Mutex::new(Some(true))),
                ..CustomForm::default()
            }))
        }
        Scene::UninstallConfirm => panel.window = Some(Window::Uninstall),
        Scene::UninstallPlanning | Scene::UninstallNothing => panel.window = Some(Window::Uninstall),
        _ => {}
    }
}
