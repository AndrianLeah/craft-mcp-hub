//! The jade band on top: the hub's name, the tabs and the hub's menu, then what is happening in
//! words and in numbers.

use crate::app::{Now, Panel, Tab};
use crate::forms::CustomForm;
use crate::jobs::Job;
use crate::lang;
use crate::model::{self, Overview};
use crate::text::{apps, home_as_tilde};
use crate::theme::{self, th};
use crate::widgets::{galley, menu_heading, menu_item, paint_more, paint_turning, words, Flat, Look, Popup};
use crate::windows::Window;
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Margin, Rect, Sense, Ui, UiBuilder};

const LAUNCHER_URL: &str = "https://getartcraft.com";

/// The numbers on the band: apps working, chats, and what needs the person. Measured, then
/// placed against the right edge of where they go, or the left when they sit under the headline.
fn figures_row(ui: &mut Ui, overview: &Overview, small: bool, right_aligned: bool) {
    let number_size = if small { 26.0 } else { 30.0 };
    let gap = if small { 16.0 } else { 20.0 };
    let (working, chats, problems) = (overview.apps_working(), overview.chats(), overview.problems());
    let mut parts: Vec<(String, String, Option<Color32>)> =
        vec![(working.to_string(), trn!("app working", "apps working", working), None), (chats.to_string(), trn!("chat", "chats", chats), None)];
    if problems > 0 {
        parts.push((problems.to_string(), trn!("needs you", "need you", problems), Some(theme::LIGHT.red)));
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
        let said = format!("{} {}", number.text(), label.text());
        if i > 0 {
            x += gap;
            painter.rect_filled(Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(1.0, height - 8.0)), CornerRadius::ZERO, theme::INK.gamma_multiply(0.18));
            x += 1.0 + gap;
        }
        let place = ui.interact(Rect::from_min_size(pos2(x, rect.top()), vec2(width, height)), ui.id().with(("figure", i)), Sense::hover());
        place.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &said));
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

/// One tab, and both in their frame.
const TAB_WIDTH: f32 = 92.0;
const TABS_WIDTH: f32 = 2.0 * TAB_WIDTH + 2.0 + 4.0;

