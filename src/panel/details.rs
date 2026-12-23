//! The Details tab: every app with what runs for it (engines, chats, memory) and every action for
//! it, with its search and filters.

use super::*;
use crafthub::control::EngineState;

/// An engine in the Details: what it is, what it is doing, who uses it, and what it runs.
pub(super) struct Engine {
    label: String,
    word: String,
    color: Color32,
    chats: Vec<crafthub::control::ChatStatus>,
    pid: u32,
    started: u64,
    memory: u64,
    programs: Vec<crafthub::control::ProgramStatus>,
}

/// Below this width, the Details stack each app's details instead of setting them in columns.
pub(super) const NARROW_DETAILS: f32 = 800.0;

/// An engine's chats: each assistant's dot and name, with how many chats it has; faded, with a
/// ring, when they only connected. Within `width`, those that don't fit are counted in a "+N"
/// that names them on hover; with no width, they wrap.
pub(super) fn chat_names(ui: &mut Ui, chats: &[crafthub::control::ChatStatus], width: Option<f32>) {
    let groups = chat_groups(chats);
    let spacing = ui.spacing().item_spacing.x;
    let item_width = |ui: &Ui, group: &ChatGroup| 10.0 + 5.0 + galley(ui, &group.label(), 12.5, th().text).size().x;
    let mut shown = groups.len();
    if let Some(width) = width {
        let all: f32 = groups.iter().map(|group| item_width(ui, group)).sum::<f32>() + spacing * groups.len().saturating_sub(1) as f32;
        if all > width {
            let more = galley(ui, &format!("+{}", groups.len()), 12.5, th().muted).size().x + spacing;
            let mut used = 0.0;
            shown = 0;
            for group in &groups {
                let next = item_width(ui, group) + if shown > 0 { spacing } else { 0.0 };
                if used + next + more > width {
                    break;
                }
                used += next;
                shown += 1;
            }
        }
    }
    // Each one sized before it is placed, so a wrapping line can move it whole to the next row.
    for group in &groups[..shown] {
        let (rect, response) = ui.allocate_exact_size(vec2(item_width(ui, group), 18.0), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, group.label()));
        let color = theme::client_color(group.client).gamma_multiply(if group.recent { 1.0 } else { 0.45 });
        let center = pos2(rect.left() + 5.0, rect.center().y);
        if group.recent {
            ui.painter().circle_filled(center, 4.5, color);
        } else {
            ui.painter().circle_stroke(center, 3.8, Stroke::new(1.5_f32, color));
        }
        let text = if group.recent { th().text } else { th().muted };
        paint_text(ui, pos2(rect.left() + 15.0, rect.center().y), &group.label(), 12.5, text, rect.width() - 14.0);
        if !group.recent {
            response.on_hover_text(tr!("Connected, but not using the app"));
        }
    }
    let rest = &groups[shown..];
    if !rest.is_empty() {
        let names = rest.iter().map(ChatGroup::label).collect::<Vec<_>>().join(", ");
        ui.add(egui::Label::new(words(format!("+{}", rest.len()), 12.5, th().muted)).extend()).on_hover_text(names);
    }
}

/// How long a process has run, the memory it holds and its number, in words on one line:
/// "running 2 h · 412 MB · process 1234".
pub(super) fn figures_in_words(started: u64, memory: u64, pid: u32) -> String {
    let mut parts = Vec::new();
    if started != 0 {
        parts.push(tr!("running {time}", time = since(started)));
    }
    if memory > 0 {
        parts.push(bytes(memory));
    }
    parts.push(tr!("process {pid}", pid = pid));
    parts.join(" · ")
}

/// The widest a filter's button gets: longer words are cut short.
pub(super) const FILTER_BUTTON_MAX: f32 = 180.0;

/// How wide a filter's button is for these words, with a dot before them or not.
pub(super) fn filter_button_width(ui: &Ui, label: &str, dot: bool) -> f32 {
    let extra = 34.0 + if dot { 14.0 } else { 0.0 };
    (galley(ui, label, 13.0, th().text).size().x + extra).min(FILTER_BUTTON_MAX)
}

