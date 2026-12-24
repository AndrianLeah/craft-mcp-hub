use crate::demo::{self, Scene};
use crate::model::Badge;
use crate::shared::{ClientRow, DiagnosisView};
use crate::text::and_list;
use crate::widgets::choice;
use crate::words;
use crate::{model, theme};
use crafthub::catalog;
use crafthub::control::ChatStatus;
use crafthub::doctor::{Check, Fix, Found, Mark, Topic};
use crafthub::hub::Hub;
use eframe::egui::{self, vec2, Pos2, Rect};
use std::time::Duration;

fn names(cards: &[model::Card]) -> Vec<&str> {
    cards.iter().map(|card| card.name.as_str()).collect()
}

/// An app uninstalled after it was added waits with the apps not installed; one an AI client
/// still has is on the map with what to do, and said in words at the top.
#[test]
fn an_uninstalled_app_is_shown_only_while_a_client_still_has_it() {
    let shared = demo::shared(Scene::Uninstalled);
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
    let shared = demo::shared(Scene::Readme);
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
    let codex = &overview.assistants[2];
    assert_eq!(model::assistant_words(codex), "working in 1 app");
    assert_eq!(model::assistant_apps(codex), "Working in SolidCraft; used PhotoCraft recently.");
    let with = |working: &[&str]| model::Assistant { working: working.iter().map(|app| app.to_string()).collect(), ..codex.clone() };
    assert_eq!(model::assistant_apps(&with(&[])), "Used PhotoCraft and SolidCraft recently.");
    assert_eq!(model::assistant_apps(&with(&["PhotoCraft", "SolidCraft"])), "Working in PhotoCraft and SolidCraft.");
    assert_eq!(model::in_words(&overview), "WordCraft isn't added to Codex yet and PdfCraft isn't working.");
    assert_eq!(overview.not_installed.len(), 11);
}

/// The overview is made from what it is given and nothing else: whose a chat is comes from the
/// assistants the worker found, not from the hub's settings, which would be read at every frame.
#[test]
fn a_chat_is_named_as_its_assistant_is() {
    let mut shared = demo::shared(Scene::Main);
    shared.clients.iter_mut().find(|client| client.id == "codex").unwrap().name = "Codex at work";
    let overview = model::overview(&shared.rows, &shared.clients);
    let names: Vec<&str> =
        overview.in_use.iter().flat_map(|card| &card.chats).filter(|chat| chat.client == Some("codex")).map(|chat| chat.name.as_str()).collect();
    assert_eq!(names, ["Codex at work", "Codex at work"]);
}

/// So is one the person described to the hub, by its id or its name.
#[test]
fn a_chat_of_an_assistant_that_was_described_is_named_too() {
    let mut clients = demo::shared(Scene::Main).clients;
    clients.push(ClientRow { id: "mine", name: "My Agent", ..clients[0].clone() });
    let chat = |client: &str| ChatStatus { client: client.to_string(), working: true, idle_for: None };
    let groups = model::chat_groups(&[chat("my-agent 2.0"), chat("mine/1.0"), chat("other 1.0")], 0, &clients);
    let named: Vec<(Option<&str>, String)> = groups.iter().map(|group| (group.client, group.label())).collect();
    assert_eq!(named, [(Some("mine"), "My Agent ×2".to_string()), (None, "other".to_string())]);
}

/// A quiet chat counts as using its app for as long as its engine is kept up for it, which is a
/// setting (`quiet_stop_minutes`).
#[test]
fn a_quiet_chat_uses_its_app_for_as_long_as_the_engine_waits_for_it() {
    let mut shared = demo::shared(Scene::Quiet);
    let mut in_use = |quiet_stop: u64, idle: u64| {
        let status = shared.rows.iter_mut().find(|row| row.app.id == "wordcraft").and_then(|row| row.state.status.as_mut()).expect("WordCraft runs");
        status.engine.quiet_stop = quiet_stop;
        status.chats[0] = crafthub::control::ChatStatus { client: "claude-code 2.1.4".to_string(), working: false, idle_for: Some(idle) };
        status.chats.truncate(1);
        status.workspaces.clear();
        names(&model::overview(&shared.rows, &shared.clients).in_use).contains(&"WordCraft")
    };
    assert!(in_use(30 * 60, 29 * 60) && !in_use(30 * 60, 31 * 60));
    assert!(in_use(60 * 60, 45 * 60) && !in_use(10 * 60, 11 * 60));
    assert!(in_use(0, 10 * 60 * 60), "never stopped: as long as it is connected");
}

