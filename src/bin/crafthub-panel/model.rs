//! What the overview shows, worked out from the apps' states: who is using what, what is working,
//! what needs the person. No drawing here, so it can be tested on its own.

use crate::shared::{Busy, CheckResult, ClientRow, DiagnosisView, Row};
use crate::text::{and_list, apps, sentence};
use crate::{lang, words};
use crafthub::clients;
use crafthub::control::Status;
use crafthub::doctor::{Check, Fix, Mark, Topic};
use crafthub::hub::{self, App, Origin, StateKind};
use crafthub::paths;
use crafthub::server::BUSY_WINDOW;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Chat {
    /// The AI client, when it is one the hub knows.
    pub client: Option<&'static str>,
    /// The client's name to show: the hub's, or the one the session gave.
    pub name: String,
    /// It is working now ([`working_now`]). Otherwise it used the app recently ([`used_recently`]).
    pub working: bool,
}

impl Chat {
    /// Its assistant's key: see [`Assistant::key`].
    pub fn key(&self) -> String {
        assistant_key(self.client, &self.name)
    }
}

/// What needs the person about an app, with its one fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The server or the engine isn't working: why, as the hub says it.
    Failed(String),
    /// Another program has the app's port; the hub offers a free one.
    PortTaken { port: u16, free: Option<u16> },
    /// It runs with settings from before they were changed, or from another version of the hub.
    Older,
    /// It is on, but these AI clients don't have it.
    Missing(Vec<&'static str>),
    /// It was uninstalled while it was on: these AI clients still have it, and their chats can't
    /// start it.
    Uninstalled(Vec<&'static str>),
}

impl Problem {
    /// The app itself works: something waits for the person, in amber. Otherwise it failed, in red.
    pub fn is_mild(&self) -> bool {
        match self {
            Problem::Missing(_) | Problem::Older | Problem::Uninstalled(_) => true,
            Problem::Failed(_) | Problem::PortTaken { .. } => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    Working,
    Idle,
    Failed,
    Starting,
    Ready,
    Off,
    /// Installed, not added to the hub yet.
    New,
    /// In an AI client, but set up there by something other than the hub.
    Elsewhere,
    /// Uninstalled, but still in some AI client.
    Uninstalled,
}

#[derive(Clone, Debug)]
pub struct Card {
    pub id: String,
    pub name: String,
    /// The app's own colour: red, green and blue.
    pub color: [u8; 3],
    pub state: CardState,
    pub chats: Vec<Chat>,
    pub problem: Option<Problem>,
    /// The problem is the app's window's (its live server's), not its own engine's.
    pub in_window: bool,
    /// The server the problem's fix acts on: the app's, or its window's.
    pub fix_id: String,
    /// The work asked of it, minute by minute in the last hour, the oldest first.
    pub activity: Vec<u32>,
    /// The library it has open, for an app that opens one.
    pub library: Option<String>,
}

/// An AI client, as the map shows it.
#[derive(Clone, Debug)]
pub struct Assistant {
    pub client: Option<&'static str>,
    pub name: String,
    /// The apps it used recently, by name.
    pub apps: Vec<String>,
    /// Those it is working in now.
    pub working: Vec<String>,
    /// Its settings can't be read: whether it has the apps isn't known.
    pub unread: bool,
}

impl Assistant {
    fn new(client: Option<&'static str>, name: &str) -> Assistant {
        Assistant { client, name: name.to_string(), apps: Vec::new(), working: Vec::new(), unread: false }
    }

    /// What tells an assistant from the others, on the map and in the filters: its client id, or
    /// the name it gave.
    pub fn key(&self) -> String {
        assistant_key(self.client, &self.name)
    }
}

fn assistant_key(client: Option<&str>, name: &str) -> String {
    client.unwrap_or(name).to_string()
}

#[derive(Clone, Debug, Default)]
pub struct Overview {
    /// The apps chats are using, and those with a problem: the map's right side.
    pub in_use: Vec<Card>,
    /// The others, set up or not: they wait below the map.
    pub not_in_use: Vec<Card>,
    /// The apps the computer doesn't have: name and tagline.
    pub not_installed: Vec<(String, String)>,
    pub assistants: Vec<Assistant>,
    /// The AI clients whose settings can't be read, and those settings' files.
    pub unread: Vec<(String, String)>,
}

impl Overview {
    pub fn chats(&self) -> usize {
        self.in_use.iter().map(|card| card.chats.len()).sum()
    }

    /// The apps a chat is working in now, those that work: a failed app isn't working, chats or not.
    pub fn apps_working(&self) -> usize {
        self.in_use.iter().filter(|card| card.state == CardState::Working).count()
    }

    pub fn problems(&self) -> usize {
        self.in_use.iter().chain(&self.not_in_use).filter(|card| card.problem.is_some()).count() + self.unread.len()
    }
}

/// A chat is working now: a request under way, or one so little ago that the hub tells another
/// chat that this one is working.
pub fn working_now(chat: &crafthub::control::ChatStatus) -> bool {
    chat.working || chat.idle_for.is_some_and(|secs| secs < BUSY_WINDOW.as_secs())
}

/// A chat used its app recently: for as long as its engine stays up for a quiet session, which its
/// server says in seconds, 0 for as long as it is connected. One that only connected (some AI
/// clients connect to every app they know) never did.
fn used_recently(chat: &crafthub::control::ChatStatus, quiet_stop: u64) -> bool {
    chat.working || chat.idle_for.is_some_and(|secs| quiet_stop == 0 || secs < quiet_stop)
}

/// Whose a chat is: the AI client, when it is one of these, the hub's, and the name to show for it.
fn who(chat: &crafthub::control::ChatStatus, clients: &[ClientRow]) -> (Option<&'static str>, String) {
    let client = clients::identify(&chat.client, clients.iter().map(|row| (row.id, row.name)));
    let name = clients.iter().find(|row| Some(row.id) == client).map(|row| row.name.to_string());
    (client, name.unwrap_or_else(|| chat.client.split_whitespace().next().unwrap_or("?").to_string()))
}

/// The chats of an engine that count as using it.
fn chats(of: &[crafthub::control::ChatStatus], quiet_stop: u64, clients: &[ClientRow]) -> Vec<Chat> {
    of.iter()
        .filter(|chat| used_recently(chat, quiet_stop))
        .map(|chat| {
            let (client, name) = who(chat, clients);
            Chat { client, name, working: working_now(chat) }
        })
        .collect()
}

/// Every chat of an app's server, on whichever of its engines.
fn server_chats(status: &Status, clients: &[ClientRow]) -> Vec<Chat> {
    let mut all = chats(&status.chats, status.engine.quiet_stop, clients);
    for workspace in &status.workspaces {
        all.extend(chats(&workspace.chats, status.engine.quiet_stop, clients));
    }
    all
}

fn add_activity(sum: &mut Vec<u32>, more: &[u32]) {
    if sum.len() < more.len() {
        sum.resize(more.len(), 0);
    }
    for (total, minute) in sum.iter_mut().zip(more) {
        *total += minute;
    }
}

/// What needs the person about an app, if anything.
pub fn problem(row: &Row) -> Option<Problem> {
    let state = &row.state;
    match state.kind {
        StateKind::NotInstalled => return (!state.left_in.is_empty()).then(|| Problem::Uninstalled(state.left_in.clone())),
        StateKind::Error => return Some(Problem::Failed(words::tip(state))),
        StateKind::PortBusy => return Some(Problem::PortTaken { port: row.app.port, free: row.free_port }),
        _ => {}
    }
    if state.stale && state.is_on() {
        return Some(Problem::Older);
    }
    (!state.missing_from.is_empty()).then(|| Problem::Missing(state.missing_from.clone()))
}

/// What an app is called in the details: its window by the app's own name, not by its live server's.
pub fn name_in_details(app: &App) -> String {
    match &app.live {
        Some(live) => tr!("{app} · in its window", app = live.base_name),
        None => app.name.clone(),
    }
}

/// Whether the panel shows the app: it is installed (or can be fetched when turned on), or it was
/// uninstalled but some AI client still has it, which is something to fix. One uninstalled after
/// it was added waits with the apps not installed; its settings are kept for when it comes back.
pub fn present(row: &Row) -> bool {
    row.app.available() || !row.state.left_in.is_empty()
}

/// Whether the Details list the app: a custom one whose tool is gone is there too, as nothing else
/// brings it back or takes it out of the hub.
pub fn listed(row: &Row) -> bool {
    present(row) || (row.app.origin == Origin::Custom && row.app.configured)
}

/// The overview of these apps, for the AI clients turned on in the hub.
pub fn overview(rows: &[Row], clients: &[ClientRow]) -> Overview {
    let mut overview = Overview::default();
    for row in rows.iter().filter(|row| row.app.live.is_none()) {
        let app = &row.app;
        if !present(row) {
            overview.not_installed.push((app.name.clone(), app.tagline.clone()));
            continue;
        }
        // The app's live server, if it has one: its chats work in the app's window.
        let live = rows.iter().find(|other| other.app.live.is_some() && other.app.base_id() == app.id);
        let mut chats = row.state.status.as_ref().map(|status| server_chats(status, clients)).unwrap_or_default();
        let mut activity = row.state.status.as_ref().map(|status| status.activity.clone()).unwrap_or_default();
        if let Some(status) = live.and_then(|live| live.state.status.as_ref()) {
            chats.extend(server_chats(status, clients));
            add_activity(&mut activity, &status.activity);
        }
        // The app's own problem first; else its window's, when it has one.
        let (problem, in_window, fix_id) = match (problem(row), live.and_then(|live| problem(live).map(|p| (p, live.app.id.clone())))) {
            (Some(own), _) => (Some(own), false, app.id.clone()),
            (None, Some((window, id))) => (Some(window), true, id),
            (None, None) => (None, false, app.id.clone()),
        };
        let state = match (problem.as_ref().filter(|_| !in_window), row.state.kind) {
            (Some(Problem::Failed(_) | Problem::PortTaken { .. }), _) => CardState::Failed,
            _ if chats.iter().any(|chat| chat.working) => CardState::Working,
            _ if !chats.is_empty() => CardState::Idle,
            (_, StateKind::Starting) => CardState::Starting,
            (_, StateKind::Off) => CardState::Off,
            (_, StateKind::Other) => CardState::Elsewhere,
            (_, StateKind::New) => CardState::New,
            (_, StateKind::NotInstalled) => CardState::Uninstalled,
            (_, StateKind::Error | StateKind::PortBusy) => CardState::Failed,
            _ => CardState::Ready,
        };
        let card = Card {
            id: app.id.clone(),
            name: app.name.clone(),
            color: app.color,
            state,
            chats,
            problem,
            in_window,
            fix_id,
            activity,
            library: row.state.library.clone(),
        };
        if card.chats.is_empty() && card.problem.is_none() {
            overview.not_in_use.push(card);
        } else {
            overview.in_use.push(card);
        }
    }
    // The AI clients the apps are added to, then any other that has a chat open.
    let mut assistants: Vec<Assistant> = clients
        .iter()
        .filter(|client| client.enabled)
        .map(|client| Assistant { unread: client.unread.is_some(), ..Assistant::new(Some(client.id), client.name) })
        .collect();
    for card in &overview.in_use {
        for chat in &card.chats {
            let index = match assistants.iter().position(|a| a.client == chat.client && (chat.client.is_some() || a.name == chat.name)) {
                Some(index) => index,
                None => {
                    assistants.push(Assistant::new(chat.client, &chat.name));
                    assistants.len() - 1
                }
            };
            if !assistants[index].apps.contains(&card.name) {
                assistants[index].apps.push(card.name.clone());
            }
            if chat.working && card.state != CardState::Failed && !assistants[index].working.contains(&card.name) {
                assistants[index].working.push(card.name.clone());
            }
        }
    }
    overview.assistants = assistants;
    overview.unread = clients.iter().filter_map(|client| Some((client.name.to_string(), client.unread.clone()?))).collect();
    overview
}

/// The states the Details can show; several can be picked, and an app in any of them shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// Apps a chat used recently.
    InUse,
    /// Apps with a problem.
    NeedYou,
    /// Turned on: running, ready or starting.
    On,
    /// Turned off, or set up by another tool.
    Off,
    /// Installed, not added to the hub yet.
    NotAdded,
}

impl Show {
    pub const EVERY: [Show; 5] = [Show::InUse, Show::NeedYou, Show::On, Show::Off, Show::NotAdded];

    pub fn label(self) -> String {
        match self {
            Show::InUse => tr!("In use"),
            Show::NeedYou => tr!("Need you"),
            Show::On => tr!("Turned on"),
            Show::Off => tr!("Turned off"),
            Show::NotAdded => tr!("Not added yet"),
        }
    }
}

/// Whether the Details show this app (or its window's server): its name or tagline (in English or
/// in the panel's language) has the words searched for, it is in one of the states picked, and one
/// of the assistants picked used it recently. Nothing picked lets every app through.
pub fn shows(row: &Row, overview: &Overview, states: &[Show], search: &str, used_by: &[String]) -> bool {
    let base = row.app.base_id();
    let card = overview.in_use.iter().chain(&overview.not_in_use).find(|card| card.id == base);
    let words = search.trim().to_lowercase();
    let tagline = lang::text(&row.app.tagline);
    let found =
        words.is_empty() || [row.app.name.as_str(), row.app.tagline.as_str(), tagline.as_str(), base].iter().any(|text| text.to_lowercase().contains(&words));
    let by = used_by.is_empty() || card.is_some_and(|card| card.chats.iter().any(|chat| used_by.contains(&chat.key())));
    let kind = row.state.kind;
    let is = |show: &Show| match show {
        Show::InUse => card.is_some_and(|card| !card.chats.is_empty()),
        Show::NeedYou => problem(row).is_some(),
        Show::On => row.state.is_on(),
        Show::Off => matches!(kind, StateKind::Off | StateKind::Other),
        Show::NotAdded => kind == StateKind::New,
    };
    found && by && (states.is_empty() || states.iter().any(is))
}

/// What a menu of filters says on its button: what it is with nothing picked, the one picked, or
/// the first and how many more.
pub fn picked_label(picked: &[String], none: String) -> String {
    match picked {
        [] => none,
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    }
}

/// The apps not in use, in groups by what they wait for, each with its heading and in alphabetical
/// order: ready (they start when a chat needs them), off, and not added yet. On the first run
/// every app is new: one group of the apps found.
pub fn waiting_groups(overview: &Overview, first_run: bool) -> Vec<(String, Vec<&Card>)> {
    fn sorted(mut cards: Vec<&Card>) -> Vec<&Card> {
        cards.sort_by_key(|card| card.name.to_lowercase());
        cards
    }
    let all: Vec<&Card> = overview.not_in_use.iter().collect();
    if first_run {
        return vec![(tr!("FOUND ON THIS COMPUTER"), sorted(all))];
    }
    let of = |states: &[CardState]| sorted(all.iter().copied().filter(|card| states.contains(&card.state)).collect());
    let groups = vec![
        (tr!("READY · EACH STARTS WHEN A CHAT NEEDS IT"), of(&[CardState::Ready, CardState::Starting])),
        (tr!("OFF · TURN ONE ON TO USE IT"), of(&[CardState::Off, CardState::Elsewhere])),
        (tr!("NOT ADDED · INSTALLED, NOT IN THE HUB YET"), of(&[CardState::New])),
    ];
    groups.into_iter().filter(|(_, cards)| !cards.is_empty()).collect()
}

/// The headline over the overview: who is working in how many apps, in words.
pub fn headline(overview: &Overview) -> String {
    let working = overview.assistants.iter().filter(|assistant| !assistant.working.is_empty()).count();
    let apps = apps(overview.apps_working());
    match working {
        0 if overview.chats() > 0 => tr!("Nothing is working right now"),
        0 => tr!("Nothing is using the apps right now"),
        n => trn!("1 assistant is working in {apps}", "{n} assistants are working in {apps}", n, apps = apps),
    }
}

/// The line under the headline: what needs the person, in a sentence; else that nothing does.
pub fn in_words(overview: &Overview) -> String {
    // The apps with the same problem said together: "PhotoCraft and FigCraft aren't added to VS
    // Code yet", in the order they come.
    let mut groups: Vec<(&Problem, Vec<String>)> = Vec::new();
    for card in overview.in_use.iter().chain(&overview.not_in_use) {
        let Some(problem) = card.problem.as_ref() else { continue };
        let name = if card.in_window { tr!("{app} in its window", app = card.name) } else { card.name.clone() };
        let same = |other: &Problem| match (problem, other) {
            (Problem::Failed(_), Problem::Failed(_)) | (Problem::Older, Problem::Older) => true,
            (Problem::Missing(these), Problem::Missing(those)) | (Problem::Uninstalled(these), Problem::Uninstalled(those)) => these == those,
            _ => false,
        };
        match groups.iter_mut().find(|(other, _)| same(other)) {
            Some((_, names)) => names.push(name),
            None => groups.push((problem, vec![name])),
        }
    }
    if groups.is_empty() && overview.unread.is_empty() {
        return if overview.chats() == 0 { tr!("Each app starts when a chat needs it, and stops when none does.") } else { tr!("Nothing needs you.") };
    }
    let phrases: Vec<String> = groups
        .iter()
        .map(|(problem, names)| {
            let apps = and_list(&names.iter().map(String::as_str).collect::<Vec<_>>());
            let one = names.len() == 1;
            match problem {
                Problem::Failed(_) if one => tr!("{app} isn't working", app = apps),
                Problem::Failed(_) => tr!("{apps} aren't working", apps = apps),
                Problem::PortTaken { .. } => tr!("{app}'s port is taken by another program", app = apps),
                Problem::Older if one => tr!("{app} runs with older settings", app = apps),
                Problem::Older => tr!("{apps} run with older settings", apps = apps),
                Problem::Missing(clients) if one => tr!("{app} isn't added to {clients} yet", app = apps, clients = and_list(clients)),
                Problem::Missing(clients) => tr!("{apps} aren't added to {clients} yet", apps = apps, clients = and_list(clients)),
                Problem::Uninstalled(clients) if one => tr!("{app} is uninstalled but still in {clients}", app = apps, clients = and_list(clients)),
                Problem::Uninstalled(clients) => tr!("{apps} are uninstalled but still in {clients}", apps = apps, clients = and_list(clients)),
            }
        })
        .collect();
    let phrases: Vec<&str> = phrases.iter().map(String::as_str).collect();
    let mut said = unread_words(overview);
    if !phrases.is_empty() {
        said.push(format!("{}.", sentence(&and_list(&phrases))));
    }
    said.join(" ")
}

/// A sentence for each AI client whose settings can't be read, with the file to look at.
pub fn unread_words(overview: &Overview) -> Vec<String> {
    let said = |(client, file): &(String, String)| tr!("The settings of {client} can't be read: look at {file}.", client = client, file = file);
    overview.unread.iter().map(said).collect()
}

/// A card's state in a word or two.
pub fn state_word(state: CardState) -> String {
    match state {
        CardState::Working => tr!("Working"),
        CardState::Idle => tr!("Idle"),
        CardState::Failed => tr!("Failed"),
        CardState::Starting => tr!("Starting…"),
        CardState::Ready => tr!("Ready"),
        CardState::Off => tr!("Off"),
        CardState::New => tr!("Not added"),
        CardState::Elsewhere => tr!("Set up by another tool"),
        CardState::Uninstalled => tr!("Not installed"),
    }
}

/// How a card's line reads, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Good,
    Quiet,
    /// Something waits for the person.
    Mild,
    Bad,
}

/// The line under an app's name on its card.
#[derive(Debug)]
pub struct CardLine {
    pub text: String,
    pub tint: Tint,
    /// ✓ or ×, for what a check found.
    pub mark: Option<&'static str>,
    /// The whole of it, for whoever points at the line; empty when the line says it all.
    pub more: String,
}

/// What a card says about its app: what is being done to it, else what needs the person, else what
/// the last check found, else its state.
pub fn card_line(card: &Card, busy: Option<&Busy>, checks: &HashMap<String, CheckResult>) -> CardLine {
    let line = |text: String, tint: Tint| CardLine { text, tint, mark: None, more: String::new() };
    if let Some(busy) = busy {
        return line(busy.doing.clone(), Tint::Quiet);
    }
    if let (Some(problem), Some(words)) = (&card.problem, card_problem_words(card)) {
        let more = if let Problem::Failed(why) = problem { why.clone() } else { String::new() };
        return CardLine { more, ..line(words, if problem.is_mild() { Tint::Mild } else { Tint::Bad }) };
    }
    // The app's own check, or its window's when that is the one that failed.
    let (own, window) = (checks.get(&card.id), checks.get(&hub::live_id(&card.id)));
    let failed_there = window.filter(|check| !check.ok && own.is_none_or(|own| own.ok));
    if let Some(check) = failed_there.or(own).or(window) {
        let text = if failed_there.is_some() { tr!("{problem}, in its window", problem = check.short) } else { check.short.clone() };
        let (tint, mark) = if check.ok { (Tint::Good, "✓") } else { (Tint::Bad, "×") };
        return CardLine { mark: Some(mark), more: check.text.clone(), ..line(text, tint) };
    }
    let mut said = state_word(card.state);
    if let Some(library) = card.library.as_ref().filter(|_| !card.chats.is_empty()) {
        said = tr!("Library: {name}", name = paths::file_name(library.as_ref())) + " · " + &said.to_lowercase();
    }
    line(
        said,
        match card.state {
            CardState::Working | CardState::Ready => Tint::Good,
            CardState::Failed => Tint::Bad,
            CardState::New => Tint::Mild,
            CardState::Idle | CardState::Starting | CardState::Off | CardState::Elsewhere | CardState::Uninstalled => Tint::Quiet,
        },
    )
}

/// What a card says about its problem, in a few words: and that it is its window's.
pub fn card_problem_words(card: &Card) -> Option<String> {
    let words = problem_words(card.problem.as_ref()?);
    Some(if card.in_window { tr!("{problem}, in its window", problem = words) } else { words })
}

/// A problem in a few words.
fn problem_words(problem: &Problem) -> String {
    match problem {
        Problem::Failed(_) => tr!("Not working"),
        Problem::PortTaken { port, .. } => tr!("Port {port} is taken by another program", port = port),
        Problem::Older => tr!("Runs with older settings"),
        Problem::Missing(clients) => tr!("Not added to {clients} yet", clients = and_list(clients)),
        Problem::Uninstalled(clients) => tr!("Uninstalled, still in {clients}", clients = and_list(clients)),
    }
}

/// The words on a problem's fix.
pub fn fix_words(problem: &Problem) -> String {
    match problem {
        Problem::Failed(_) | Problem::Older => tr!("Restart"),
        Problem::PortTaken { free: Some(port), .. } => tr!("Use port {port}", port = port),
        Problem::PortTaken { free: None, .. } => tr!("Diagnose"),
        Problem::Missing(clients) => tr!("Add to {clients}", clients = and_list(clients)),
        Problem::Uninstalled(_) => tr!("Turn off"),
    }
}

/// "In 4 apps", "not working now".
pub fn assistant_words(assistant: &Assistant) -> String {
    if assistant.unread {
        return tr!("its settings can't be read");
    }
    match (assistant.working.len(), assistant.apps.len()) {
        (0, 0) => tr!("not working now"),
        (0, n) => trn!("used 1 app recently", "used {n} apps recently", n),
        (n, _) => trn!("working in 1 app", "working in {n} apps", n),
    }
}

/// What an assistant is doing in the apps, by name: those it works in now, and the others it used
/// recently.
pub fn assistant_apps(assistant: &Assistant) -> String {
    let names = |apps: Vec<&String>| and_list(&apps.into_iter().map(String::as_str).collect::<Vec<_>>());
    let working = names(assistant.working.iter().collect());
    let used = names(assistant.apps.iter().filter(|app| !assistant.working.contains(app)).collect());
    match (working.is_empty(), used.is_empty()) {
        (true, true) => tr!("Not working in an app now."),
        (false, true) => tr!("Working in {apps}.", apps = working),
        (true, false) => tr!("Used {apps} recently.", apps = used),
        (false, false) => tr!("Working in {apps}; used {others} recently.", apps = working, others = used),
    }
}

/// An assistant's chats on one engine, as the Details list them.
pub struct ChatGroup {
    pub client: Option<&'static str>,
    name: String,
    /// One of them used the app recently; otherwise they only connected.
    pub recent: bool,
    count: usize,
}

impl ChatGroup {
    /// "Claude Desktop", or "Claude Desktop ×3" for several chats.
    pub fn label(&self) -> String {
        if self.count > 1 {
            format!("{} ×{}", self.name, self.count)
        } else {
            self.name.clone()
        }
    }
}

/// An engine's chats, one line per assistant with how many chats it has, those using the app
/// first.
pub fn chat_groups(chats: &[crafthub::control::ChatStatus], quiet_stop: u64, clients: &[ClientRow]) -> Vec<ChatGroup> {
    let mut groups: Vec<ChatGroup> = Vec::new();
    for chat in chats {
        let (client, name) = who(chat, clients);
        let recent = used_recently(chat, quiet_stop);
        match groups.iter_mut().find(|group| group.client == client && group.name == name) {
            Some(group) => {
                group.recent |= recent;
                group.count += 1;
            }
            None => groups.push(ChatGroup { client, name, recent, count: 1 }),
        }
    }
    groups.sort_by_key(|group| !group.recent);
    groups
}

/// How things stand, as the round mark at the top of a window shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Working,
    Good,
    /// Something failed: red.
    Problem,
    /// Something needs the person: amber.
    Notice,
    /// It is off.
    Off,
}

