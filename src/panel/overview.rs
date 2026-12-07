//! The main window: the jade band, and under it the Overview (who is using what) or the Details
//! (what runs for each app, with every action for it).

use super::model::{self, Card, CardState, Overview, Problem};
use super::*;
use eframe::egui::epaint::CubicBezierShape;

/// The two tabs under the band.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Details,
}

/// How much room there is: the map needs some, below it the apps are a list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Room {
    Wide,
    Normal,
    Narrow,
    Small,
}

impl Room {
    fn of(width: f32) -> Room {
        match width {
            w if w >= 1150.0 => Room::Wide,
            w if w >= 850.0 => Room::Normal,
            w if w >= 560.0 => Room::Narrow,
            _ => Room::Small,
        }
    }
}

const CARD_HEIGHT: f32 = 60.0;
const CARD_GAP: f32 = 8.0;
const ASSISTANT_HEIGHT: f32 = 62.0;
const HUB_SIZE: f32 = 60.0;
/// How long the note after an action stays, when it isn't about a problem.
const NOTE_SECS: u64 = 8;

/// Text in the panel's one font, sized.
fn words(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).size(size).color(color)
}

fn galley(ui: &Ui, text: &str, size: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(size), color)
}

/// Draws `text` at `at` (its left, vertically centred there), cut short to `width` with an ellipsis.
fn paint_text(ui: &Ui, at: Pos2, text: &str, size: f32, color: Color32, width: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let laid = ui.fonts(|fonts| fonts.layout_job(job));
    let rect = Rect::from_min_size(pos2(at.x, at.y - laid.size().y / 2.0), laid.size());
    ui.painter().galley(rect.min, laid, color);
    rect
}

/// A small arc that turns: something under way.
fn paint_turning(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    let time = ui.input(|input| input.time);
    let start = (time * 4.0) as f32;
    let points: Vec<Pos2> = (0..=24)
        .map(|i| {
            let angle = start + i as f32 / 24.0 * std::f32::consts::PI * 1.5;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(2.0_f32, color)));
    ui.ctx().request_repaint_after(Duration::from_millis(50));
}

/// The minutes of the last hour, two to a bar, as small bars in the app's colour.
fn paint_activity(ui: &Ui, rect: Rect, minutes: &[u32], color: Color32) {
    let painter = ui.painter();
    let bars: Vec<u32> = minutes.chunks(2).map(|pair| pair.iter().sum()).collect();
    let n = bars.len().max(1) as f32;
    let top = bars.iter().copied().max().unwrap_or(0).max(1) as f32;
    let step = rect.width() / n;
    for (i, count) in bars.iter().enumerate() {
        let x = rect.left() + i as f32 * step;
        let height = if *count == 0 { 1.0 } else { (*count as f32 / top * rect.height()).max(2.0) };
        let bar = Rect::from_min_max(pos2(x, rect.bottom() - height), pos2(x + (step - 1.5).max(1.0), rect.bottom()));
        painter.rect_filled(bar, CornerRadius::same(1), if *count == 0 { th().empty } else { color.gamma_multiply(0.9) });
    }
}

/// A widget at a place of its own, leaving where the rest goes as it is.
fn put_in(ui: &mut Ui, at: Rect, widget: impl egui::Widget, enabled: bool) -> egui::Response {
    let mut place = ui.new_child(UiBuilder::new().max_rect(at));
    let response = place.add_enabled(enabled, widget);
    if !enabled {
        // A button that waits keeps its click from the card under it.
        ui.interact(at, response.id.with("waits"), Sense::click());
    }
    response
}

/// ⋯, as three dots.
fn paint_more(painter: &egui::Painter, center: Pos2, color: Color32) {
    for dx in [-5.0, 0.0, 5.0] {
        painter.circle_filled(center + vec2(dx, 0.0), 1.6, color);
    }
}

/// A heading in small capitals.
fn paint_caption(ui: &Ui, at: Pos2, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat { font_id: FontId::proportional(CAPTION_SIZE), color: th().caption, extra_letter_spacing: 1.2, ..Default::default() },
    );
    let laid = ui.fonts(|fonts| fonts.layout_job(job));
    ui.painter().galley(at, laid, th().caption);
}

impl Panel {
    // ------------------------------------------------------------ the band

