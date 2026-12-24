//! The band on top: the hub's name, the tabs and the hub's menu, then what is happening in words and
//! in numbers, over the octopus at the water line.

use crate::app::{Now, Panel, Tab};
use crate::forms::CustomForm;
use crate::jobs::Job;
use crate::lang;
use crate::model::{self, Overview};
use crate::octopus::Fit;
use crate::overview::Room;
use crate::text::{apps, home_as_tilde};
use crate::theme::{self, th};
use crate::water::{head_height, head_reach};
use crate::widgets::{galley, menu_heading, menu_item, paint_more, paint_turning, words, Flat, Look, Menu, Popup};
use crate::windows::Window;
use crafthub::config::Theme;
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Galley, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};
use std::sync::Arc;

const LAUNCHER_URL: &str = "https://getartcraft.com";

/// One of the numbers on the band.
struct Figure {
    number: Arc<Galley>,
    label: Arc<Galley>,
    /// The dot before the label, when it is about what needs the person.
    mark: Option<Color32>,
    width: f32,
}

/// The numbers on the band: apps working, chats, and what needs the person. Measured first, then
/// put where there is room for them.
struct Figures {
    laid: Vec<Figure>,
    gap: f32,
    size: Vec2,
}

impl Figures {
    fn of(ui: &Ui, overview: &Overview, small: bool) -> Figures {
        let number_size = if small { 26.0 } else { 30.0 };
        let gap = if small { 16.0 } else { 20.0 };
        let (working, chats, problems) = (overview.apps_working(), overview.chats(), overview.problems());
        let mut parts: Vec<(String, String, Option<Color32>)> =
            vec![(working.to_string(), trn!("app working", "apps working", working), None), (chats.to_string(), trn!("chat", "chats", chats), None)];
        if problems > 0 {
            parts.push((problems.to_string(), trn!("needs you", "need you", problems), Some(th().sky_alert)));
        }
        let laid: Vec<Figure> = parts
            .iter()
            .map(|(number, label, mark)| {
                let number = galley(ui, number, number_size, th().on_sky);
                let label = galley(ui, label, 12.0, th().on_sky_soft);
                let label_width = label.size().x + if mark.is_some() { 13.0 } else { 0.0 };
                let width = number.size().x.max(label_width);
                Figure { number, label, mark: *mark, width }
            })
            .collect();
        let width = laid.iter().map(|figure| figure.width).sum::<f32>() + laid.len().saturating_sub(1) as f32 * (2.0 * gap + 1.0);
        Figures { laid, gap, size: vec2(width, number_size + 20.0) }
    }

    fn put(self, ui: &Ui, left_top: Pos2) {
        let rect = Rect::from_min_size(left_top, self.size);
        let painter = ui.painter();
        let mut x = rect.left();
        for (i, Figure { number, label, mark, width }) in self.laid.into_iter().enumerate() {
            let said = format!("{} {}", number.text(), label.text());
            if i > 0 {
                x += self.gap;
                let rule = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(1.0, rect.height() - 8.0));
                painter.rect_filled(rule, CornerRadius::ZERO, th().on_sky.gamma_multiply(0.18));
                x += 1.0 + self.gap;
            }
            let place = ui.interact(Rect::from_min_size(pos2(x, rect.top()), vec2(width, rect.height())), ui.id().with(("figure", i)), Sense::hover());
            place.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &said));
            painter.galley(pos2(x, rect.top()), number, th().on_sky);
            let mut label_x = x;
            if let Some(mark) = mark {
                painter.circle_filled(pos2(x + 4.0, rect.bottom() - 8.0), 4.0, mark);
                label_x += 13.0;
            }
            painter.galley(pos2(label_x, rect.bottom() - 15.0), label, th().on_sky_soft);
            x += width;
        }
    }
}

/// The width kept for the numbers beside the words.
const NUMBERS_WIDTH: f32 = 300.0;

/// One tab, and both in their frame.
const TAB_WIDTH: f32 = 92.0;
const TABS_WIDTH: f32 = 2.0 * TAB_WIDTH + 2.0 + 4.0;

