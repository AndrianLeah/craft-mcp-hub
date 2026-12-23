//! The Details tab: every app with what runs for it (engines, chats, memory) and every action for
//! it, with its search and filters.

use crate::app::{Now, Panel, Tab};
use crate::forms::RootEdit;
use crate::jobs::Job;
use crate::lang;
use crate::model::{self, chat_groups, ChatGroup, Overview};
use crate::shared::{ClientRow, Note, Row};
use crate::text::{bytes, figures_in_words, file_name, since};
use crate::theme::{self, th};
use crate::widgets::{
    caption, cell, galley, label_up_to, link, menu_item, name_field, paint_check, paint_fold, paint_more, paint_text, paint_turning, place_of, words, Flat,
    Look, Popup, BODY_SIZE, SMALL_SIZE,
};
use crate::windows::Window;
use crafthub::hub::{self, App, AppState, Origin, StateKind};
use crafthub::paths;
use crafthub::sync::lock;
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui};

/// An engine in the Details: what it is, what it is doing, who uses it, and what it runs.
struct Engine {
    label: String,
    word: String,
    color: Color32,
    chats: Vec<ChatGroup>,
    pid: u32,
    started: u64,
    memory: u64,
    programs: Vec<crafthub::control::ProgramStatus>,
}

/// What the heading of an app says, in a wide window and in a narrow one.
struct AppTitle {
    name: String,
    /// Where it comes from, when it isn't one of ArtCraft's own.
    origin: Option<String>,
    tagline: Option<String>,
    /// It has a port, and it can be changed.
    port: bool,
    /// How long its server has run and the memory it holds, and which process it is.
    server: Option<(String, String)>,
}

impl AppTitle {
    fn of(row: &Row) -> AppTitle {
        let app = &row.app;
        let server = row.state.status.as_ref().map(|status| {
            let running = tr!("server running {time}", time = since(status.started_at));
            let running = if status.memory > 0 { format!("{running}, {}", bytes(status.memory)) } else { running };
            (running, tr!("The hub's server for this app, process {pid}", pid = status.pid))
        });
        AppTitle {
            name: if app.live.is_some() { tr!("{app} · in its window", app = app.name.replace(" Live", "")) } else { app.name.clone() },
            origin: match app.origin {
                Origin::Custom => Some(tr!("custom")),
                Origin::Community => Some(tr!("community")),
                Origin::Official => None,
            },
            tagline: (!app.tagline.is_empty() && app.live.is_none()).then(|| lang::any(&app.tagline)),
            port: app.port != 0 && app.installed(),
            server,
        }
    }
}

/// Below this width, the Details stack each app's details instead of setting them in columns.
const NARROW_DETAILS: f32 = 800.0;