/// What a diagnosis comes to: what its window says at the top, and what to do.
#[derive(Debug)]
pub struct Verdict {
    pub badge: Badge,
    pub title: String,
    pub about: String,
    /// How many things there are to put right.
    pub to_fix: usize,
    /// What the fixes do, and what else to know, in a sentence or two; empty with nothing to fix.
    pub advice: String,
}

/// Whether a check found something to put right: it failed, or there is a fix for it. Not being in
/// an assistant is no problem for an app that is off.
pub fn needs_fixing(view: &DiagnosisView, check: &Check) -> bool {
    check.mark == Mark::Fail || (check.fix.is_some() && (view.on || !matches!(check.topic, Topic::Client(_))))
}

/// What an app's checks come to, once they have run; that they are running, until then.
pub fn verdict(view: &DiagnosisView) -> Verdict {
    let name = &view.name;
    let all_well = |badge: Badge, title: String, about: String| Verdict { badge, title, about, to_fix: 0, advice: String::new() };
    if view.report.is_none() {
        return all_well(Badge::Working, tr!("Checking {name}…", name = name), tr!("This takes a few seconds."));
    }
    let problems: Vec<&Check> = view.checks.iter().filter(|check| needs_fixing(view, check)).collect();
    let Some(first) = problems.first() else {
        let server_up = view.checks.iter().any(|check| check.topic == Topic::Server && check.mark == Mark::Ok);
        return match (view.on, server_up) {
            (false, _) => all_well(Badge::Off, tr!("{name} is off", name = name), tr!("Turn it on to use it in your assistants.")),
            (true, true) => all_well(Badge::Good, tr!("{name} is working", name = name), tr!("New chats connect to it.")),
            (true, false) => all_well(Badge::Good, tr!("{name} is ready", name = name), tr!("It starts with the next chat.")),
        };
    };
    let title = match first.topic {
        Topic::Program => tr!("{name} can't be found", name = name),
        Topic::Client(_) => tr!("{name} is missing from an assistant", name = name),
        Topic::Settings => tr!("{name} runs with old settings", name = name),
        _ => tr!("{name} doesn't answer", name = name),
    };
    // What needs the person (an assistant without it, older settings) is amber, as on its card; what
    // failed is red.
    let needs_you = problems.iter().all(|check| check.mark != Mark::Fail && matches!(check.topic, Topic::Client(_) | Topic::Settings));
    let mut advice: Vec<String> = Vec::new();
    for check in &problems {
        let line = match (&check.fix, check.topic) {
            (Some(Fix::Port(_)), _) => tr!("Move {name} to a free port and it starts by itself.", name = name),
            (Some(Fix::Restart), Topic::Settings) => tr!("Restart it to apply the current settings."),
            (Some(Fix::Restart), _) => tr!("Restart it to try again: the full report has the engine's last lines."),
            (Some(Fix::TurnOn), _) => tr!("Add it to every assistant that is on."),
            (None, Topic::Program) => tr!("Install or update {name} with the ArtCraft launcher.", name = name),
            (None, _) => continue,
        };
        if !advice.contains(&line) {
            advice.push(line);
        }
    }
    if problems.iter().any(|check| matches!(check.topic, Topic::Port(_) | Topic::Server | Topic::Engine)) {
        advice.push(tr!("Chats open while it wasn't working can't reach it: start a new chat."));
    }
    Verdict {
        badge: if needs_you { Badge::Notice } else { Badge::Problem },
        title,
        about: trn!("One thing to fix.", "{n} things to fix.", problems.len()),
        to_fix: problems.len(),
        advice: advice.join(" "),
    }
}