/// A filter's button: what is picked, a dot in the first assistant picked's colour, and a small
/// triangle. A click opens its menu, `id`.
pub(super) fn filter_button(ui: &mut Ui, id: egui::Id, label: &str, dot: Option<Color32>, active: bool) -> egui::Response {
    let width = filter_button_width(ui, label, dot.is_some());
    let (rect, button) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, label));
    let open = ui.memory(|memory| memory.is_popup_open(id));
    let fill = if active || open {
        th().wash
    } else if button.hovered() {
        th().popup
    } else {
        th().surface
    };
    ui.painter().rect_filled(rect, CornerRadius::same(15), fill);
    let mut x = rect.left() + 12.0;
    if let Some(color) = dot {
        ui.painter().circle_filled(pos2(x + 4.0, rect.center().y), 4.5, color);
        x += 14.0;
    }
    let room = rect.right() - 22.0 - x;
    let said = paint_text(ui, pos2(x, rect.center().y), label, 13.0, if active { th().jade_text } else { th().text }, room);
    paint_fold(ui.painter(), pos2(said.right() + 9.0, rect.center().y), true, th().muted);
    let button = button.on_hover_cursor(egui::CursorIcon::PointingHand);
    if button.clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(id));
    }
    button
}

/// A line of a menu where several things can be picked: a box, ticked when picked, a dot in an
/// assistant's colour, the words, and how many apps it has, at the right.
pub(super) fn check_item(ui: &mut Ui, text: &str, color: Color32, count: usize, chosen: bool, dot: Option<Color32>) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, chosen, text));
    let y = rect.center().y;
    if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), th().button);
    }
    let tick = Rect::from_center_size(pos2(rect.left() + 18.0, y), vec2(14.0, 14.0));
    if chosen {
        ui.painter().rect_filled(tick, CornerRadius::same(3), th().jade);
        paint_check(ui.painter(), tick.center(), 8.0, theme::INK);
    } else {
        ui.painter().rect_stroke(tick, CornerRadius::same(3), Stroke::new(1.2_f32, th().line_hover), StrokeKind::Inside);
    }
    let mut x = tick.right() + 10.0;
    if let Some(dot) = dot {
        ui.painter().circle_filled(pos2(x + 4.5, y), 4.5, dot);
        x += 17.0;
    }
    let number = count.to_string();
    let number_width = galley(ui, &number, 12.0, th().muted).size().x;
    let number_x = rect.right() - 12.0 - number_width;
    paint_text(ui, pos2(number_x, y), &number, 12.0, if count == 0 { th().caption } else { th().muted }, number_width + 1.0);
    paint_text(ui, pos2(x, y), text, BODY_SIZE, color, number_x - 10.0 - x);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Picks `item` in a filter, or takes it out when it was picked.
pub(super) fn toggle<T: PartialEq>(picked: &mut Vec<T>, item: T) {
    match picked.iter().position(|other| *other == item) {
        Some(at) => drop(picked.remove(at)),
        None => picked.push(item),
    }
}

/// "412 MB", "1.2 GB"; a dash for none.
pub(super) fn bytes(count: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    match count as f64 / MB {
        0.0 => "—".to_string(),
        mb if mb < 1.0 => "1 MB".to_string(),
        mb if mb < 1024.0 => format!("{} MB", mb.round()),
        mb => format!("{:.1} GB", mb / 1024.0),
    }
}

/// "52 min", "2 h 10 min", since a time in seconds since the epoch.
pub(super) fn since(started: u64) -> String {
    let now = crafthub::timefmt::now_secs();
    let minutes = now.saturating_sub(started) / 60;
    match minutes {
        0 => tr!("under a minute"),
        m if m < 60 => tr!("{m} min", m = m),
        m => tr!("{h} h {m} min", h = m / 60, m = m % 60),
    }
}