#[test]
fn a_chat_that_only_connected_or_went_quiet_long_ago_uses_nothing() {
    // The quiet scene: one chat, whose last request was two hours ago.
    let shared = demo::shared(Scene::Quiet);
    let overview = model::overview(&shared.rows, &shared.clients);
    assert!(overview.in_use.is_empty(), "{:?}", names(&overview.in_use));
    assert_eq!(model::headline(&overview), "Nothing is using the apps right now");
    assert_eq!(model::in_words(&overview), "Each app starts when a chat needs it, and stops when none does.");
    // The assistants are there, not working.
    assert!(overview.assistants.iter().all(|a| a.apps.is_empty()));
    assert_eq!(model::assistant_words(&overview.assistants[0]), "not working now");
    assert_eq!(model::assistant_apps(&overview.assistants[0]), "Not working in an app now.");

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
    let shared = demo::shared(Scene::Many);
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
    let mut shared = demo::shared(Scene::Readme);
    for row in shared.rows.iter_mut().filter(|row| matches!(row.app.id.as_str(), "photocraft" | "figcraft")) {
        row.state.missing_from = vec!["Codex"];
    }
    let overview = model::overview(&shared.rows, &shared.clients);
    assert_eq!(model::in_words(&overview), "PhotoCraft, FigCraft and WordCraft aren't added to Codex yet and PdfCraft isn't working.");
}

#[test]
fn the_apps_not_in_use_are_grouped_by_what_they_wait_for_in_alphabetical_order() {
    let shared = demo::shared(Scene::Quiet);
    let overview = model::overview(&shared.rows, &shared.clients);
    let groups: Vec<(String, Vec<&str>)> =
        model::waiting_groups(&overview, false).into_iter().map(|(heading, cards)| (heading, cards.iter().map(|card| card.name.as_str()).collect())).collect();
    assert_eq!(
        groups,
        [
            ("READY · EACH STARTS WHEN A CHAT NEEDS IT".to_string(), vec!["FigCraft", "PhotoCraft", "VectorCraft", "WordCraft"]),
            ("OFF · TURN ONE ON TO USE IT".to_string(), vec!["LightCraft"]),
        ]
    );
    // The first run: every app found, in one group.
    let shared = demo::shared(Scene::FirstRunFound);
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
    let mut shared = demo::shared(Scene::Quiet);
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
    let shared = demo::shared(Scene::Readme);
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
    let shared = demo::shared(Scene::Crowded);
    let status = shared.rows.iter().find(|row| row.app.id == "figcraft").and_then(|row| row.state.status.as_ref()).expect("FigCraft runs");
    let labels: Vec<String> = model::chat_groups(&status.chats, status.engine.quiet_stop, &shared.clients).iter().map(|group| group.label()).collect();
    assert_eq!(labels, ["Claude Code ×2", "Claude Desktop ×3", "Codex", "VS Code", "Cursor"]);
}