/// An engine's chats: each assistant's dot and name, with how many chats it has; faded, with a
/// ring, when they only connected. Within `width`, those that don't fit are counted in a "+N"
/// that names them on hover; with no width, they wrap.
fn chat_names(ui: &mut Ui, groups: &[ChatGroup], width: Option<f32>) {
    let spacing = ui.spacing().item_spacing.x;
    let item_width = |ui: &Ui, group: &ChatGroup| 10.0 + 5.0 + galley(ui, &group.label(), 12.5, th().text).size().x;
    let mut shown = groups.len();
    if let Some(width) = width {
        let all: f32 = groups.iter().map(|group| item_width(ui, group)).sum::<f32>() + spacing * groups.len().saturating_sub(1) as f32;
        if all > width {
            let more = galley(ui, &format!("+{}", groups.len()), 12.5, th().muted).size().x + spacing;
            let mut used = 0.0;
            shown = 0;
            for group in groups {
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

/// The widest a filter's button gets: longer words are cut short.
const FILTER_BUTTON_MAX: f32 = 180.0;

/// How wide a filter's button is for these words, with a dot before them or not.
fn filter_button_width(ui: &Ui, label: &str, dot: bool) -> f32 {
    let extra = 34.0 + if dot { 14.0 } else { 0.0 };
    (galley(ui, label, 13.0, th().text).size().x + extra).min(FILTER_BUTTON_MAX)
}

/// A filter's button: what is picked, a dot in the first assistant picked's colour, and a small
/// triangle. A click opens its menu, `id`.
fn filter_button(ui: &mut Ui, id: egui::Id, label: &str, dot: Option<Color32>, active: bool) -> egui::Response {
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
fn check_item(ui: &mut Ui, text: &str, color: Color32, count: usize, chosen: bool, dot: Option<Color32>) -> egui::Response {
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
fn toggle<T: PartialEq>(picked: &mut Vec<T>, item: T) {
    match picked.iter().position(|other| *other == item) {
        Some(at) => drop(picked.remove(at)),
        None => picked.push(item),
    }
}

/// An engine's state in a word, and its colour.
fn engine_state(state: &str, working: bool) -> (String, Color32) {
    match state {
        _ if working => (tr!("working"), th().jade_text),
        "ready" => (tr!("idle"), th().muted),
        "starting" => (tr!("starting"), th().muted),
        "idle" => (tr!("stopped while unused"), th().muted),
        "failed" => (tr!("failed"), th().red_text),
        _ => (tr!("stopped"), th().muted),
    }
}

/// An app's state in the Details, in a word.
fn state_in_details(row: &Row) -> (String, Color32) {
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
    pub fn details_tab(&mut self, ui: &mut Ui, now: &Now) {
        let (rows, overview) = (&now.rows, &now.overview);
        let focus = self.details_focus.take();
        // An app opened from the overview always shows: the filters let it.
        if focus.is_some() {
            self.clear_details_filters();
        }
        // In alphabetical order, an app's window right after it.
        let base_name =
            |row: &Row| rows.iter().find(|other| other.app.id == row.app.base_id()).map_or_else(|| row.app.name.clone(), |base| base.app.name.clone());
        let mut listed: Vec<&Row> = rows.iter().filter(|row| model::listed(row)).collect();
        listed.sort_by_key(|row| (base_name(row).to_lowercase(), row.app.live.is_some()));
        self.details_filters(ui, &listed, overview);
        ui.add_space(12.0);
        let (search, states, by) = (self.details_search.clone(), self.details_show.clone(), self.details_by.clone());
        let shown: Vec<&Row> = listed.into_iter().filter(|row| model::shows(row, overview, &states, &search, &by)).collect();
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
            let mut place = place_of(ui, &row.app.id, ui.available_rect_before_wrap());
            let shown = frame.show(&mut place, |ui| {
                ui.set_width(ui.available_width());
                self.detail_block(ui, row, now);
            });
            ui.advance_cursor_after_rect(shown.response.rect);
            if focused {
                shown.response.scroll_to_me(Some(Align::TOP));
            }
            ui.add_space(8.0);
        }
    }

    pub fn open_details(&mut self, id: &str) {
        self.tab = Tab::Details;
        self.details_focus = Some(id.to_string());
    }

    fn clear_details_filters(&mut self) {
        self.details_search.clear();
        self.details_show.clear();
        self.details_by.clear();
    }

    /// The search, and two menus where several can be picked: the states, with how many apps each
    /// has, and the assistants using them. On one line, or the search over the menus when the
    /// window is too narrow for both.
    fn details_filters(&mut self, ui: &mut Ui, listed: &[&Row], overview: &Overview) {
        // The assistants that used an app recently; one picked that no longer has goes from the filter.
        let users: Vec<&model::Assistant> = overview.assistants.iter().filter(|assistant| !assistant.apps.is_empty()).collect();
        self.details_by.retain(|picked| users.iter().any(|assistant| assistant.key() == *picked));
        let picked_users: Vec<&model::Assistant> =
            self.details_by.iter().filter_map(|picked| users.iter().find(|assistant| assistant.key() == *picked).copied()).collect();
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
            name_field(&searching, &tr!("Search apps"));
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
            let at = button.rect.left_bottom() + vec2(0.0, 6.0);
            Popup { id, name: &tr!("State"), button: &button, at, pivot: egui::Align2::LEFT_TOP, width: 230.0, stays: true }.show(ui, |ui| {
                for show in model::Show::EVERY {
                    let count = listed.iter().filter(|row| model::shows(row, overview, &[show], &search, &by)).count();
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
            let at = button.rect.left_bottom() + vec2(0.0, 6.0);
            Popup { id, name: &tr!("Assistants"), button: &button, at, pivot: egui::Align2::LEFT_TOP, width: 250.0, stays: true }.show(ui, |ui| {
                for assistant in &users {
                    let key = assistant.key();
                    let count = listed.iter().filter(|row| model::shows(row, overview, &states, &search, std::slice::from_ref(&key))).count();
                    let chosen = by.contains(&key);
                    if check_item(ui, &assistant.name, th().text, count, chosen, Some(theme::client_color(assistant.client))).clicked() {
                        toggle(&mut this.details_by, key);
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

    fn detail_block(&mut self, ui: &mut Ui, row: &Row, now: &Now) {
        let (app, state) = (&row.app, &row.state);
        // Narrow, the state and the ··· go on the name's line, the settings under it on lines of
        // their own, and each engine's details stack instead of standing in columns.
        let narrow = ui.available_width() < NARROW_DETAILS;
        if narrow {
            self.detail_header_narrow(ui, row, now);
        } else {
            self.detail_header(ui, row, now);
        }
        let Some(status) = &state.status else { return };
        self.engines(ui, app, status, &now.clients, narrow);
    }

    /// An app's name, its state and its ···, and its settings, in the width of a wide window.
    fn detail_header(&mut self, ui: &mut Ui, row: &Row, now: &Now) {
        let (app, state) = (&row.app, &row.state);
        let (title, wait) = (AppTitle::of(row), now.working());
        ui.horizontal(|ui| {
            let (bar, _) = ui.allocate_exact_size(vec2(4.0, 30.0), Sense::hover());
            ui.painter().rect_filled(bar, CornerRadius::same(2), theme::rgb(app.color));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(words(title.name, 15.5, th().strong));
                    if let Some(origin) = title.origin {
                        ui.label(words(origin, SMALL_SIZE, th().caption));
                    }
                    if let Some(tagline) = title.tagline {
                        ui.label(words(tagline, SMALL_SIZE, th().muted));
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let files_width = (ui.available_width() * 0.45).clamp(220.0, 360.0);
                    ui.allocate_ui_with_layout(vec2(files_width, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(files_width);
                        self.files_value(ui, app, state, wait);
                    });
                    if title.port {
                        ui.label(words("·", 12.0, th().caption));
                        ui.label(words(tr!("port"), 12.0, th().caption));
                        self.port_field(ui, app, wait);
                    }
                    if let Some((server, process)) = title.server {
                        ui.label(words("·", 12.0, th().caption));
                        ui.label(words(server, 12.0, th().muted)).on_hover_text(process);
                    }
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.state_and_menu(ui, row, now));
        });
    }

    /// The same in a narrow window: the name with the state and the ··· at the right, what the
    /// app is, then its files, its port and its server, each on a line of its own.
    fn detail_header_narrow(&mut self, ui: &mut Ui, row: &Row, now: &Now) {
        let (app, state) = (&row.app, &row.state);
        let (title, wait) = (AppTitle::of(row), now.working());
        ui.horizontal_top(|ui| {
            let (bar, _) = ui.allocate_exact_size(vec2(4.0, 1.0), Sense::hover());
            ui.add_space(6.0);
            let block = ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (word, _) = state_in_details(row);
                    let turning = now.busy_with(&app.id).is_some();
                    let state_width = if turning { 14.0 } else { galley(ui, &word, 13.0, th().text).size().x } + 10.0 + 34.0;
                    label_up_to(ui, ui.available_width() - state_width - 8.0, words(title.name, 15.5, th().strong));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.state_and_menu(ui, row, now));
                });
                let about = [title.origin, title.tagline].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                if !about.is_empty() {
                    ui.add(egui::Label::new(words(about, SMALL_SIZE, th().muted)).wrap());
                }
                let files_width = ui.available_width().min(420.0);
                ui.allocate_ui_with_layout(vec2(files_width, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_width(files_width);
                    self.files_value(ui, app, state, wait);
                });
                if title.port || title.server.is_some() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if title.port {
                            ui.label(words(tr!("port"), 12.0, th().caption));
                            self.port_field(ui, app, wait);
                        }
                        if let Some((server, process)) = title.server {
                            if title.port {
                                ui.label(words("·", 12.0, th().caption));
                            }
                            ui.add(egui::Label::new(words(server, 12.0, th().muted)).truncate()).on_hover_text(process);
                        }
                    });
                }
            });
            let bar = Rect::from_x_y_ranges(bar.x_range(), block.response.rect.y_range());
            ui.painter().rect_filled(bar, CornerRadius::same(2), theme::rgb(app.color));
        });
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
        let button = |text: String| Flat::new(text, Look::Plain).small();
        if app.profile.library {
            match &state.library {
                Some(library) => {
                    let release = button(tr!("Release"));
                    let room = ui.available_width() - release.size(ui).x - 8.0;
                    label_up_to(ui, room, RichText::new(tr!("Library: {name}", name = file_name(library))).color(th().text)).on_hover_text(library);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!busy, release).on_hover_text(tr!("Close it, so the desktop app can open it")).clicked() {
                            self.send(Job::CloseLibrary(app.id.clone()));
                        }
                    });
                }
                None => {
                    drop(ui.label(RichText::new(tr!("Library: none open")).color(th().muted)).on_hover_text(tr!("The assistant opens the library it needs")))
                }
            }
        } else if let Some(files) = app.files() {
            let change = button(tr!("Change…"));
            let room = ui.available_width() - change.size(ui).x - 8.0;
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
                    let count_width = galley(ui, &count, BODY_SIZE, th().text).size().x + 8.0;
                    label_up_to(ui, room - count_width, RichText::new(first).color(th().text)).on_hover_text(&tip);
                    ui.label(RichText::new(count).color(th().text)).on_hover_text(&tip);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!busy, change).clicked() {
                    self.window = Some(Window::Files(RootEdit {
                        id: app.id.clone(),
                        name: app.name.clone(),
                        any: files.any(),
                        several: app.profile.multi_root,
                        single_save: app.profile.single_write_root,
                        every_drive: app.profile.root_required,
                        save: files.save.clone().unwrap_or_else(paths::home_drive),
                        folders: files.folders,
                        running: state.is_on(),
                    }));
                }
            });
        } else {
            none(ui);
        }
    }

    /// The port, in a field: typed, then taken on Enter or when the field is left.
    fn port_field(&mut self, ui: &mut Ui, app: &App, busy: bool) {
        let typed = self.ports.get(&app.id).cloned();
        let half_typed = typed.is_some();
        let mut text = typed.unwrap_or_else(|| app.port.to_string());
        let field = ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut text)
                .font(FontId::monospace(BODY_SIZE))
                .text_color(th().strong)
                .margin(Margin::symmetric(9, 5))
                .desired_width(45.0)
                .char_limit(5),
        );
        name_field(&field, &tr!("Port of {name}", name = app.name));
        // A field that waits loses the focus, which isn't leaving it: what is typed so far stays, to
        // go on with afterwards.
        if busy {
            return;
        }
        text.retain(|c| c.is_ascii_digit());
        if field.lost_focus() {
            self.ports.remove(&app.id);
            let cancelled = ui.input(|input| input.key_pressed(egui::Key::Escape));
            match text.parse::<u16>() {
                _ if cancelled || text.is_empty() => {}
                Ok(port) if port != app.port => self.send(Job::SetPort(app.id.clone(), port)),
                Ok(_) => {}
                // Only digits: there are too many.
                Err(_) => {
                    lock(&self.shared).say(Note::plain(tr!("Ports go up to 65535."), tr!("{name} stays on port {port}.", name = app.name, port = app.port)))
                }
            }
        } else if field.has_focus() {
            self.ports.insert(app.id.clone(), text);
        } else if half_typed && ui.memory(|memory| memory.focused().is_none()) {
            field.request_focus();
        } else {
            self.ports.remove(&app.id);
        }
    }

    /// The state in a word, or a turning arc while something is under way, and the ··· at the right.
    fn state_and_menu(&mut self, ui: &mut Ui, row: &Row, now: &Now) {
        ui.spacing_mut().item_spacing.x = 10.0;
        self.app_menu(ui, row, now.working());
        if now.busy_with(&row.app.id).is_some() {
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
    fn engines(&mut self, ui: &mut Ui, app: &App, status: &crafthub::control::Status, clients: &[ClientRow], narrow: bool) {
        // What runs: the shared engine (or the window), each private one.
        let label = if app.live.is_some() { tr!("In the window") } else { tr!("Shared") };
        let (word, color) = engine_state(&status.engine.state, status.chats.iter().any(model::working_now));
        let mut engines = vec![Engine {
            label,
            word,
            color,
            chats: chat_groups(&status.chats, status.engine.quiet_stop, clients),
            pid: status.engine.pid,
            started: status.engine.started_at,
            memory: status.engine.memory,
            programs: status.engine.programs.clone(),
        }];
        for workspace in &status.workspaces {
            let (word, color) = engine_state(&workspace.state, workspace.chats.iter().any(model::working_now));
            engines.push(Engine {
                label: tr!("Private {name}", name = workspace.name),
                word,
                color,
                chats: chat_groups(&workspace.chats, status.engine.quiet_stop, clients),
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
    fn app_menu(&mut self, ui: &mut Ui, row: &Row, wait: bool) {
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
        let at = more.rect.right_bottom() + vec2(0.0, 4.0);
        Popup { id, name: &app.name, button: &more, at, pivot: egui::Align2::RIGHT_TOP, width: 228.0, stays: false }.show(ui, |ui| {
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