impl Panel {
    /// The band: the hub's name, the tabs and the menu, then what is happening in words and in
    /// numbers. It ends at the water line, as high as what is in it and the octopus's head need.
    pub fn band(&mut self, ui: &mut Ui, now: &Now, fit: &Fit) {
        let small = ui.available_width() < 600.0;
        let tabs = now.loaded && now.has_details;
        // The tabs sit by the hub's name whenever they fit there, measured, and under the words
        // only when they don't.
        let top_row = 30.0 + galley(ui, "Craft MCP Hub", 14.5, th().on_sky).size().x + 6.0 + TABS_WIDTH + 32.0 + 4.0 * 10.0;
        let tabs_on_top = tabs && ui.available_width() >= top_row;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if let Some(icon) = &self.icon {
                ui.add(egui::Image::new((icon.id(), vec2(30.0, 30.0))).corner_radius(7));
            }
            ui.label(words("Craft MCP Hub", 14.5, th().on_sky));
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
        let hero = |panel: &mut Panel, ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add(egui::Label::new(words(headline.clone(), if small { 23.0 } else { 28.0 }, th().on_sky)).wrap());
                if let Some(busy) = &now.busy {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_turning(ui, rect.center(), 6.0, th().on_sky);
                        ui.label(words(busy.text.clone(), 13.5, th().on_sky));
                        if let Some((step, of)) = busy.step {
                            ui.label(words(tr!("{step} of {total}", step = step, total = of), 13.5, th().on_sky_soft));
                        }
                    });
                } else if !now.loaded {
                } else if !now.has_apps {
                    ui.add(
                        egui::Label::new(words(
                            tr!("Install one with the ArtCraft launcher: it shows up here by itself, ready to set up."),
                            13.5,
                            th().on_sky_soft,
                        ))
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        if ui.add(Flat::new(tr!("Get the ArtCraft launcher"), Look::Go)).on_hover_text(LAUNCHER_URL).clicked() {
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
                    ui.add(egui::Label::new(words(said.join(" "), 13.5, th().on_sky_soft)).wrap());
                    ui.add_space(4.0);
                    let set_up = Flat::new(tr!("Set up everything"), Look::Go);
                    if ui.add(set_up).on_hover_text(tr!("Add and turn on every app found")).clicked() {
                        panel.send(Job::SetUpNew);
                    }
                } else {
                    ui.add(egui::Label::new(words(model::in_words(&now.overview), 13.5, th().on_sky_soft)).wrap());
                }
            });
        };
        // The words, beside the numbers, or beside the octopus before the first set-up.
        let full = ui.available_rect_before_wrap();
        let figures = (!fit.starting).then(|| Figures::of(ui, &now.overview, small));
        let words_to = match fit.head {
            Some(width) if fit.starting => fit.hub - head_reach(width).0 - 20.0,
            _ if fit.starting || fit.stacked => full.right(),
            _ => full.right() - NUMBERS_WIDTH - 24.0,
        };
        let place = Rect::from_min_max(full.min, pos2(words_to, full.bottom()));
        let mut beside = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Min)));
        hero(self, &mut beside);
        let mut below = beside.min_rect().bottom();
        ui.allocate_rect(Rect::from_min_max(full.min, pos2(full.right(), below)), Sense::hover());
        if tabs && !tabs_on_top {
            ui.add_space(12.0);
            self.tabs(ui);
            below = ui.min_rect().bottom();
        }
        // The numbers: beside the words; in a narrow window under them, by the octopus where they fit
        // there. A low and narrow window does without: the words say the same, and the apps keep most
        // of the window.
        let mut least = 0.0;
        let mut by_the_octopus = None;
        if let Some(figures) = figures {
            let size = figures.size;
            if !fit.stacked {
                let height = (below - full.top()).max(52.0);
                figures.put(ui, pos2(full.right() - size.x, full.top() + (height - size.y) / 2.0));
                below = below.max(full.top() + 52.0);
            } else if !fit.low {
                let (left, right) = fit.head.map_or((0.0, 0.0), head_reach);
                let small = fit.room == Room::Small;
                let x = if small { full.left() } else { full.right() - size.x };
                if fit.head.is_some() && if small { x + size.x <= fit.hub - left - 12.0 } else { x >= fit.hub + right + 12.0 } {
                    least = below + 10.0 + size.y + 18.0;
                    by_the_octopus = Some((figures, x));
                } else {
                    figures.put(ui, pos2(full.left(), below + 10.0));
                    below += 10.0 + size.y;
                }
            }
        }
        // The water line, as low as the head needs while it is out: it dives when the Details open.
        let tight = (below + if fit.lowest { 12.0 } else { 24.0 }).max(least);
        let open = match fit.head.map(head_height) {
            // Its top stays under the menu, which is over it before the first set-up.
            Some(head) if fit.starting => tight.max(full.top() + head),
            Some(head) => tight.max(below + head + 2.0),
            None => tight,
        };
        let level = (tight + (open - tight) * self.octopus.risen()).round();
        if let Some((figures, x)) = by_the_octopus {
            let y = level - 18.0 - figures.size.y;
            figures.put(ui, pos2(x, y));
        }
        ui.expand_to_include_y(level);
    }

    /// Overview | Details: the same size and place either way; the open one is ivory.
    fn tabs(&mut self, ui: &mut Ui) {
        egui::Frame::new().fill(th().sky_soft).corner_radius(10).inner_margin(Margin::same(2)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (tab, label) in [(Tab::Overview, tr!("Overview")), (Tab::Details, tr!("Details"))] {
                    let (rect, response) = ui.allocate_exact_size(vec2(TAB_WIDTH, 30.0), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, self.tab == tab, &label));
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let (fill, color) = if self.tab == tab {
                        (theme::IVORY, theme::INK)
                    } else if response.hovered() {
                        (th().sky_soft_hover, th().on_sky)
                    } else {
                        (Color32::TRANSPARENT, th().on_sky)
                    };
                    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, &label, FontId::proportional(13.5), color);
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
        let menu = Menu::Hub;
        let open = menu.is_open(ui.ctx());
        let (rect, button) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
        let (fill, dots) = if open {
            (theme::IVORY, theme::INK)
        } else if button.hovered() {
            (th().sky_soft_hover, th().on_sky)
        } else {
            (th().sky_soft, th().on_sky)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
        paint_more(ui.painter(), rect.center(), dots);
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("More")));
        let button = button.on_hover_text(tr!("More")).on_hover_cursor(egui::CursorIcon::PointingHand);
        if button.clicked() {
            menu.toggle(ui.ctx());
        }
        let any_added = now.rows.iter().any(|row| row.app.configured && row.app.installed());
        let any_on = now.rows.iter().any(|row| row.state.is_on());
        let at = button.rect.right_bottom() + vec2(0.0, 6.0);
        Popup { menu, name: &tr!("More"), button: &button, at, pivot: egui::Align2::RIGHT_TOP, width: 290.0, stays: false }.show(ui, |ui| {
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
            for (value, label) in [(None, tr!("As the system")), (Some(Theme::Light), tr!("Light")), (Some(Theme::Dark), tr!("Dark"))] {
                let is = self.theme == value;
                let color = if is { th().jade_text } else { th().text };
                if menu_item(ui, &label, color, None, true).clicked() && !is {
                    self.theme = value;
                    ui.ctx().set_theme(theme::preference(value));
                    self.send(Job::SetTheme(value));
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