/// An engine's state in a word, and its colour.
pub(super) fn engine_state(state: EngineState, working: bool) -> (String, Color32) {
    match state {
        _ if working => (tr!("working"), th().jade_text),
        EngineState::Ready => (tr!("idle"), th().muted),
        EngineState::Starting => (tr!("starting"), th().muted),
        EngineState::Idle => (tr!("stopped while unused"), th().muted),
        EngineState::Failed => (tr!("failed"), th().red_text),
        EngineState::Stopped | EngineState::Unknown => (tr!("stopped"), th().muted),
    }
}

/// An app's state in the Details, in a word.
pub(super) fn state_in_details(row: &Row) -> (String, Color32) {
    let state = &row.state;
    match state.kind {
        StateKind::On if state.status.as_ref().is_some_and(|s| s.chats.iter().chain(s.workspaces.iter().flat_map(|w| &w.chats)).any(model::working_now)) => {
            (tr!("Working"), th().jade_text)
        }
        StateKind::On => (tr!("On"), th().jade_text),
        StateKind::Ready => (tr!("Ready"), th().jade_text),
        StateKind::Starting => (tr!("Starting…"), th().muted),
        StateKind::New => (tr!("Not added"), th().amber_text),
        StateKind::Off => (tr!("Off"), th().muted),
        StateKind::Other => (tr!("Set up by another tool"), th().muted),
        StateKind::Error => (tr!("Failed"), th().red_text),
        StateKind::PortBusy => (tr!("Port taken"), th().red_text),
        StateKind::NotInstalled => (tr!("Not installed"), th().muted),
    }
}