    /// The jade band: the hub's name, the tabs and the menu, then what is happening in words and
    /// in numbers.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn band(
        &mut self,
        ui: &mut Ui,
        overview: &Overview,
        loaded: bool,
        present: bool,
        new_apps: usize,
        busy: Option<&Busy>,
        client_rows: &[ClientRow],
    ) {
        let small = ui.available_width() < 600.0;
        let working = busy.is_some();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if let Some(icon) = &self.icon {
                ui.add(egui::Image::new((icon.id(), vec2(30.0, 30.0))).corner_radius(7));
            }
            ui.label(words("Craft MCP Hub", 14.5, theme::INK));
            let tabs = loaded && present;
            if tabs && !small {
                ui.add_space(6.0);
                self.tabs(ui);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.hub_menu(ui, new_apps, loaded, working));
        });
        ui.add_space(16.0);
        let headline = if !loaded {
            tr!("Looking for the ArtCraft apps on this computer…")
        } else if !present {
            tr!("No ArtCraft apps on this computer yet")
        } else if self.first_run {
            tr!("Found {apps} on this computer", apps = apps(new_apps))
        } else {
            model::headline(overview)
        };
        let figures = loaded && present && !self.first_run;
        let stacked = ui.available_width() < 760.0;
        let hero = |panel: &mut Panel, ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add(egui::Label::new(words(headline.clone(), if small { 23.0 } else { 28.0 }, theme::INK)).wrap());
                if let Some(busy) = busy {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_turning(ui, rect.center(), 6.0, theme::INK);
                        ui.label(words(busy.text.clone(), 13.5, theme::INK));
                        if let Some((step, of)) = busy.step {
                            ui.label(words(tr!("{step} of {total}", step = step, total = of), 13.5, theme::BAND_TEXT));
                        }
                    });
                } else if !loaded {
                } else if !present {
                    ui.add(
                        egui::Label::new(words(
                            tr!("Install one with the ArtCraft launcher: it shows up here by itself, ready to set up."),
                            13.5,
                            theme::BAND_TEXT,
                        ))
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        if ui.add(Flat::new(tr!("Get the ArtCraft launcher"), Look::Ink)).on_hover_text(LAUNCHER_URL).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(LAUNCHER_URL));
                        }
                        if ui.add_enabled(!working, Flat::new(tr!("Look again"), Look::OnBand)).clicked() {
                            panel.send(Job::LookAgain);
                        }
                        let elsewhere = ui.add_enabled(!working, Flat::new(tr!("Look in a folder…"), Look::OnBand));
                        if elsewhere.on_hover_text(tr!("For portable apps, or apps installed somewhere else")).clicked() {
                            panel.open_app_folders();
                        }
                    });
                } else if panel.first_run {
                    ui.add(egui::Label::new(words(tr!("Set them all up in one go, or add them one by one below."), 13.5, theme::BAND_TEXT)).wrap());
                    ui.add_space(4.0);
                    let set_up = Flat::new(tr!("Set up everything"), Look::Ink);
                    if ui.add_enabled(!working, set_up).on_hover_text(tr!("Add and turn on every app found")).clicked() {
                        panel.send(Job::SetUpNew);
                    }
                } else {
                    ui.add(egui::Label::new(words(model::in_words(overview), 13.5, theme::BAND_TEXT)).wrap());
                }
            });
        };
        if figures && !stacked {
            let full = ui.available_rect_before_wrap();
            let numbers = 300.0;
            let left = Rect::from_min_max(full.min, pos2(full.right() - numbers - 24.0, full.bottom()));
            let mut words_side = ui.new_child(UiBuilder::new().max_rect(left).layout(Layout::top_down(Align::Min)));
            hero(self, &mut words_side);
            let height = words_side.min_rect().height().max(52.0);
            let right = Rect::from_min_max(pos2(full.right() - numbers, full.top()), pos2(full.right(), full.top() + height));
            let mut numbers_side = ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)));
            figures_row(&mut numbers_side, overview, small, true);
            ui.allocate_rect(Rect::from_min_size(full.min, vec2(full.width(), height)), Sense::hover());
        } else {
            hero(self, ui);
            if figures {
                ui.add_space(14.0);
                figures_row(ui, overview, small, false);
            }
        }
        if small && loaded && present {
            ui.add_space(12.0);
            self.tabs(ui);
        }
        let _ = client_rows;
    }

    /// Overview | Details: the same size and place either way; the open one is ivory.
    fn tabs(&mut self, ui: &mut Ui) {
        egui::Frame::new().fill(theme::BAND_SOFT).corner_radius(10).inner_margin(Margin::same(2)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (tab, label) in [(Tab::Overview, tr!("Overview")), (Tab::Details, tr!("Details"))] {
                    let (rect, response) = ui.allocate_exact_size(vec2(92.0, 30.0), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, self.tab == tab, &label));
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if self.tab == tab {
                        theme::IVORY
                    } else if response.hovered() {
                        theme::BAND_SOFT_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, &label, FontId::proportional(13.5), theme::INK);
                    if response.clicked() {
                        self.tab = tab;
                    }
                }
            });
        });
    }

    /// The hub's own ⋯: what acts on every app, a custom app, the language and theme, uninstalling.
    fn hub_menu(&mut self, ui: &mut Ui, new_apps: usize, loaded: bool, working: bool) {
        let id = egui::Id::new("hub menu");
        let open = ui.memory(|memory| memory.is_popup_open(id));
        let (rect, button) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
        let fill = if open {
            theme::IVORY
        } else if button.hovered() {
            theme::BAND_SOFT_HOVER
        } else {
            theme::BAND_SOFT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
        paint_more(ui.painter(), rect.center(), theme::INK);
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("More")));
        let button = button.on_hover_text(tr!("More")).on_hover_cursor(egui::CursorIcon::PointingHand);
        if button.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(id));
        }
        let rows = lock(&self.shared).rows.clone();
        let (any_added, any_on) = (rows.iter().any(|row| row.app.configured && row.app.installed()), rows.iter().any(|row| row.state.is_on()));
        popup(ui, id, &button, button.rect.right_bottom() + vec2(0.0, 6.0), egui::Align2::RIGHT_TOP, 290.0, |ui| {
            if new_apps > 0 && menu_item(ui, &tr!("Set up new apps ({n})", n = new_apps), th().text, None, !working).clicked() {
                self.send(Job::SetUpNew);
            }
            if menu_item(ui, &tr!("Turn all on"), th().text, None, !working && any_added).clicked() {
                self.send(Job::AllOn);
            }
            if menu_item(ui, &tr!("Turn all off"), th().text, None, !working && any_on).clicked() {
                self.send(Job::AllOff);
            }
            let note = tr!("a full round trip through every app that is on");
            if menu_item(ui, &tr!("Check all"), th().text, Some(&note), !working && any_on).clicked() {
                self.send(Job::CheckAll);
            }
            ui.separator();
            let note = tr!("a fork or your own build");
            if menu_item(ui, &tr!("Add a custom app…"), th().text, Some(&note), !working && loaded).clicked() {
                self.custom = Some(CustomForm::default());
            }
            let note = tr!("for portable apps, or apps installed somewhere else");
            if menu_item(ui, &tr!("Where to look for apps…"), th().text, Some(&note), !working && loaded).clicked() {
                self.open_app_folders();
            }
            ui.separator();
            menu_heading(ui, &tr!("LANGUAGE"));
            let current = lang::current();
            for language in self.languages.clone() {
                let chosen = language.code == current;
                let color = if chosen { th().jade_text } else { th().text };
                if menu_item(ui, &language.name, color, None, true).clicked() && !chosen {
                    lang::choose(&language.code);
                    self.send(Job::SetLanguage(language.code.clone()));
                }
            }
            let folder = lang::folder();
            let note = tr!("put its file in {folder}", folder = home_as_tilde(&folder));
            if menu_item(ui, &tr!("Another language…"), th().text, Some(&note), true).clicked() {
                let _ = std::fs::create_dir_all(&folder);
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("file:///{}", folder.display())));
            }
            ui.separator();
            menu_heading(ui, &tr!("THEME"));
            let chosen = self.theme.clone();
            for (value, label) in [(None, tr!("As the system")), (Some("light"), tr!("Light")), (Some("dark"), tr!("Dark"))] {
                let is = chosen.as_deref() == value;
                let color = if is { th().jade_text } else { th().text };
                if menu_item(ui, &label, color, None, true).clicked() && !is {
                    self.theme = value.map(str::to_string);
                    ui.ctx().set_theme(theme::preference(value));
                    self.send(Job::SetTheme(self.theme.clone()));
                }
            }
            ui.separator();
            let note = tr!("shows what it will do and asks first");
            if menu_item(ui, &tr!("Uninstall…"), th().red_text, Some(&note), !working).clicked() {
                self.uninstall = Some((uninstall::summary(), uninstall::plan()));
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(words(tr!("Unofficial: not made by ArtCraft · version {version}", version = crafthub::VERSION), 11.0, th().caption));
            });
            ui.add_space(4.0);
        });
    }

    // ------------------------------------------------------------ the overview

    #[allow(clippy::too_many_arguments)]
    pub(super) fn overview_tab(
        &mut self,
        ui: &mut Ui,
        overview: &Overview,
        loaded: bool,
        present: bool,
        busy: Option<&Busy>,
        checks: &HashMap<String, CheckResult>,
        newer: Option<&Newer>,
        client_rows: &[ClientRow],
    ) {
        if !loaded {
            in_the_middle(ui, 90.0, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                paint_turning(ui, rect.center(), 16.0, th().jade);
                ui.add_space(12.0);
                ui.label(words(tr!("This takes a moment."), 13.5, th().muted));
            });
            return;
        }
        let room = Room::of(ui.available_width());
        if let Some(newer) = newer {
            self.update_notice(ui, newer);
            ui.add_space(12.0);
        }
        if !present {
            ui.label(words(tr!("Using a fork or your own build? Add it with ··· › Add a custom app."), 13.0, th().muted));
        } else if self.first_run {
            ui.label(caption(&tr!("YOUR AI ASSISTANTS")));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                for client in client_rows.iter().filter(|c| c.enabled || c.found) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        dot(ui, theme::client_color(Some(client.id)), false);
                        ui.label(words(client.name, 14.0, th().text));
                    });
                }
            });
        } else if room == Room::Small {
            ui.label(caption(&tr!("APPS IN USE")));
            ui.add_space(2.0);
            self.legend(ui, overview, busy.is_some());
            for card in &overview.in_use {
                let width = ui.available_width();
                self.app_card(ui, card, width, room, busy, checks);
                ui.add_space(CARD_GAP);
            }
            if overview.in_use.is_empty() {
                ui.label(words(tr!("No chat is working in an app right now."), 13.0, th().muted));
            }
        } else {
            self.map(ui, overview, room, busy, checks);
        }
        // The apps not in use, by what they wait for, each group in alphabetical order: only the
        // ready ones start when a chat needs them.
        let columns = if room == Room::Small { 1 } else { 3 };
        for (heading, cards) in model::waiting_groups(overview, self.first_run) {
            ui.add_space(18.0);
            ui.label(caption(&heading));
            ui.add_space(4.0);
            let width = ((ui.available_width() - (columns - 1) as f32 * 12.0) / columns as f32).floor();
            for line in cards.chunks(columns) {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
                for (i, card) in line.iter().enumerate() {
                    let place = Rect::from_min_size(pos2(row.left() + i as f32 * (width + 12.0), row.top()), vec2(width, 56.0));
                    let mut cell = ui.new_child(UiBuilder::new().max_rect(place));
                    self.waiting_card(&mut cell, card, width, busy);
                }
                ui.add_space(10.0);
            }
        }
        if !overview.not_installed.is_empty() {
            ui.add_space(14.0);
            self.not_installed(ui, overview, busy.is_some());
        }
    }

    /// Who is using what: the assistants, the hub, the apps in use, one line per chat.
    fn map(&mut self, ui: &mut Ui, overview: &Overview, room: Room, busy: Option<&Busy>, checks: &HashMap<String, CheckResult>) {
        let width = ui.available_width();
        let (assistant_width, app_width) = match room {
            Room::Wide => (236.0, (width * 0.45).min(620.0)),
            Room::Normal => (196.0, (width * 0.46).min(470.0)),
            _ => (156.0, (width * 0.47).max(300.0)),
        };
        // The headings over the two sides.
        let (heads, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
        paint_caption(ui, heads.left_top(), &tr!("ASSISTANTS"));
        paint_caption(ui, pos2(heads.right() - app_width, heads.top()), &tr!("APPS IN USE"));
        ui.add_space(6.0);

        let cards = &overview.in_use;
        let shown: Vec<&model::Assistant> = overview.assistants.iter().collect();
        let assistant_gap = if shown.len() > 4 { 10.0 } else { 18.0 };
        let assistants_height = shown.len() as f32 * ASSISTANT_HEIGHT + shown.len().saturating_sub(1) as f32 * assistant_gap + 40.0;
        let apps_height = cards.len() as f32 * CARD_HEIGHT + cards.len().saturating_sub(1) as f32 * CARD_GAP;
        let height = apps_height.max(assistants_height).max(3.0 * ASSISTANT_HEIGHT + 2.0 * 18.0 + 40.0);
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let app_x = area.right() - app_width;
        let hub_center = pos2(area.left() + assistant_width + (app_x - area.left() - assistant_width) / 2.0, area.top() + height / 2.0);
        let assistants_top = area.top() + (height - (assistants_height - 40.0)) / 2.0 - 14.0;
        let apps_top = area.top() + (height - apps_height) / 2.0;
        let assistant_rect = |i: usize| {
            Rect::from_min_size(pos2(area.left(), assistants_top + i as f32 * (ASSISTANT_HEIGHT + assistant_gap)), vec2(assistant_width, ASSISTANT_HEIGHT))
        };
        let card_rect = |i: usize| Rect::from_min_size(pos2(app_x, apps_top + i as f32 * (CARD_HEIGHT + CARD_GAP)), vec2(app_width, CARD_HEIGHT));
        let key = |client: Option<&str>, name: &str| client.map_or_else(|| name.to_string(), str::to_string);

        // One line per chat, from its assistant into the hub and out to its app. Thick while it
        // works, thin when idle, dashed when the app failed; the assistant under the pointer's
        // stand out.
        let focus = self.focus.clone();
        let strands: Vec<(usize, usize, &model::Chat)> = cards
            .iter()
            .enumerate()
            .flat_map(|(c, card)| card.chats.iter().map(move |chat| (c, chat)))
            .filter_map(|(c, chat)| shown.iter().position(|a| key(a.client, &a.name) == key(chat.client, &chat.name)).map(|a| (a, c, chat)))
            .collect();
        let total = strands.len();
        // How far apart lines run where they meet: closer when there are many, so they stay on
        // the card they leave or reach, and behind the hub.
        let spread = |count: usize, room: f32, most: f32| if count > 1 { (room / (count - 1) as f32).min(most) } else { 0.0 };
        let at_hub = spread(total, HUB_SIZE - 20.0, 3.5);
        for (k, (a, c, chat)) in strands.iter().enumerate() {
            let mine: Vec<_> = strands.iter().filter(|(other, _, _)| other == a).collect();
            let i = mine.iter().position(|(_, oc, och)| oc == c && std::ptr::eq(*och, *chat)).unwrap_or(0);
            let from = assistant_rect(*a);
            let start = pos2(from.right(), from.center().y + (i as f32 - (mine.len() as f32 - 1.0) / 2.0) * spread(mine.len(), ASSISTANT_HEIGHT - 24.0, 7.0));
            let card = &cards[*c];
            let j = card.chats.iter().position(|other| std::ptr::eq(other, *chat)).unwrap_or(0);
            let to = card_rect(*c);
            let end = pos2(to.left(), to.center().y + (j as f32 - (card.chats.len() as f32 - 1.0) / 2.0) * spread(card.chats.len(), CARD_HEIGHT - 24.0, 7.0));
            let hub_y = hub_center.y + (k as f32 - (total as f32 - 1.0) / 2.0) * at_hub;
            let (h1, h2) = (hub_center.x - HUB_SIZE / 2.0 + 6.0, hub_center.x + HUB_SIZE / 2.0 - 6.0);
            let (b1, b2) = ((h1 - start.x) * 0.55, (end.x - h2) * 0.55);
            let color = theme::client_color(chat.client);
            let failed = card.state == CardState::Failed;
            let (weight, alpha): (f32, f32) = if failed {
                (1.6, 0.8)
            } else if chat.working {
                (3.0, 0.95)
            } else {
                (1.6, 0.5)
            };
            let dimmed = focus.as_ref().is_some_and(|focus| *focus != key(chat.client, &chat.name));
            let stroke = Stroke::new(weight, color.gamma_multiply(if dimmed { 0.12 } else { alpha }));
            for (p0, p1, p2, p3) in [
                (start, pos2(start.x + b1, start.y), pos2(h1 - b1, hub_y), pos2(h1, hub_y)),
                (pos2(h2, hub_y), pos2(h2 + b2, hub_y), pos2(end.x - b2, end.y), end),
            ] {
                let curve = CubicBezierShape::from_points_stroke([p0, p1, p2, p3], false, Color32::TRANSPARENT, stroke);
                if failed {
                    let points = curve.flatten(Some(0.4));
                    ui.painter().extend(egui::Shape::dashed_line(&points, stroke, 5.0, 5.0));
                } else {
                    ui.painter().add(curve);
                }
            }
            ui.painter().line_segment([pos2(h1, hub_y), pos2(h2, hub_y)], stroke);
        }

        // The hub in the middle: the octopus.
        let hub = Rect::from_center_size(hub_center, vec2(HUB_SIZE, HUB_SIZE));
        ui.painter().rect_filled(hub.expand(5.0), CornerRadius::same(21), th().window);
        if let Some(icon) = &self.icon {
            egui::Image::new((icon.id(), hub.size())).corner_radius(16).paint_at(ui, hub);
        }

        // The assistants: under the pointer, its lines stand out; clicked, its menu.
        let mut hovered = None;
        for (i, assistant) in shown.iter().enumerate() {
            let rect = assistant_rect(i);
            let id = egui::Id::new(("assistant", key(assistant.client, &assistant.name)));
            let response = ui.interact(rect, id, Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &assistant.name));
            let dim = focus.as_ref().is_some_and(|focus| *focus != key(assistant.client, &assistant.name));
            let fill = if response.hovered() || ui.memory(|m| m.is_popup_open(id.with("menu"))) { th().popup } else { th().surface };
            ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
            let alpha = if dim { 0.45 } else { 1.0 };
            ui.painter().circle_filled(pos2(rect.left() + 21.0, rect.center().y), 7.0, theme::client_color(assistant.client).gamma_multiply(alpha));
            let text_x = rect.left() + 39.0;
            let room_for_text = rect.width() - 50.0;
            paint_text(
                ui,
                pos2(text_x, rect.center().y - 8.0),
                &assistant.name,
                if room == Room::Narrow { 14.0 } else { 15.0 },
                th().strong.gamma_multiply(alpha),
                room_for_text,
            );
            paint_text(ui, pos2(text_x, rect.center().y + 10.0), &model::assistant_words(assistant), 12.0, th().muted.gamma_multiply(alpha), room_for_text);
            if response.hovered() {
                hovered = Some(key(assistant.client, &assistant.name));
            }
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            self.assistant_menu(ui, assistant, &response, response.rect.right_top() + vec2(8.0, 0.0), busy.is_some());
        }
        if ui.rect_contains_pointer(area) || hovered.is_some() {
            self.focus = hovered;
        } else {
            self.focus = None;
        }
        // + Add an assistant, under them.
        let last = assistant_rect(shown.len().saturating_sub(1));
        let add_rect = Rect::from_min_size(pos2(area.left() + 6.0, if shown.is_empty() { area.top() + 10.0 } else { last.bottom() + 10.0 }), vec2(150.0, 24.0));
        // In an area of its own: placing it in the map's would move the map's end back up.
        let mut place = ui.new_child(UiBuilder::new().max_rect(add_rect));
        let add = place.add(add_assistant_link()).on_hover_cursor(egui::CursorIcon::PointingHand);
        add.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, tr!("+ Add an assistant")));
        self.add_assistant_menu(&mut place, &add, busy.is_some());

        // The apps in use.
        for (i, card) in cards.iter().enumerate() {
            let rect = card_rect(i);
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            self.app_card(&mut child, card, rect.width(), room, busy, checks);
        }
        if cards.is_empty() {
            let rect = Rect::from_min_size(pos2(app_x, area.top() + 20.0), vec2(app_width, height - 40.0));
            ui.painter().rect_filled(rect, CornerRadius::same(12), th().surface.gamma_multiply(0.8));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr!("No chat is working in an app right now."),
                FontId::proportional(13.5),
                th().muted,
            );
        }
    }

    /// An assistant's menu, opened from it on the map or in the list: the apps it works in, and
    /// taking the apps out of it.
    fn assistant_menu(&mut self, ui: &mut Ui, assistant: &model::Assistant, button: &egui::Response, at: Pos2, busy: bool) {
        let id = egui::Id::new(("assistant", model::assistant_key(assistant.client, &assistant.name))).with("menu");
        if button.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(id));
        }
        let in_apps = and_list(&assistant.apps.iter().map(String::as_str).collect::<Vec<_>>());
        let client = assistant.client;
        let name = assistant.name.clone();
        popup(ui, id, button, at, egui::Align2::LEFT_TOP, 300.0, |ui| {
            menu_heading(ui, &name.to_uppercase());
            let said = if in_apps.is_empty() { tr!("Not working in an app now.") } else { tr!("Working in {apps}.", apps = in_apps) };
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.add(egui::Label::new(words(said, 12.5, th().muted)).wrap());
            });
            ui.add_space(4.0);
            if let Some(id) = client {
                ui.separator();
                let note = tr!("its chats lose them; nothing else changes");
                if menu_item(ui, &tr!("Take the apps out of {client}", client = name), th().red_text, Some(&note), !busy).clicked() {
                    self.send(Job::SetClient(id, false));
                }
            }
        });
    }

    /// The assistants' colours, for the list in a narrow window; a click on one opens its menu.
    fn legend(&mut self, ui: &mut Ui, overview: &Overview, busy: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
            // Each one sized before it is placed, so the line can move it whole to the next row.
            for assistant in &overview.assistants {
                let width = 10.0 + 6.0 + galley(ui, &assistant.name, 13.0, th().text).size().x;
                let (rect, response) = ui.allocate_exact_size(vec2(width, 18.0), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &assistant.name));
                let color = if response.hovered() { th().strong } else { th().text };
                ui.painter().circle_filled(pos2(rect.left() + 5.0, rect.center().y), 4.5, theme::client_color(assistant.client));
                paint_text(ui, pos2(rect.left() + 16.0, rect.center().y), &assistant.name, 13.0, color, width - 15.0);
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                self.assistant_menu(ui, assistant, &response, response.rect.left_bottom() + vec2(0.0, 6.0), busy);
            }
            // Whole, on the next line when it doesn't fit after the last assistant.
            let add = ui.add(add_assistant_link()).on_hover_cursor(egui::CursorIcon::PointingHand);
            add.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, tr!("+ Add an assistant")));
            self.add_assistant_menu(ui, &add, busy);
        });
        ui.add_space(6.0);
    }

    /// The other AI clients the hub knows, those on this computer first, and the way to one it
    /// doesn't.
    fn add_assistant_menu(&mut self, ui: &mut Ui, button: &egui::Response, busy: bool) {
        let id = egui::Id::new("add an assistant");
        if button.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(id));
        }
        let clients = lock(&self.shared).clients.clone();
        let (found, missing): (Vec<&ClientRow>, Vec<&ClientRow>) = clients.iter().filter(|c| !c.enabled).partition(|c| c.found);
        popup(ui, id, button, button.rect.right_top() + vec2(10.0, -4.0), egui::Align2::LEFT_BOTTOM, 320.0, |ui| {
            for (heading, list) in [(tr!("ON THIS COMPUTER"), &found), (tr!("NOT FOUND ON THIS COMPUTER"), &missing)] {
                if list.is_empty() {
                    continue;
                }
                menu_heading(ui, &heading);
                for client in list {
                    let hover = if client.needs_restart {
                        tr!("Register the apps that are on with {client} (restart it afterwards)", client = client.name)
                    } else {
                        tr!("Register the apps that are on with {client}", client = client.name)
                    };
                    if menu_item(ui, client.name, th().text, Some(&client.file), !busy).on_hover_text(hover).clicked() {
                        self.send(Job::SetClient(client.id, true));
                    }
                }
                ui.separator();
            }
            let note = tr!("copies what to ask it, so it sets itself up");
            if menu_item(ui, &tr!("Another assistant…"), th().text, Some(&note), true).clicked() {
                ui.ctx().copy_text(tr!("Run `crafthub guide` and set Craft MCP Hub up for yourself."));
                lock(&self.shared).note = Some(Note::done(
                    tr!("Copied what to ask your AI."),
                    tr!("Paste it into a session of the AI client you want: it reads the hub's guide and sets itself up."),
                ));
            }
        });
    }

    /// An app in use: its state and activity, or what is wrong with its one fix. A click on it
    /// opens its details.
    fn app_card(&mut self, ui: &mut Ui, card: &Card, width: f32, room: Room, busy: Option<&Busy>, checks: &HashMap<String, CheckResult>) {
        let (rect, response) = ui.allocate_exact_size(vec2(width, CARD_HEIGHT), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &card.name));
        let fill = match card.problem {
            Some(Problem::Missing(_) | Problem::Older | Problem::Uninstalled(_)) => th().tile_amber,
            Some(_) => th().tile_red,
            None => th().surface,
        };
        ui.painter().rect_filled(rect, CornerRadius::same(12), if response.hovered() { th().popup } else { fill });
        let bar = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(4.0, 30.0));
        ui.painter().rect_filled(bar, CornerRadius::same(2), card.color);
        let text_x = rect.left() + 30.0;
        let working_on = busy.filter(|b| b.app.as_deref() == Some(card.id.as_str()));
        // Its fix, or the library's Release, or the activity graph, at the right.
        let mut right = rect.right() - 14.0;
        if working_on.is_none() {
            let fix = match &card.problem {
                Some(problem) => Some((model::fix_words(problem), Look::Primary)),
                None => card.library.as_ref().map(|_| (tr!("Release"), Look::Plain)),
            };
            if let Some((label, look)) = fix {
                let button = Flat::new(label, look);
                let size = vec2(ui.painter().layout_no_wrap(button.text.clone(), FontId::proportional(BODY_SIZE), th().text).size().x + 24.0, 30.0);
                let at = Rect::from_min_size(pos2(right - size.x, rect.center().y - 15.0), size);
                if put_in(ui, at, button, true).clicked() {
                    self.fix(card);
                }
                right = at.left() - 10.0;
            } else if !card.activity.is_empty() {
                let graph_width = if room == Room::Wide { 120.0 } else { 96.0 };
                let graph = Rect::from_min_size(pos2(right - graph_width, rect.center().y - 13.0), vec2(graph_width, 26.0));
                paint_activity(ui, graph, &card.activity, card.color);
                ui.interact(graph, ui.id().with(("activity", &card.id)), Sense::hover())
                    .on_hover_text(tr!("Requests to {app}, minute by minute, in the last hour", app = card.name));
                right = graph.left() - 10.0;
            }
        }
        let room_for_text = right - text_x;
        paint_text(ui, pos2(text_x, rect.center().y - 9.0), &card.name, 15.5, th().strong, room_for_text);
        let line_y = rect.center().y + 10.0;
        let mut x = text_x;
        if let Some(busy) = working_on {
            paint_turning(ui, pos2(x + 6.0, line_y), 5.0, th().on);
            paint_text(ui, pos2(x + 17.0, line_y), &busy.doing, 12.5, th().muted, room_for_text - 17.0);
        } else if let Some(problem) = &card.problem {
            let color = if matches!(problem, Problem::Missing(_) | Problem::Older | Problem::Uninstalled(_)) { th().amber_text } else { th().red_text };
            let said = paint_text(ui, pos2(x, line_y), &model::card_problem_words(card).unwrap_or_default(), 12.5, color, room_for_text);
            if let Problem::Failed(why) = problem {
                if !why.is_empty() {
                    ui.interact(said, ui.id().with(("why", &card.id)), Sense::hover()).on_hover_text(why);
                }
            }
            x = said.right();
        } else if let Some(check) = checks.get(&card.id) {
            let color = if check.ok { th().jade_text } else { th().red_text };
            let mark = if check.ok { "✓" } else { "×" };
            let said = paint_text(ui, pos2(x, line_y), &format!("{mark} {}", check.short), 12.5, color, room_for_text);
            ui.interact(said, ui.id().with(("check", &card.id)), Sense::hover()).on_hover_text(&check.text);
            x = said.right();
        } else {
            let color = match card.state {
                CardState::Working => th().jade_text,
                CardState::Failed => th().red_text,
                _ => th().muted,
            };
            let mut said = model::state_word(card.state);
            if let Some(library) = &card.library {
                let name = std::path::Path::new(library).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| library.clone());
                said = tr!("Library: {name}", name = name) + " · " + &said.to_lowercase();
            }
            x = paint_text(ui, pos2(x, line_y), &said, 12.5, color, room_for_text).right();
        }
        // In a narrow window, who is using it: a dot per chat.
        if room == Room::Small {
            let mut dot_x = x + 10.0;
            for chat in &card.chats {
                ui.painter().circle_filled(pos2(dot_x, line_y), 4.5, theme::client_color(chat.client));
                dot_x += 12.0;
            }
        }
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            self.open_details(&card.id);
        }
    }

    /// An app that isn't in use: its state, and its one button when it needs one.
    fn waiting_card(&mut self, ui: &mut Ui, card: &Card, width: f32, busy: Option<&Busy>) {
        let (rect, response) = ui.allocate_exact_size(vec2(width, 56.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &card.name));
        ui.painter().rect_filled(rect, CornerRadius::same(12), if response.hovered() { th().popup } else { th().surface });
        let bar = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(4.0, 26.0));
        ui.painter().rect_filled(bar, CornerRadius::same(2), card.color.gamma_multiply(0.8));
        let working_on = busy.filter(|b| b.app.as_deref() == Some(card.id.as_str()));
        let action = match card.state {
            CardState::New => Some((tr!("Add"), if self.first_run { Look::Outline } else { Look::Primary }, Job::Add(card.id.clone()))),
            CardState::Off | CardState::Elsewhere => Some((tr!("Turn on"), Look::Outline, Job::TurnOn(card.id.clone()))),
            // A ready app can be turned off at once; a plain button, as it isn't something to do.
            CardState::Ready | CardState::Starting => Some((tr!("Turn off"), Look::Plain, Job::TurnOff(card.id.clone()))),
            _ => None,
        };
        let mut right = rect.right() - 12.0;
        if let (Some((label, look, job)), None) = (action, working_on) {
            let button = Flat::new(label, look).height(28.0);
            let size = vec2(ui.painter().layout_no_wrap(button.text.clone(), FontId::proportional(BODY_SIZE), th().text).size().x + 24.0, 28.0);
            let at = Rect::from_min_size(pos2(right - size.x, rect.center().y - 14.0), size);
            if put_in(ui, at, button, busy.is_none()).clicked() {
                self.send(job);
            }
            right = at.left() - 8.0;
        }
        let text_x = rect.left() + 30.0;
        paint_text(ui, pos2(text_x, rect.center().y - 9.0), &card.name, 14.5, th().strong, right - text_x);
        let line_y = rect.center().y + 10.0;
        if let Some(busy) = working_on {
            paint_turning(ui, pos2(text_x + 5.0, line_y), 4.5, th().on);
            paint_text(ui, pos2(text_x + 15.0, line_y), &busy.doing, 12.0, th().muted, right - text_x - 15.0);
        } else {
            let (mark, ring, color) = match card.state {
                CardState::Ready => (th().on, true, th().jade_text),
                CardState::Starting => (th().on, true, th().muted),
                CardState::New => (th().amber, false, th().amber_text),
                CardState::Failed => (th().red, false, th().red_text),
                _ => (th().caption, true, th().muted),
            };
            let center = pos2(text_x + 4.0, line_y);
            if ring {
                ui.painter().circle_stroke(center, 3.5, Stroke::new(1.5_f32, mark));
            } else {
                ui.painter().circle_filled(center, 4.0, mark);
            }
            paint_text(ui, pos2(text_x + 13.0, line_y), &model::state_word(card.state), 12.0, color, right - text_x - 13.0);
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.open_details(&card.id);
        }
    }

    /// The apps the computer doesn't have, folded away.
    fn not_installed(&mut self, ui: &mut Ui, overview: &Overview, working: bool) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let heading = tr!("Not installed ({n})", n = overview.not_installed.len());
            let (rect, fold) = ui.allocate_exact_size(vec2(16.0 + galley(ui, &heading, BODY_SIZE, th().text).size().x, 22.0), Sense::click());
            fold.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, self.absent_open, &heading));
            let color = if fold.hovered() { th().strong } else { th().text };
            paint_fold(ui.painter(), pos2(rect.left() + 4.0, rect.center().y), self.absent_open, color);
            ui.painter().text(pos2(rect.left() + 16.0, rect.center().y), egui::Align2::LEFT_CENTER, &heading, FontId::proportional(BODY_SIZE), color);
            if fold.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.absent_open = !self.absent_open;
            }
            if ui.available_width() > 420.0 {
                ui.label(words(tr!("They show up here as soon as you install them."), SMALL_SIZE, th().muted));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let refresh = link(ui, words(tr!("Refresh the list"), 12.5, th().jade_text), !working);
                if refresh.on_hover_text(tr!("Fetch the launcher's current list of apps from getartcraft.com")).clicked() {
                    self.send(Job::UpdateCatalog);
                }
                let elsewhere = link(ui, words(tr!("Look in a folder…"), 12.5, th().jade_text), !working);
                if elsewhere.on_hover_text(tr!("For portable apps, or apps installed somewhere else")).clicked() {
                    self.open_app_folders();
                }
            });
        });
        if self.absent_open {
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 5.0;
            let shown = if self.absent_all { overview.not_installed.len() } else { overview.not_installed.len().min(3) };
            for (name, tagline) in &overview.not_installed[..shown] {
                ui.label(words(format!("{name} · {tagline}"), 12.5, th().text));
            }
            if shown < overview.not_installed.len() {
                let more = link(ui, words(tr!("and {n} more", n = overview.not_installed.len() - shown), 12.5, th().muted), true);
                if more.clicked() {
                    self.absent_all = true;
                }
            }
        }
    }

    /// A newer version is out: what's new, the command that updates, or later.
    fn update_notice(&mut self, ui: &mut Ui, newer: &Newer) {
        let narrow = ui.available_width() < 640.0;
        egui::Frame::new().fill(th().wash).corner_radius(12).inner_margin(Margin { left: 16, right: 12, top: 8, bottom: 8 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let links = |panel: &mut Panel, ui: &mut Ui| {
                if link(ui, words(tr!("See what's new"), 12.5, th().jade_text), true).on_hover_text(&newer.url).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&newer.url));
                }
                let copy = link(ui, words(tr!("Copy the update command"), 12.5, th().jade_text), true);
                if copy.on_hover_text(update_check::how_to_update()).clicked() {
                    ui.ctx().copy_text(update_check::how_to_update().to_string());
                    lock(&panel.shared).note = Some(Note::done(tr!("Update command copied."), tr!("Paste it into a terminal, then come back here.")));
                }
                let later = link(ui, words(tr!("Later"), 12.5, th().muted), true);
                if later.on_hover_text(tr!("Hide this until the panel is opened again")).clicked() {
                    panel.newer_dismissed = true;
                }
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                dot(ui, th().jade, false);
                ui.label(words(tr!("Craft MCP Hub {version} is available", version = newer.version), 13.5, th().strong));
                ui.label(words(tr!("you have {version}", version = crafthub::VERSION), 12.0, th().muted));
                if !narrow {
                    // Measured, then placed against the right edge.
                    let width: f32 = [tr!("See what's new"), tr!("Copy the update command"), tr!("Later")]
                        .iter()
                        .map(|text| galley(ui, text, 12.5, th().text).size().x)
                        .sum::<f32>()
                        + 2.0 * 12.0
                        + 2.0;
                    let row = ui.available_rect_before_wrap();
                    let place = Rect::from_min_max(pos2(row.right() - width, row.top()), pos2(row.right(), row.top() + 20.0));
                    let mut place = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)));
                    place.spacing_mut().item_spacing.x = 12.0;
                    links(self, &mut place);
                }
            });
            if narrow {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.add_space(22.0);
                    links(self, ui);
                });
            }
        });
    }

    /// What a card's button does: on the app's server, or its window's.
    fn fix(&mut self, card: &Card) {
        let id = card.fix_id.clone();
        match &card.problem {
            Some(Problem::Failed(_) | Problem::Older) => self.send(Job::Restart(id)),
            Some(Problem::PortTaken { free: Some(port), .. }) => self.send(Job::SetPort(id, *port)),
            Some(Problem::PortTaken { free: None, .. }) => self.diagnose(&id),
            Some(Problem::Missing(_)) => self.send(Job::TurnOn(id)),
            Some(Problem::Uninstalled(_)) => self.send(Job::TurnOff(id)),
            None if card.library.is_some() => self.send(Job::CloseLibrary(card.id.clone())),
            None => {}
        }
    }

    fn open_details(&mut self, id: &str) {
        self.tab = Tab::Details;
        self.details_focus = Some(id.to_string());
    }

    // ------------------------------------------------------------ the note after an action

    /// The note after an action, at the bottom for a few seconds; one about a problem stays until
    /// the next, or until it is put away.
    pub(super) fn note(&mut self, ctx: &egui::Context, note: Option<&Note>) {
        let Some(note) = note else {
            self.note_seen = None;
            return;
        };
        let key = format!("{}|{}", note.text, note.next);
        let since = match &self.note_seen {
            Some((seen, at)) if *seen == key => *at,
            _ => {
                self.note_seen = Some((key, Instant::now()));
                Instant::now()
            }
        };
        let lasts = note.tone != Tone::Problem;
        if lasts && since.elapsed() > Duration::from_secs(NOTE_SECS) {
            return;
        }
        if lasts {
            ctx.request_repaint_after(Duration::from_secs(NOTE_SECS) - since.elapsed().min(Duration::from_secs(NOTE_SECS)));
        }
        // On one line when it fits; otherwise what happened over what to do, both after the mark.
        let (mut follow, mut close) = (false, false);
        egui::Area::new(egui::Id::new("note")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -22.0)).show(ctx, |ui| {
            egui::Frame::new()
                .fill(th().toast)
                .corner_radius(21)
                .inner_margin(Margin { left: 16, right: 18, top: 11, bottom: 11 })
                .shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: th().shadow })
                .show(ui, |ui| {
                    let room = ctx.screen_rect().width() - 80.0;
                    ui.set_max_width(room);
                    let width = |text: &str, size: f32| galley(ui, text, size, th().toast_text).size().x;
                    let cross = if lasts { 0.0 } else { 10.0 + width("×", 15.0) };
                    let mut one_line = 12.0 + 10.0 + width(&note.text, 13.5) + cross;
                    if !note.next.is_empty() {
                        one_line += 10.0 + width(&note.next, 13.0);
                    }
                    if let Some((label, _)) = &note.link {
                        one_line += 10.0 + width(label, 13.5);
                    }
                    let stacked = one_line > room;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = vec2(10.0, 3.0);
                        // The mark, in the middle of the first line.
                        let (mark, _) = ui.allocate_exact_size(vec2(12.0, 18.0), Sense::hover());
                        match note.tone {
                            Tone::Done => paint_check(ui.painter(), mark.center(), 10.0, th().jade),
                            Tone::Problem => drop(ui.painter().circle_filled(mark.center(), 4.5, th().amber)),
                            Tone::Plain => drop(ui.painter().circle_filled(mark.center(), 4.5, th().caption)),
                        }
                        let says = |ui: &mut Ui| {
                            ui.label(words(note.text.clone(), 13.5, th().toast_text));
                            if !note.next.is_empty() {
                                ui.label(words(note.next.clone(), 13.0, th().toast_text.gamma_multiply(0.7)));
                            }
                            note.link.as_ref().is_some_and(|(label, _)| link(ui, words(label.clone(), 13.5, th().jade).underline(), true).clicked())
                        };
                        if stacked {
                            let width = ui.available_width() - cross;
                            follow = ui
                                .vertical(|ui| {
                                    ui.set_max_width(width);
                                    says(ui)
                                })
                                .inner;
                        } else {
                            follow = says(ui);
                        }
                        if !lasts {
                            let cross = ui.add(egui::Label::new(words("×", 15.0, th().toast_text.gamma_multiply(0.7))).sense(Sense::click()));
                            cross.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Close")));
                            close = cross.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                        }
                    });
                });
        });
        if follow {
            match note.link.as_ref().map(|(_, to)| to) {
                Some(Link::Diagnose(id)) => self.diagnose(id),
                Some(Link::Error) => {
                    let mut shared = lock(&self.shared);
                    shared.failure = shared.last_failure.clone();
                }
                None => {}
            }
        }
        if close {
            lock(&self.shared).note = None;
        }
    }

    // ------------------------------------------------------------ the details

    /// What runs for each app, who uses it, for how long, as which process; every action for an
    /// app in its ···.
    pub(super) fn details_tab(&mut self, ui: &mut Ui, rows: &[Row], overview: &Overview, busy: Option<&Busy>) {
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

    fn clear_details_filters(&mut self) {
        self.details_search.clear();
        self.details_show.clear();
        self.details_by.clear();
    }

    /// The search, and two menus where several can be picked: the states, with how many apps each
    /// has, and the assistants using them. On one line, or the search over the menus when the
    /// window is too narrow for both.
    fn details_filters(&mut self, ui: &mut Ui, present: &[&Row], overview: &Overview) {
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

    fn detail_block(&mut self, ui: &mut Ui, row: &Row, busy: Option<&Busy>) {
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
    fn detail_header(&mut self, ui: &mut Ui, row: &Row, wait: bool, busy: Option<&Busy>) {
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
                        ui.label(words(app.tagline.clone(), SMALL_SIZE, th().muted));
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
    fn detail_header_narrow(&mut self, ui: &mut Ui, row: &Row, wait: bool, busy: Option<&Busy>) {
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
                let tagline = (!app.tagline.is_empty() && app.live.is_none()).then(|| app.tagline.clone());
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
    fn state_and_menu(&mut self, ui: &mut Ui, row: &Row, wait: bool, busy: Option<&Busy>) {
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
    fn engines(&mut self, ui: &mut Ui, app: &App, status: &crafthub::control::Status, narrow: bool) {
        // What runs: the shared engine (or the window), each private one.
        let label = if app.live.is_some() { tr!("In the window") } else { tr!("Shared") };
        let (word, color) = engine_state(&status.engine.state, status.chats.iter().any(model::working_now));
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
            let (word, color) = engine_state(&workspace.state, workspace.chats.iter().any(model::working_now));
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
        let can_go_live = app.can_go_live() && app.configured && app.installed() && !row.live_set_up;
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
                    .on_hover_text(tr!("Register it with every AI client that is on"))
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

/// The numbers on the band: apps working, chats, and what needs the person. Measured, then
/// placed against the right edge of where they go, or the left when they sit under the headline.
fn figures_row(ui: &mut Ui, overview: &Overview, small: bool, right_aligned: bool) {
    let number_size = if small { 26.0 } else { 30.0 };
    let gap = if small { 16.0 } else { 20.0 };
    let mut parts: Vec<(String, String, Option<Color32>)> =
        vec![(overview.apps_working().to_string(), tr!("apps working"), None), (overview.chats().to_string(), tr!("chats"), None)];
    if overview.problems() > 0 {
        parts.push((overview.problems().to_string(), tr!("need you"), Some(theme::LIGHT.red)));
    }
    let laid: Vec<_> = parts
        .iter()
        .map(|(number, label, mark)| {
            let number = galley(ui, number, number_size, theme::INK);
            let label = galley(ui, label, 12.0, theme::BAND_TEXT);
            let label_width = label.size().x + if mark.is_some() { 13.0 } else { 0.0 };
            let width = number.size().x.max(label_width);
            (number, label, *mark, width)
        })
        .collect();
    let total: f32 = laid.iter().map(|part| part.3).sum::<f32>() + laid.len().saturating_sub(1) as f32 * (2.0 * gap + 1.0);
    let height = number_size + 20.0;
    let available = ui.available_rect_before_wrap();
    let left = if right_aligned { available.right() - total } else { available.left() };
    let top = if right_aligned { available.center().y - height / 2.0 } else { available.top() };
    let rect = Rect::from_min_size(pos2(left, top), vec2(total, height));
    let painter = ui.painter();
    let mut x = rect.left();
    for (i, (number, label, mark, width)) in laid.into_iter().enumerate() {
        if i > 0 {
            x += gap;
            painter.rect_filled(Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(1.0, height - 8.0)), CornerRadius::ZERO, theme::INK.gamma_multiply(0.18));
            x += 1.0 + gap;
        }
        painter.galley(pos2(x, rect.top()), number, theme::INK);
        let mut label_x = x;
        if let Some(mark) = mark {
            painter.circle_filled(pos2(x + 4.0, rect.bottom() - 8.0), 4.0, mark);
            label_x += 13.0;
        }
        painter.galley(pos2(label_x, rect.bottom() - 15.0), label, theme::BAND_TEXT);
        x += width;
    }
    if !right_aligned {
        ui.allocate_rect(rect, Sense::hover());
    }
}

/// An engine in the Details: what it is, what it is doing, who uses it, and what it runs.
struct Engine {
    label: String,
    word: String,
    color: Color32,
    chats: Vec<crafthub::control::ChatStatus>,
    pid: u32,
    started: u64,
    memory: u64,
    programs: Vec<crafthub::control::ProgramStatus>,
}

/// "+ Add an assistant", in one piece: never broken over two lines.
fn add_assistant_link() -> egui::Label {
    egui::Label::new(words(tr!("+ Add an assistant"), 12.5, th().jade_text)).sense(Sense::click()).extend()
}

/// Below this width, the Details stack each app's details instead of setting them in columns.
const NARROW_DETAILS: f32 = 800.0;

/// An assistant's chats on one engine, as the Details list them.
pub(crate) struct ChatGroup {
    client: Option<&'static str>,
    name: String,
    /// One of them used the app recently; otherwise they only connected.
    recent: bool,
    count: usize,
}

impl ChatGroup {
    /// "Claude Desktop", or "Claude Desktop ×3" for several chats.
    pub(crate) fn label(&self) -> String {
        if self.count > 1 {
            format!("{} ×{}", self.name, self.count)
        } else {
            self.name.clone()
        }
    }
}

/// An engine's chats, one line per assistant with how many chats it has, those using the app
/// first.
pub(crate) fn chat_groups(chats: &[crafthub::control::ChatStatus]) -> Vec<ChatGroup> {
    let mut groups: Vec<ChatGroup> = Vec::new();
    for chat in chats {
        let client = clients::identify(&chat.client);
        let name = client.and_then(clients::get).map_or_else(|| chat.client.split_whitespace().next().unwrap_or("?").to_string(), |c| c.name.to_string());
        let recent = model::used_recently(chat);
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

/// An engine's chats: each assistant's dot and name, with how many chats it has; faded, with a
/// ring, when they only connected. Within `width`, those that don't fit are counted in a "+N"
/// that names them on hover; with no width, they wrap.
fn chat_names(ui: &mut Ui, chats: &[crafthub::control::ChatStatus], width: Option<f32>) {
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
fn figures_in_words(started: u64, memory: u64, pid: u32) -> String {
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

/// "412 MB", "1.2 GB"; a dash for none.
fn bytes(count: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    match count as f64 / MB {
        0.0 => "—".to_string(),
        mb if mb < 1.0 => "1 MB".to_string(),
        mb if mb < 1024.0 => format!("{} MB", mb.round()),
        mb => format!("{:.1} GB", mb / 1024.0),
    }
}

/// A heading in a menu, in small capitals.
fn menu_heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(caption(text));
    });
    ui.add_space(4.0);
}

/// "52 min", "2 h 10 min", since a time in seconds since the epoch.
fn since(started: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let minutes = now.saturating_sub(started) / 60;
    match minutes {
        0 => tr!("under a minute"),
        m if m < 60 => tr!("{m} min", m = m),
        m => tr!("{h} h {m} min", h = m / 60, m = m % 60),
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