impl Panel {
    /// The jade band: the hub's name, the tabs and the menu, then what is happening in words and
    /// in numbers.
    pub fn band(&mut self, ui: &mut Ui, now: &Now) {
        let small = ui.available_width() < 600.0;
        // A low window: the band gives up its numbers when they would go under the words (the
        // words say the same), so the apps keep most of the window.
        let short = ui.ctx().screen_rect().height() < 560.0;
        let tabs = now.loaded && now.has_details;
        // The tabs sit by the hub's name whenever they fit there, measured, and under the words
        // only when they don't.
        let top_row = 30.0 + galley(ui, "Craft MCP Hub", 14.5, theme::INK).size().x + 6.0 + TABS_WIDTH + 32.0 + 4.0 * 10.0;
        let tabs_on_top = tabs && ui.available_width() >= top_row;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if let Some(icon) = &self.icon {
                ui.add(egui::Image::new((icon.id(), vec2(30.0, 30.0))).corner_radius(7));
            }
            ui.label(words("Craft MCP Hub", 14.5, theme::INK));
            if tabs_on_top {
                ui.add_space(6.0);
                self.tabs(ui);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.hub_menu(ui, now));
        });
        ui.add_space(16.0);
        let headline = if !now.loaded {
            tr!("Looking for the ArtCraft apps on this computer…")
        } else if !now.has_apps {
            tr!("No ArtCraft apps on this computer yet")
        } else if now.first_run {
            tr!("Found {apps} on this computer", apps = apps(now.new_apps))
        } else {
            model::headline(&now.overview)
        };
        let figures = now.loaded && now.has_apps && !now.first_run;
        let stacked = ui.available_width() < 760.0;
        let hero = |panel: &mut Panel, ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add(egui::Label::new(words(headline.clone(), if small { 23.0 } else { 28.0 }, theme::INK)).wrap());
                if let Some(busy) = &now.busy {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_turning(ui, rect.center(), 6.0, theme::INK);
                        ui.label(words(busy.text.clone(), 13.5, theme::INK));
                        if let Some((step, of)) = busy.step {
                            ui.label(words(tr!("{step} of {total}", step = step, total = of), 13.5, theme::BAND_TEXT));
                        }
                    });
                } else if !now.loaded {
                } else if !now.has_apps {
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
                        if ui.add(Flat::new(tr!("Look again"), Look::OnBand)).clicked() {
                            panel.send(Job::LookAgain);
                        }
                        let elsewhere = ui.add(Flat::new(tr!("Look in a folder…"), Look::OnBand));
                        if elsewhere.on_hover_text(tr!("For portable apps, or apps installed somewhere else")).clicked() {
                            panel.open_app_folders();
                        }
                    });
                } else if now.first_run {
                    let mut said = model::unread_words(&now.overview);
                    said.push(tr!("Set them all up in one go, or add them one by one below."));
                    ui.add(egui::Label::new(words(said.join(" "), 13.5, theme::BAND_TEXT)).wrap());
                    ui.add_space(4.0);
                    let set_up = Flat::new(tr!("Set up everything"), Look::Ink);
                    if ui.add(set_up).on_hover_text(tr!("Add and turn on every app found")).clicked() {
                        panel.send(Job::SetUpNew);
                    }
                } else {
                    ui.add(egui::Label::new(words(model::in_words(&now.overview), 13.5, theme::BAND_TEXT)).wrap());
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
            figures_row(&mut numbers_side, &now.overview, small, true);
            ui.allocate_rect(Rect::from_min_size(full.min, vec2(full.width(), height)), Sense::hover());
        } else {
            hero(self, ui);
            if figures && !short {
                ui.add_space(14.0);
                figures_row(ui, &now.overview, small, false);
            }
        }
        if tabs && !tabs_on_top {
            ui.add_space(12.0);
            self.tabs(ui);
        }
    }

    /// Overview | Details: the same size and place either way; the open one is ivory.
    fn tabs(&mut self, ui: &mut Ui) {
        egui::Frame::new().fill(theme::BAND_SOFT).corner_radius(10).inner_margin(Margin::same(2)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (tab, label) in [(Tab::Overview, tr!("Overview")), (Tab::Details, tr!("Details"))] {
                    let (rect, response) = ui.allocate_exact_size(vec2(TAB_WIDTH, 30.0), Sense::click());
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
    fn hub_menu(&mut self, ui: &mut Ui, now: &Now) {
        let (free, loaded) = (!now.working(), now.loaded);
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
        let any_added = now.rows.iter().any(|row| row.app.configured && row.app.installed());
        let any_on = now.rows.iter().any(|row| row.state.is_on());
        let at = button.rect.right_bottom() + vec2(0.0, 6.0);
        Popup { id, name: &tr!("More"), button: &button, at, pivot: egui::Align2::RIGHT_TOP, width: 290.0, stays: false }.show(ui, |ui| {
            if now.new_apps > 0 && menu_item(ui, &tr!("Set up new apps ({n})", n = now.new_apps), th().text, None, free).clicked() {
                self.send(Job::SetUpNew);
            }
            if menu_item(ui, &tr!("Turn all on"), th().text, None, free && any_added).clicked() {
                self.send(Job::AllOn);
            }
            if menu_item(ui, &tr!("Turn all off"), th().text, None, free && any_on).clicked() {
                self.send(Job::AllOff);
            }
            let note = tr!("a full round trip through every app that is on");
            if menu_item(ui, &tr!("Check all"), th().text, Some(&note), free && any_on).clicked() {
                self.send(Job::CheckAll);
            }
            ui.separator();
            let note = tr!("a fork or your own build");
            if menu_item(ui, &tr!("Add a custom app…"), th().text, Some(&note), free && loaded).clicked() {
                self.window = Some(Window::Custom(CustomForm::default()));
            }
            let note = tr!("for portable apps, or apps installed somewhere else");
            if menu_item(ui, &tr!("Where to look for apps…"), th().text, Some(&note), free && loaded).clicked() {
                self.open_app_folders();
            }
            ui.separator();
            menu_heading(ui, &tr!("LANGUAGE"));
            let current = lang::current();
            for language in &now.languages {
                let chosen = language.code == current;
                let color = if chosen { th().jade_text } else { th().text };
                let note = language.broken.as_ref().map(|broken| tr!("its file has a mistake on line {line}", line = broken.line));
                let mut item = menu_item(ui, &language.name, color, note.as_deref(), language.usable());
                if let Some(broken) = &language.broken {
                    item = item.on_hover_text(&broken.why);
                }
                if item.clicked() && !chosen {
                    lang::choose(&language.code);
                    self.send(Job::SetLanguage(language.code.clone()));
                }
            }
            let note = tr!("put its file in {folder}", folder = home_as_tilde(&lang::folder()));
            if menu_item(ui, &tr!("Another language…"), th().text, Some(&note), true).clicked() {
                self.send(Job::OpenLanguageFolder);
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
            if menu_item(ui, &tr!("Uninstall…"), th().red_text, Some(&note), free).clicked() {
                self.ask_to_uninstall();
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(words(tr!("Unofficial: not made by ArtCraft · version {version}", version = crafthub::VERSION), 11.0, th().caption));
            });
            ui.add_space(4.0);
        });
    }
}