impl Panel {
    /// What runs for each app, who uses it, for how long, as which process; every action for an
    /// app in its ···.
    pub(crate) fn details_tab(&mut self, ui: &mut Ui, rows: &[Row], overview: &Overview, busy: Option<&Busy>) {
        let focus = self.details_focus.take();
        // An app opened from the overview always shows: the filters let it.
        if focus.is_some() {
            self.clear_details_filters();
        }
        // In alphabetical order, an app's window right after it.
        let base_name =
            |row: &Row| rows.iter().find(|other| other.app.id == row.app.base_id()).map_or_else(|| row.app.name.clone(), |base| base.app.name.clone());
        let mut present: Vec<&Row> = rows.iter().filter(|row| model::present(row)).collect();
        present.sort_by_key(|row| (base_name(row).to_lowercase(), row.app.live.is_some()));
        self.details_filters(ui, &present, overview);
        ui.add_space(12.0);
        let (search, states, by) = (self.details_search.clone(), self.details_show.clone(), self.details_by.clone());
        let shown: Vec<&Row> = present.into_iter().filter(|row| model::shows(row, overview, &states, &search, &by)).collect();
        if shown.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(words(tr!("No app matches."), 14.0, th().muted));
                ui.add_space(6.0);
                if link(ui, words(tr!("Show every app"), 13.0, th().jade_text), true).clicked() {
                    self.clear_details_filters();
                }
            });
            return;
        }
        for row in shown {
            let focused = focus.as_deref() == Some(row.app.base_id()) && row.app.live.is_none();
            let frame = egui::Frame::new().fill(th().surface).corner_radius(12).inner_margin(Margin { left: 16, right: 14, top: 10, bottom: 10 });
            let frame = if focused { frame.stroke(Stroke::new(1.5_f32, th().jade)) } else { frame };
            let shown = frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.detail_block(ui, row, busy);
            });
            if focused {
                shown.response.scroll_to_me(Some(Align::TOP));
            }
            ui.add_space(8.0);
        }
    }

    pub(super) fn open_details(&mut self, id: &str) {
        self.tab = Tab::Details;
        self.details_focus = Some(id.to_string());
    }

    pub(super) fn clear_details_filters(&mut self) {
        self.details_search.clear();
        self.details_show.clear();
        self.details_by.clear();
    }

    /// The search, and two menus where several can be picked: the states, with how many apps each
    /// has, and the assistants using them. On one line, or the search over the menus when the
    /// window is too narrow for both.
    pub(super) fn details_filters(&mut self, ui: &mut Ui, present: &[&Row], overview: &Overview) {
        // The assistants that used an app recently; one picked that no longer has goes from the filter.
        let users: Vec<&model::Assistant> = overview.assistants.iter().filter(|assistant| !assistant.apps.is_empty()).collect();
        let key = |assistant: &model::Assistant| model::assistant_key(assistant.client, &assistant.name);
        self.details_by.retain(|picked| users.iter().any(|assistant| key(assistant) == *picked));
        let picked_users: Vec<&model::Assistant> = self.details_by.iter().filter_map(|picked| users.iter().find(|a| key(a) == *picked).copied()).collect();
        let states_label = model::picked_label(&self.details_show.iter().map(|show| show.label()).collect::<Vec<_>>(), tr!("State"));
        let users_label = model::picked_label(&picked_users.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), tr!("Assistants"));
        let menus = filter_button_width(ui, &states_label, false)
            + if users.is_empty() { 0.0 } else { 8.0 + filter_button_width(ui, &users_label, !picked_users.is_empty()) };
        // The search and its ×, then the menus.
        let one_line = ui.available_width() - menus - 8.0 - 26.0 >= 190.0;
        let search_width = if one_line { (ui.available_width() - menus - 8.0 - 26.0).min(300.0) } else { ui.available_width() - 26.0 };
        let search_line = |this: &mut Self, ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let field = egui::TextEdit::singleline(&mut this.details_search)
                .hint_text(tr!("Search apps"))
                .desired_width(search_width - 24.0)
                .margin(Margin::symmetric(12, 7))
                .font(FontId::proportional(13.0));
            let searching = ui.add(field);
            if this.details_search.is_empty() {
                ui.add_space(10.0);
            } else {
                let clear = ui.add(egui::Label::new(words("×", 16.0, th().muted)).sense(Sense::click()));
                clear.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Clear the search")));
                let clear = clear.on_hover_text(tr!("Clear the search"));
                if clear.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    this.details_search.clear();
                    searching.request_focus();
                }
            }
        };
        let menus_line = |this: &mut Self, ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (search, states, by) = (this.details_search.clone(), this.details_show.clone(), this.details_by.clone());
            // The states.
            let id = egui::Id::new("details states");
            let button = filter_button(ui, id, &states_label, None, !states.is_empty());
            checklist(ui, id, &button, button.rect.left_bottom() + vec2(0.0, 6.0), egui::Align2::LEFT_TOP, 230.0, |ui| {
                for show in model::Show::EVERY {
                    let count = present.iter().filter(|row| model::shows(row, overview, &[show], &search, &by)).count();
                    let chosen = states.contains(&show);
                    let color = if show == model::Show::NeedYou && count > 0 { th().amber_text } else { th().text };
                    if check_item(ui, &show.label(), color, count, chosen, None).clicked() {
                        toggle(&mut this.details_show, show);
                    }
                }
                if !states.is_empty() {
                    ui.separator();
                    if menu_item(ui, &tr!("Clear the filter"), th().jade_text, None, true).clicked() {
                        this.details_show.clear();
                    }
                }
            });
            if users.is_empty() {
                return;
            }
            // The assistants.
            let id = egui::Id::new("details assistants");
            let first = picked_users.first().map(|assistant| theme::client_color(assistant.client));
            let button = filter_button(ui, id, &users_label, first, first.is_some());
            checklist(ui, id, &button, button.rect.left_bottom() + vec2(0.0, 6.0), egui::Align2::LEFT_TOP, 250.0, |ui| {
                for assistant in &users {
                    let assistant_key = key(assistant);
                    let count = present.iter().filter(|row| model::shows(row, overview, &states, &search, std::slice::from_ref(&assistant_key))).count();
                    let chosen = by.contains(&assistant_key);
                    if check_item(ui, &assistant.name, th().text, count, chosen, Some(theme::client_color(assistant.client))).clicked() {
                        toggle(&mut this.details_by, assistant_key);
                    }
                }
                if !by.is_empty() {
                    ui.separator();
                    if menu_item(ui, &tr!("Clear the filter"), th().jade_text, None, true).clicked() {
                        this.details_by.clear();
                    }
                }
            });
        };
        if one_line {
            ui.horizontal(|ui| {
                search_line(self, ui);
                menus_line(self, ui);
            });
        } else {
            ui.horizontal(|ui| search_line(self, ui));
            ui.add_space(8.0);
            ui.horizontal(|ui| menus_line(self, ui));
        }
    }

    pub(super) fn detail_block(&mut self, ui: &mut Ui, row: &Row, busy: Option<&Busy>) {
        let (app, state) = (&row.app, &row.state);
        let wait = busy.is_some_and(|b| b.app.as_deref() == Some(app.id.as_str()));
        // Narrow, the state and the ··· go on the name's line, the settings under it on lines of
        // their own, and each engine's details stack instead of standing in columns.
        let narrow = ui.available_width() < NARROW_DETAILS;
        if narrow {
            self.detail_header_narrow(ui, row, wait, busy);
        } else {
            self.detail_header(ui, row, wait, busy);
        }
        let Some(status) = &state.status else { return };
        self.engines(ui, app, status, narrow);
    }

    /// An app's name, its state and its ···, and its settings, in the width of a wide window.
    pub(super) fn detail_header(&mut self, ui: &mut Ui, row: &Row, wait: bool, busy: Option<&Busy>) {
        let (app, state) = (&row.app, &row.state);
        ui.horizontal(|ui| {
            let (bar, _) = ui.allocate_exact_size(vec2(4.0, 30.0), Sense::hover());
            ui.painter().rect_filled(bar, CornerRadius::same(2), Color32::from_rgb(app.color[0], app.color[1], app.color[2]));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let name = if app.live.is_some() { tr!("{app} · in its window", app = app.name.replace(" Live", "")) } else { app.name.clone() };
                    ui.label(words(name, 15.5, th().strong));
                    match app.origin {
                        Origin::Custom => drop(ui.label(words(tr!("custom"), SMALL_SIZE, th().caption))),
                        Origin::Community => drop(ui.label(words(tr!("community"), SMALL_SIZE, th().caption))),
                        Origin::Official => {}
                    }
                    if !app.tagline.is_empty() && app.live.is_none() {
                        ui.label(words(lang::any(&app.tagline), SMALL_SIZE, th().muted));
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let files_width = (ui.available_width() * 0.45).clamp(220.0, 360.0);
                    ui.allocate_ui_with_layout(vec2(files_width, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(files_width);
                        self.files_value(ui, app, state, wait);
                    });
                    if app.port != 0 && app.installed() {
                        ui.label(words("·", 12.0, th().caption));
                        ui.label(words(tr!("port"), 12.0, th().caption));
                        self.port_field(ui, app, wait);
                    }
                    if let Some(status) = &state.status {
                        ui.label(words("·", 12.0, th().caption));
                        let server = tr!("server running {time}", time = since(status.started_at));
                        let server = if status.memory > 0 { format!("{server}, {}", bytes(status.memory)) } else { server };
                        ui.label(words(server, 12.0, th().muted)).on_hover_text(tr!("The hub's server for this app, process {pid}", pid = status.pid));
                    }
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.state_and_menu(ui, row, wait, busy));
        });
    }

    /// The same in a narrow window: the name with the state and the ··· at the right, what the
    /// app is, then its files, its port and its server, each on a line of its own.
    pub(super) fn detail_header_narrow(&mut self, ui: &mut Ui, row: &Row, wait: bool, busy: Option<&Busy>) {
        let (app, state) = (&row.app, &row.state);
        ui.horizontal_top(|ui| {
            let (bar, _) = ui.allocate_exact_size(vec2(4.0, 1.0), Sense::hover());
            ui.add_space(6.0);
            let block = ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (word, _) = state_in_details(row);
                    let state_width = if wait { 14.0 } else { galley(ui, &word, 13.0, th().text).size().x } + 10.0 + 34.0;
                    let name = if app.live.is_some() { tr!("{app} · in its window", app = app.name.replace(" Live", "")) } else { app.name.clone() };
                    label_up_to(ui, ui.available_width() - state_width - 8.0, words(name, 15.5, th().strong));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.state_and_menu(ui, row, wait, busy));
                });
                let origin = match app.origin {
                    Origin::Custom => Some(tr!("custom")),
                    Origin::Community => Some(tr!("community")),
                    Origin::Official => None,
                };
                let tagline = (!app.tagline.is_empty() && app.live.is_none()).then(|| lang::any(&app.tagline));
                let about = [origin, tagline].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                if !about.is_empty() {
                    ui.add(egui::Label::new(words(about, SMALL_SIZE, th().muted)).wrap());
                }
                let files_width = ui.available_width().min(420.0);
                ui.allocate_ui_with_layout(vec2(files_width, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_width(files_width);
                    self.files_value(ui, app, state, wait);
                });
                let port = app.port != 0 && app.installed();
                if port || state.status.is_some() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if port {
                            ui.label(words(tr!("port"), 12.0, th().caption));
                            self.port_field(ui, app, wait);
                        }
                        if let Some(status) = &state.status {
                            if port {
                                ui.label(words("·", 12.0, th().caption));
                            }
                            let server = tr!("server running {time}", time = since(status.started_at));
                            let server = if status.memory > 0 { format!("{server}, {}", bytes(status.memory)) } else { server };
                            ui.add(egui::Label::new(words(server, 12.0, th().muted)).truncate())
                                .on_hover_text(tr!("The hub's server for this app, process {pid}", pid = status.pid));
                        }
                    });
                }
            });
            let bar = Rect::from_x_y_ranges(bar.x_range(), block.response.rect.y_range());
            ui.painter().rect_filled(bar, CornerRadius::same(2), Color32::from_rgb(app.color[0], app.color[1], app.color[2]));
        });
    }

    /// The state in a word, or a turning arc while something is under way, and the ··· at the right.
    pub(super) fn state_and_menu(&mut self, ui: &mut Ui, row: &Row, wait: bool, busy: Option<&Busy>) {
        ui.spacing_mut().item_spacing.x = 10.0;
        self.app_menu(ui, row, wait || busy.is_some());
        if wait {
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            paint_turning(ui, rect.center(), 5.5, th().on);
        } else {
            let (word, color) = state_in_details(row);
            ui.label(words(word, 13.0, color)).on_hover_text(lang::any(&row.state.tip));
        }
    }

    /// What runs for an app: the shared engine (or its window), each private one, who uses each,
    /// for how long, with how much memory, as which process, and the programs each started. In
    /// columns, or stacked on short lines in a narrow window.
    pub(super) fn engines(&mut self, ui: &mut Ui, app: &App, status: &crafthub::control::Status, narrow: bool) {
        // What runs: the shared engine (or the window), each private one.
        let label = if app.live.is_some() { tr!("In the window") } else { tr!("Shared") };
        let (word, color) = engine_state(status.engine.state, status.chats.iter().any(model::working_now));
        let mut engines = vec![Engine {
            label,
            word,
            color,
            chats: status.chats.clone(),
            pid: status.engine.pid,
            started: status.engine.started_at,
            memory: status.engine.memory,
            programs: status.engine.programs.clone(),
        }];
        for workspace in &status.workspaces {
            let (word, color) = engine_state(workspace.state, workspace.chats.iter().any(model::working_now));
            engines.push(Engine {
                label: tr!("Private {name}", name = workspace.name),
                word,
                color,
                chats: workspace.chats.clone(),
                pid: workspace.pid,
                started: workspace.started_at,
                memory: workspace.memory,
                programs: workspace.programs.clone(),
            });
        }
        if narrow {
            for engine in engines {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_space(18.0);
                    ui.label(words(engine.label, 13.0, th().text));
                    ui.label(words(engine.word, 12.5, engine.color));
                });
                if !engine.chats.is_empty() {
                    // Indented as a whole, so a second row starts under the first.
                    ui.horizontal_top(|ui| {
                        ui.add_space(30.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
                            chat_names(ui, &engine.chats, None);
                        });
                    });
                }
                if engine.pid != 0 {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        let text = figures_in_words(engine.started, engine.memory, engine.pid);
                        ui.add(egui::Label::new(words(text, 12.0, th().muted)).truncate());
                    });
                }
                for program in &engine.programs {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add_space(30.0);
                        let (tick, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter()
                            .line_segment([pos2(tick.left(), tick.center().y), pos2(tick.right(), tick.center().y)], Stroke::new(1.0_f32, th().caption));
                        ui.label(RichText::new(&program.name).font(FontId::monospace(11.5)).color(th().caption))
                            .on_hover_text(tr!("Started by this engine: it ends with it"));
                        let text = figures_in_words(program.started_at, program.memory, program.pid);
                        ui.add(egui::Label::new(words(text, 11.5, th().caption)).truncate());
                    });
                }
            }
            return;
        }
        ui.add_space(8.0);
        // RUNS AS, USED BY, RUNNING FOR, MEMORY, PROCESS: where each column starts, how wide it is.
        let total = ui.available_width();
        let columns = [(10.0, 200.0), (222.0, (total - 222.0 - 340.0).max(180.0)), (total - 330.0, 120.0), (total - 200.0, 100.0), (total - 90.0, 80.0)];
        let (heading, _) = ui.allocate_exact_size(vec2(total, 16.0), Sense::hover());
        for (text, (x, width)) in [tr!("RUNS AS"), tr!("USED BY"), tr!("RUNNING FOR"), tr!("MEMORY"), tr!("PROCESS")].iter().zip(columns) {
            cell(ui, heading, x, width, 14.0, Layout::left_to_right(Align::Center)).label(caption(text));
        }
        let figures = |ui: &mut Ui, line: Rect, running: String, memory: u64, pid: u32, color: Color32| {
            cell(ui, line, columns[2].0, columns[2].1, 22.0, Layout::left_to_right(Align::Center)).label(words(running, 12.5, color));
            cell(ui, line, columns[3].0, columns[3].1, 22.0, Layout::left_to_right(Align::Center)).label(words(bytes(memory), 12.5, color));
            let process = if pid != 0 { pid.to_string() } else { "—".to_string() };
            cell(ui, line, columns[4].0, columns[4].1, 22.0, Layout::left_to_right(Align::Center))
                .label(RichText::new(process).font(FontId::monospace(11.5)).color(color));
        };
        for engine in engines {
            let (line, _) = ui.allocate_exact_size(vec2(total, 30.0), Sense::hover());
            let mut runs = cell(ui, line, columns[0].0, columns[0].1, 22.0, Layout::left_to_right(Align::Center));
            runs.spacing_mut().item_spacing.x = 8.0;
            runs.label(words(engine.label, 13.0, th().text));
            runs.label(words(engine.word, 12.5, engine.color));
            let mut used = cell(ui, line, columns[1].0, columns[1].1, 22.0, Layout::left_to_right(Align::Center));
            used.spacing_mut().item_spacing.x = 12.0;
            if engine.chats.is_empty() {
                used.label(words("—", 12.5, th().caption));
            }
            chat_names(&mut used, &engine.chats, Some(columns[1].1));
            let running = if engine.pid != 0 && engine.started != 0 { since(engine.started) } else { "—".to_string() };
            figures(ui, line, running, engine.memory, engine.pid, th().muted);
            // The programs it started, under it: they end with it.
            for program in &engine.programs {
                let (line, _) = ui.allocate_exact_size(vec2(total, 24.0), Sense::hover());
                let mut name = cell(ui, line, columns[0].0 + 14.0, columns[0].1 + columns[1].1, 20.0, Layout::left_to_right(Align::Center));
                name.spacing_mut().item_spacing.x = 8.0;
                let (tick, _) = name.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                name.painter().line_segment([pos2(tick.left(), tick.center().y), pos2(tick.right(), tick.center().y)], Stroke::new(1.0_f32, th().caption));
                name.label(RichText::new(&program.name).font(FontId::monospace(11.5)).color(th().caption))
                    .on_hover_text(tr!("Started by this engine: it ends with it"));
                let running = if program.started_at != 0 { since(program.started_at) } else { "—".to_string() };
                figures(ui, line, running, program.memory, program.pid, th().caption);
            }
        }
    }

    /// Every action for an app, in its ···.
    pub(super) fn app_menu(&mut self, ui: &mut Ui, row: &Row, wait: bool) {
        let (app, state) = (&row.app, &row.state);
        let id = egui::Id::new(("more", &app.id));
        let open = ui.memory(|memory| memory.is_popup_open(id));
        let more = ui.add_enabled(!wait, Flat::new("", if open { Look::Outline } else { Look::Plain }).padding(8.0).min_width(30.0)).on_hover_text(tr!("More"));
        more.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, !wait, tr!("More: {app}", app = app.name)));
        paint_more(ui.painter(), more.rect.center(), if wait { th().caption } else { th().text });
        if more.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(id));
        }
        let on = state.is_on();
        let custom = app.origin == Origin::Custom;
        let live = app.live.is_some();
        let can_go_live = row.can_go_live && app.configured && app.installed() && !row.live_set_up;
        more_menu(ui, id, &more, |ui| {
            match state.kind {
                StateKind::New => {
                    if menu_item(ui, &tr!("Add"), th().text, None, app.available()).clicked() {
                        self.send(Job::Add(app.id.clone()));
                    }
                }
                // Uninstalled while it was on: what is left to do is to take it out of the clients.
                StateKind::NotInstalled if !state.left_in.is_empty() => {
                    if menu_item(ui, &tr!("Turn off"), th().text, None, true).clicked() {
                        self.send(Job::TurnOff(app.id.clone()));
                    }
                }
                StateKind::Off | StateKind::Other | StateKind::NotInstalled => {
                    if menu_item(ui, &tr!("Turn on"), th().text, None, app.available()).clicked() {
                        self.send(Job::TurnOn(app.id.clone()));
                    }
                }
                _ => {
                    if menu_item(ui, &tr!("Turn off"), th().text, None, true).clicked() {
                        self.send(Job::TurnOff(app.id.clone()));
                    }
                }
            }
            if on && menu_item(ui, &tr!("Restart"), th().text, None, true).clicked() {
                self.send(Job::Restart(app.id.clone()));
            }
            let note = tr!("checks each step and says how to fix it");
            if menu_item(ui, &tr!("Diagnose"), th().text, Some(&note), true).clicked() {
                self.diagnose(&app.id);
            }
            if on || can_go_live {
                ui.separator();
            }
            if on
                && menu_item(ui, &tr!("Add to every AI assistant"), th().text, None, true)
                    .on_hover_text(tr!("Register it with every assistant that is on"))
                    .clicked()
            {
                self.send(Job::TurnOn(app.id.clone()));
            }
            if can_go_live {
                let about = tr!(
                    "Adds a second server, {name} Live, that opens {name} on your screen and works in it: you watch the work and correct it by hand",
                    name = app.name
                );
                if menu_item(ui, &tr!("Also with the app open"), th().text, None, true).on_hover_text(about).clicked() {
                    self.send(Job::TurnOn(hub::live_id(&app.id)));
                }
            }
            ui.separator();
            let removable = custom || live;
            if menu_item(ui, &tr!("Remove from the hub"), th().red_text, (!removable).then(|| tr!("custom apps only")).as_deref(), removable).clicked() {
                self.send(Job::Remove(app.id.clone()));
            }
        });
    }
}