#[test]
fn a_client_the_hub_does_not_know_is_shown_by_the_name_it_gives() {
    let mut shared = demo::shared(Scene::Quiet);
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
    use crafthub::control::{CheckError, Stranger};
    let short = |why: CheckError, took: Duration| words::check_in_short(&why.into(), took);
    assert_eq!(short(CheckError::NoAnswer { to: "initialize".into() }, Duration::from_millis(10_200)), "no answer in 10 s");
    assert_eq!(short(CheckError::Unreachable { port: 7802 }, Duration::from_millis(300)), "no answer in 1 s");
    assert_eq!(short(CheckError::NotRunning { port: 7801 }, Duration::ZERO), "not running");
    assert_eq!(short(CheckError::PortUsed { port: 7801, by: Stranger::App("wordcraft".into()) }, Duration::ZERO), "port 7801 is taken");
    assert_eq!(short(CheckError::TokenRefused, Duration::ZERO), "refused the hub's token");
    // What the engine says is said as it is, whatever words are in it.
    for said in ["Unknown tool", "The engine refused to initialize: no licence", "The engine exited (code 1): connection refused, no answer"] {
        assert_eq!(short(CheckError::Failed(said.into()), Duration::ZERO), said);
    }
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

/// "Live" may be part of an app's own name: only what the hub adds for its window is left out.
#[test]
fn a_window_is_called_by_its_apps_own_name() {
    let config = |name: &str| {
        format!(
            "[apps.studio]\nname = \"{name}\"\nport = 7830\ncli = [\"studio-cli\"]\ncustom = true\n\n[apps.studio.attach]\nargs = [\"mcp\", \"--attach\", \"{{port}}\"]\n"
        )
    };
    for name in ["Studio", "Studio Live One", "My Live Set", "Ableton Live"] {
        let hub = Hub::made_up(toml::from_str(&config(name)).unwrap(), catalog::Catalog { apps: Vec::new(), ..catalog::load() });
        let live = hub.app("studio-live").expect("its window");
        assert_eq!(model::name_in_details(&live), format!("{name} · in its window"));
        assert_eq!(model::name_in_details(&hub.app("studio").expect("the app")), name);
    }
}

/// The diagnosis a scene shows, changed by `change`, and what it comes to.
fn verdict(scene: Scene, change: impl FnOnce(&mut DiagnosisView)) -> model::Verdict {
    let mut view = demo::shared(scene).diagnosis.expect("the scene has a diagnosis open");
    change(&mut view);
    model::verdict(&view)
}

#[test]
fn a_diagnosis_says_what_is_wrong_and_what_puts_it_right() {
    let said = verdict(Scene::DiagnoseProblem, |_| {});
    assert_eq!((said.badge, said.title.as_str(), said.about.as_str(), said.to_fix), (Badge::Problem, "VectorCraft doesn't answer", "One thing to fix.", 1));
    assert_eq!(said.advice, "Move VectorCraft to a free port and it starts by itself. Chats open while it wasn't working can't reach it: start a new chat.");

    // Missing from an assistant needs the person, and no more: amber, with nothing about its chats.
    let said = verdict(Scene::DiagnoseClient, |_| {});
    assert_eq!((said.badge, said.title.as_str()), (Badge::Notice, "WordCraft is missing from an assistant"));
    assert_eq!(said.advice, "Add it to every assistant that is on.");
    // From two of them: two things to fix, and the advice said once.
    let said = verdict(Scene::DiagnoseClient, |view| {
        let missing = view.checks.last().expect("its checks").clone();
        view.checks.push(Check { topic: Topic::Client("Cursor"), ..missing });
    });
    assert_eq!((said.about.as_str(), said.to_fix, said.advice.as_str()), ("2 things to fix.", 2, "Add it to every assistant that is on."));

    // Older settings are amber too, until something fails with them.
    let older =
        |view: &mut DiagnosisView| view.checks.push(Check { topic: Topic::Settings, mark: Mark::Warn, found: Found::OldSettings, fix: Some(Fix::Restart) });
    let said = verdict(Scene::DiagnoseGood, older);
    assert_eq!((said.badge, said.title.as_str()), (Badge::Notice, "PhotoCraft runs with old settings"));
    assert_eq!(said.advice, "Restart it to apply the current settings.");
    let said = verdict(Scene::DiagnoseGood, |view| {
        let engine = view.checks.iter_mut().find(|check| check.topic == Topic::Engine).expect("the engine's check");
        (engine.mark, engine.fix) = (Mark::Fail, Some(Fix::Restart));
        older(view);
    });
    assert_eq!((said.badge, said.title.as_str()), (Badge::Problem, "PhotoCraft doesn't answer"));

    let said = verdict(Scene::DiagnoseGood, |view| view.checks[0].mark = Mark::Fail);
    assert_eq!((said.badge, said.title.as_str()), (Badge::Problem, "PhotoCraft can't be found"));
    assert_eq!(said.advice, "Install or update PhotoCraft with the ArtCraft launcher.");
}

#[test]
fn a_diagnosis_with_nothing_wrong_says_how_the_app_is() {
    let says = |scene: Scene, change: fn(&mut DiagnosisView)| {
        let said = verdict(scene, change);
        assert_eq!((said.to_fix, said.advice.as_str()), (0, ""), "{}", said.title);
        (said.badge, said.title)
    };
    assert_eq!(says(Scene::DiagnoseChecking, |_| {}), (Badge::Working, "Checking PhotoCraft…".to_string()));
    // What it has found so far waits for the rest.
    assert_eq!(says(Scene::DiagnoseProblem, |view| view.report = None), (Badge::Working, "Checking VectorCraft…".to_string()));
    assert_eq!(says(Scene::DiagnoseGood, |_| {}), (Badge::Good, "PhotoCraft is working".to_string()));
    let stopped = |view: &mut DiagnosisView| view.checks.retain(|check| check.topic != Topic::Server);
    assert_eq!(says(Scene::DiagnoseGood, stopped), (Badge::Good, "PhotoCraft is ready".to_string()));
    // An app that is off isn't in the assistants, as it should be.
    assert_eq!(says(Scene::DiagnoseOff, |_| {}), (Badge::Off, "LightCraft is off".to_string()));
}
