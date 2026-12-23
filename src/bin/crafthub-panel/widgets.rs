//! The panel's look and its building blocks: type sizes, flat buttons, painted marks, and the
//! pieces every window and menu is made of.

use crate::model::Badge;
use crate::theme::{self, th};
use crafthub::config::Theme;
use crafthub::paths;
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder};
use std::time::Duration;

/// The type scale. egui's default fonts have one weight: Ubuntu Light, and Hack for numbers.
const TITLE_SIZE: f32 = 24.0;

pub const BODY_SIZE: f32 = 13.0;

pub const SMALL_SIZE: f32 = 11.5;

const CAPTION_SIZE: f32 = 10.5;

/// Puts Ink & Jade in place of egui's own look: the panel's text sizes and spacing, and egui's
/// widgets in each theme's colours. The theme is the system's, or the one chosen in the panel.
pub fn style_panel(ctx: &egui::Context, chosen: Option<Theme>) {
    for (which, palette, dark) in [(egui::Theme::Light, &theme::LIGHT, false), (egui::Theme::Dark, &theme::DARK, true)] {
        ctx.style_mut_of(which, |style| {
            use egui::TextStyle;
            style.text_styles = [
                (TextStyle::Heading, FontId::proportional(TITLE_SIZE)),
                (TextStyle::Body, FontId::proportional(BODY_SIZE)),
                (TextStyle::Button, FontId::proportional(BODY_SIZE)),
                (TextStyle::Small, FontId::proportional(SMALL_SIZE)),
                (TextStyle::Monospace, FontId::monospace(BODY_SIZE)),
            ]
            .into();
            style.spacing.item_spacing = vec2(8.0, 6.0);
            style.spacing.button_padding = vec2(12.0, 6.0);
            style.spacing.interact_size.y = 26.0;
            style.spacing.menu_margin = Margin::same(6);
            // Scroll bars that take their own space, so they never cover a card's buttons.
            style.spacing.scroll = egui::style::ScrollStyle::solid();
            style.visuals = theme::visuals(palette, dark);
        });
    }
    ctx.set_theme(theme::preference(chosen));
    theme::follow(ctx);
}

/// A heading in small capitals, over the columns and before the clients.
pub fn caption(text: &str) -> RichText {
    RichText::new(text).size(CAPTION_SIZE).color(th().caption).extra_letter_spacing(1.2)
}

fn line_height(ui: &Ui, size: f32) -> f32 {
    ui.fonts(|fonts| fonts.row_height(&FontId::proportional(size)))
}

/// How a button looks, by what it does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The usual button: a flat fill a shade lighter than what it sits on.
    Plain,
    /// Turning something on, when it is the thing to do: solid jade.
    Primary,
    /// Turning something on: a jade outline.
    Outline,
    /// A button in a window over the panel, to cancel or close: a shade apart from the window.
    Raised,
    /// Uninstalling, once asked: solid red.
    Danger,
    /// On the jade band: a shade deeper than it.
    OnBand,
    /// The band's main button: ink, as the icon's lines.
    Ink,
}

impl Look {
    /// The fill and the text, as it is and under the pointer.
    fn colors(self, hovered: bool) -> (Color32, Color32) {
        let p = th();
        match (self, hovered) {
            (Look::Plain, false) => (p.button, p.text),
            (Look::Plain, true) => (p.button_hover, p.strong),
            (Look::Primary, false) => (p.jade, theme::INK),
            (Look::Primary, true) => (p.jade_hover, theme::INK),
            (Look::Outline, false) => (p.wash, p.jade_text),
            (Look::Outline, true) => (p.wash_hover, p.jade_text),
            (Look::Raised, false) => (p.raised, p.text),
            (Look::Raised, true) => (p.raised_hover, p.strong),
            (Look::Danger, false) => (p.red, p.window),
            (Look::Danger, true) => (p.red_hover, p.window),
            (Look::OnBand, false) => (theme::BAND_SOFT, theme::INK),
            (Look::OnBand, true) => (theme::BAND_SOFT_HOVER, theme::INK),
            (Look::Ink, false) => (theme::INK, theme::IVORY),
            (Look::Ink, true) => (Color32::from_rgb(0x22, 0x22, 0x24), theme::IVORY),
        }
    }
}

/// A flat button. Painted here rather than by egui's own, which keeps a set fill and text colour
/// the same under the pointer.
pub struct Flat {
    text: String,
    look: Look,
    text_size: f32,
    height: f32,
    min_width: f32,
    padding: f32,
}

impl Flat {
    pub fn new(text: impl Into<String>, look: Look) -> Flat {
        Flat { text: text.into(), look, text_size: BODY_SIZE, height: 30.0, min_width: 0.0, padding: 12.0 }
    }

    /// The smaller button that goes with a value in a row: Change…, Release.
    pub fn small(self) -> Self {
        Flat { text_size: 12.0, height: 20.0, padding: 7.0, ..self }
    }

    /// A button among what a window says, smaller than those in its last row.
    pub fn compact(self) -> Self {
        Flat { height: 26.0, padding: 11.0, ..self }
    }

    pub fn height(self, height: f32) -> Self {
        Flat { height, ..self }
    }

    pub fn min_width(self, min_width: f32) -> Self {
        Flat { min_width, ..self }
    }

    pub fn padding(self, padding: f32) -> Self {
        Flat { padding, ..self }
    }

    /// How big it is, for what has to leave it room.
    pub fn size(&self, ui: &Ui) -> egui::Vec2 {
        self.around(&galley(ui, &self.text, self.text_size, th().text))
    }

    fn around(&self, text: &egui::Galley) -> egui::Vec2 {
        vec2((text.size().x + 2.0 * self.padding).max(self.min_width), self.height)
    }
}

impl egui::Widget for Flat {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        let galley = galley(ui, &self.text, self.text_size, th().text);
        let (rect, response) = ui.allocate_exact_size(self.around(&galley), Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &self.text));
        let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
        if ui.is_rect_visible(rect) {
            // Disabled, egui fades it as it does everything disabled.
            let (fill, text) = self.look.colors(enabled && (response.hovered() || response.has_focus()));
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(6), fill);
            painter.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, text);
        }
        response
    }
}

/// A tick, drawn: egui's default fonts have none that thin.
pub fn paint_check(painter: &egui::Painter, center: Pos2, width: f32, color: Color32) {
    let (w, h) = (width, width * 0.72);
    let points = vec![center + vec2(-w / 2.0, 0.0), center + vec2(-w * 0.15, h / 2.0), center + vec2(w / 2.0, -h / 2.0)];
    painter.add(egui::Shape::line(points, Stroke::new(1.4_f32, color)));
}

/// A status dot: filled, or a ring for what is off.
pub fn dot(ui: &mut Ui, color: Color32, ring: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    if ring {
        ui.painter().circle_stroke(rect.center(), 3.8, Stroke::new(1.5_f32, color));
    } else {
        ui.painter().circle_filled(rect.center(), 4.5, color);
    }
}

/// A label that takes what its text needs, up to `max_width`, and is cut with an ellipsis beyond.
pub fn label_up_to(ui: &mut Ui, max_width: f32, text: RichText) -> egui::Response {
    ui.scope(|ui| {
        ui.set_max_width(max_width.max(30.0));
        ui.label(text)
    })
    .inner
}

/// A part of a row: from `x` across it, `width` wide, with content `height` high centred in it.
pub fn cell(ui: &mut Ui, row: Rect, x: f32, width: f32, height: f32, layout: Layout) -> Ui {
    let top = row.top() + ((row.height() - height) / 2.0).max(0.0);
    let rect = Rect::from_min_size(pos2(row.left() + x, top), vec2(width.max(0.0), height));
    let mut cell = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    // A label that doesn't fit its column is cut with an ellipsis instead of pushing the others.
    cell.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    cell
}

/// A window's width, by what it holds.
pub const DIAGNOSE_WIDTH: f32 = 580.0;

pub const WINDOW_WIDTH: f32 = 540.0;

pub const FAILURE_WIDTH: f32 = 500.0;

/// The top of a window: its round mark if it has one, its title, a line about it, and × to close
/// it.
#[derive(Default)]
pub struct Head<'a> {
    pub badge: Option<Badge>,
    pub title: &'a str,
    pub about: &'a str,
    pub closable: bool,
}

/// A window over the dimmed panel, `width` wide, or as wide as the panel's window lets it be;
/// what doesn't fit in the window's height scrolls. For screen readers it is one dialog, named as
/// its title. Returns whether it was closed: with its ×, Escape, or a click outside it.
pub fn modal(ctx: &egui::Context, id: &str, width: f32, head: &Head, add: impl FnOnce(&mut Ui)) -> bool {
    let screen = ctx.screen_rect();
    let narrow = screen.width() < width + 32.0;
    let width = width.min(screen.width() - 24.0);
    let margin = if narrow { 18 } else { 24 };
    let frame = egui::Frame::new().fill(th().popup).corner_radius(14).inner_margin(Margin::same(margin)).shadow(egui::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: th().shadow,
    });
    let group = egui::Id::new(id).with("dialog");
    let shown = egui::Modal::new(egui::Id::new(id)).frame(frame).backdrop_color(Color32::from_black_alpha(130)).show(ctx, |ui| {
        ui.set_width(width - 2.0 * f32::from(margin));
        ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
        let ctx = ui.ctx().clone();
        let height = (screen.height() - 2.0 * f32::from(margin) - 32.0).max(120.0);
        accessible_group(&ctx, group, egui::accesskit::Role::Dialog, head.title, || {
            scroll_up_to(ui, group.with("scroll"), height, |ui| {
                let close = modal_head(ui, head);
                add(ui);
                close
            })
        })
    });
    set_group_bounds(ctx, group, shown.response.rect);
    shown.inner || shown.should_close()
}

/// What `add` draws, as tall as it is, or `max_height` and scrolling when it is taller. A scroll
/// area in a window or menu over the panel takes its height from the last frame, so it is given
/// the height its content had then, and the panel is drawn again when that changes.
fn scroll_up_to<R>(ui: &mut Ui, id: egui::Id, max_height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let key = id.with("content height");
    let last = ui.ctx().data(|data| data.get_temp::<f32>(key)).unwrap_or(0.0);
    ui.scope(|ui| {
        // When it scrolls, its bar has a place of its own beside it, not over its buttons.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        // A pixel to spare, so what fits doesn't count as scrolling.
        let shown = egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(max_height)
            .min_scrolled_height((last + 1.0).min(max_height))
            .auto_shrink([false, true])
            .show(ui, add);
        if (shown.content_size.y - last).abs() > 0.5 {
            ui.ctx().data_mut(|data| data.insert_temp(key, shown.content_size.y));
            ui.ctx().request_repaint();
        }
        shown.inner
    })
    .inner
}

/// What `add` draws, as one group of this role for screen readers: a window, a menu.
fn accessible_group<R>(ctx: &egui::Context, id: egui::Id, role: egui::accesskit::Role, name: &str, add: impl FnOnce() -> R) -> R {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(role);
        node.set_label(name.to_string());
    });
    ctx.with_accessibility_parent(id, add)
}

/// Names a field, which has no words of its own, for screen readers.
pub fn name_field(response: &egui::Response, words: &str) {
    response.ctx.accesskit_node_builder(response.id, |node| node.set_label(words));
}

/// Shows where the keyboard is: a ring around the control that has the focus, whichever it is, while
/// it can be seen.
pub fn focus_ring(ctx: &egui::Context) {
    let focused = ctx.memory(|memory| memory.focused()).and_then(|id| ctx.read_response(id));
    let Some(focused) = focused.filter(|focused| focused.interact_rect.is_positive()) else { return };
    let around = focused.interact_rect.expand(2.0);
    ctx.layer_painter(focused.layer_id).rect_stroke(around, CornerRadius::same(8), Stroke::new(1.5_f32, th().strong), egui::StrokeKind::Outside);
}

/// What a screen reader says about a control after its name: what is only painted by it.
pub fn describe(response: &egui::Response, words: &str) {
    if !words.is_empty() {
        response.ctx.accesskit_node_builder(response.id, |node| node.set_description(words));
    }
}

/// Where a group is on the screen, once it is drawn.
fn set_group_bounds(ctx: &egui::Context, id: egui::Id, rect: Rect) {
    let scale = f64::from(ctx.pixels_per_point());
    ctx.accesskit_node_builder(id, |node| {
        node.set_bounds(egui::accesskit::Rect {
            x0: f64::from(rect.min.x) * scale,
            y0: f64::from(rect.min.y) * scale,
            x1: f64::from(rect.max.x) * scale,
            y1: f64::from(rect.max.y) * scale,
        })
    });
}

/// Draws the top of a window. Returns whether its × was clicked.
fn modal_head(ui: &mut Ui, head: &Head) -> bool {
    let Head { badge, title, about, closable } = *head;
    let mut close = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        if let Some(badge) = badge {
            let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            let center = rect.center();
            let sign = |fill: Color32, color: Color32| {
                ui.painter().circle_filled(center, 20.0, fill);
                ui.painter().text(center, egui::Align2::CENTER_CENTER, "!", FontId::proportional(19.0), color);
            };
            match badge {
                Badge::Working => {
                    ui.painter().circle_filled(center, 20.0, th().raised);
                    paint_turning(ui, center, 9.0, th().jade_text);
                }
                Badge::Good => {
                    ui.painter().circle_filled(center, 20.0, th().wash);
                    paint_check(ui.painter(), center, 14.0, th().jade_text);
                }
                Badge::Problem => sign(th().tile_red, th().red_text),
                Badge::Notice => sign(th().tile_amber, th().amber_text),
                Badge::Off => {
                    ui.painter().circle_filled(center, 20.0, th().surface);
                    ui.painter().circle_stroke(center, 6.0, Stroke::new(1.5_f32, th().caption));
                }
            }
        }
        // The title takes what the × leaves it.
        let room = ui.available_width() - if closable { 42.0 } else { 0.0 };
        ui.vertical(|ui| {
            ui.set_max_width(room);
            ui.spacing_mut().item_spacing.y = 3.0;
            // A title alone sits level with the mark.
            if about.is_empty() && badge.is_some() {
                ui.add_space(8.0);
            }
            ui.add(egui::Label::new(RichText::new(title).size(19.0).color(th().strong)).wrap());
            if !about.is_empty() {
                ui.add(egui::Label::new(RichText::new(about).size(13.0).color(th().muted)).wrap());
            }
        });
        if closable {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let (rect, cross) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                cross.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Close")));
                if cross.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(7), th().raised);
                }
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "×", FontId::proportional(18.0), th().muted);
                close = cross.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Close")).clicked();
            });
        }
    });
    close
}

/// The surface a window lists its lines on.
pub fn list_box(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> egui::Response {
    egui::Frame::new()
        .fill(th().surface)
        .corner_radius(12)
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            add(ui);
        })
        .response
}

/// How a line of a window's list is marked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineMark {
    Done,
    Failed,
    /// Needs the person, or something left to do by hand.
    Warned,
    /// Not there or not running, which may be as it should.
    Skipped,
    /// Being done now.
    Current,
    Waiting,
    /// A step to come, by its number.
    Number(usize),
}

impl LineMark {
    /// What the mark says, for who doesn't see it.
    fn words(self) -> String {
        match self {
            LineMark::Done => tr!("done"),
            LineMark::Failed => tr!("failed"),
            LineMark::Warned => tr!("needs you"),
            LineMark::Skipped => tr!("not there"),
            LineMark::Current => tr!("under way"),
            LineMark::Waiting => tr!("still to do"),
            LineMark::Number(n) => n.to_string(),
        }
    }
}

/// A line's mark, in the middle of a place `size` big: a picture, with its words for screen readers.
fn line_mark(ui: &mut Ui, size: egui::Vec2, mark: LineMark) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, mark.words()));
    paint_mark(ui, rect.center(), mark);
}

fn paint_mark(ui: &Ui, center: Pos2, mark: LineMark) {
    let painter = ui.painter();
    let glyph = |text: &str, size: f32, color: Color32| {
        painter.text(center, egui::Align2::CENTER_CENTER, text, FontId::proportional(size), color);
    };
    match mark {
        LineMark::Done => paint_check(painter, center, 11.0, th().jade_text),
        LineMark::Failed => glyph("×", 17.0, th().red_text),
        LineMark::Warned => glyph("!", 15.0, th().amber_text),
        LineMark::Skipped => {
            painter.line_segment([center - vec2(4.5, 0.0), center + vec2(4.5, 0.0)], Stroke::new(1.6_f32, th().caption));
        }
        LineMark::Current => paint_turning(ui, center, 5.5, th().jade_text),
        LineMark::Waiting => {
            painter.circle_stroke(center, 3.5, Stroke::new(1.3_f32, th().caption));
        }
        LineMark::Number(n) => {
            painter.circle_filled(center, 10.0, th().raised);
            glyph(&n.to_string(), 11.5, th().text);
        }
    }
}

/// A line of a checklist: its mark, its name, what was found, and the button for its fix; tinted
/// red when it failed, amber when it needs the person and has a fix. Returns whether the button
/// was clicked.
pub fn check_line(ui: &mut Ui, mark: LineMark, name: &str, found: &str, fix: Option<&str>, busy: bool) -> bool {
    let height = 38.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let tint = match mark {
        LineMark::Failed => Some(th().tile_red),
        LineMark::Warned if fix.is_some() => Some(th().tile_amber),
        _ => None,
    };
    if let Some(tint) = tint {
        ui.painter().rect_filled(rect, CornerRadius::same(8), tint);
    }
    line_mark(&mut cell(ui, rect, 8.0, 20.0, 20.0, Layout::left_to_right(Align::Center)), vec2(20.0, 20.0), mark);
    let (name_color, found_color) = match mark {
        LineMark::Failed => (th().red_text, th().red_text),
        LineMark::Warned => (th().text, th().amber_text),
        LineMark::Done => (th().text, th().text),
        LineMark::Waiting => (th().text, th().caption),
        _ => (th().text, th().muted),
    };
    let name_width = if rect.width() < 440.0 { 96.0 } else { 116.0 };
    let body = line_height(ui, BODY_SIZE);
    let mut label = cell(ui, rect, 36.0, name_width, body, Layout::left_to_right(Align::Center));
    label.label(RichText::new(name).color(name_color));
    let mut clicked = false;
    let fix = fix.map(|fix| Flat::new(fix, Look::Outline).compact());
    let button = fix.as_ref().map_or(0.0, |fix| fix.size(ui).x + 8.0);
    let x = 36.0 + name_width + 10.0;
    let mut value = cell(ui, rect, x, rect.width() - x - button - 8.0, body, Layout::left_to_right(Align::Center));
    value.label(RichText::new(found).color(found_color)).on_hover_text(found);
    if let Some(fix) = fix {
        let mut action = cell(ui, rect, rect.width() - button, button - 8.0, height, Layout::right_to_left(Align::Center));
        clicked = action.add_enabled(!busy, fix).clicked();
    }
    clicked
}

/// A line that says a step in a sentence, after its mark.
pub fn step_line(ui: &mut Ui, mark: LineMark, text: &str, color: Color32) {
    egui::Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            line_mark(ui, vec2(20.0, line_height(ui, BODY_SIZE)), mark);
            ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
        });
    });
}

/// Something left to do by hand, in amber, after its mark.
pub fn left_to_do(ui: &mut Ui, text: &str) {
    marked_box(ui, th().tile_amber, LineMark::Warned, |ui| drop(ui.add(egui::Label::new(RichText::new(text).color(th().text)).wrap())));
}

/// What went wrong, in red, and why.
pub fn problem_box(ui: &mut Ui, title: &str, why: &str) {
    marked_box(ui, th().tile_red, LineMark::Failed, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add(egui::Label::new(RichText::new(title).color(th().red_text)).wrap());
            ui.add(egui::Label::new(RichText::new(why).color(th().text)).wrap());
        });
    });
}

/// A tinted box, with what `add` says after its mark.
fn marked_box(ui: &mut Ui, fill: Color32, mark: LineMark, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(fill).corner_radius(12).inner_margin(Margin { left: 8, right: 14, top: 10, bottom: 10 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            line_mark(ui, vec2(20.0, line_height(ui, BODY_SIZE)), mark);
            add(ui);
        });
    });
}

/// A link in jade words, as the panel's own, for what a window also offers.
pub fn window_link(ui: &mut Ui, text: &str) -> egui::Response {
    link(ui, RichText::new(text).color(th().jade_text), true)
}

/// Words that do something when clicked: a hand over them when they can be, and a link to
/// screen readers.
pub fn link(ui: &mut Ui, text: RichText, enabled: bool) -> egui::Response {
    let name = text.text().to_string();
    let response = ui.add_enabled(enabled, egui::Label::new(text).sense(Sense::click()));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, enabled, &name));
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// What a window's last row says at its left.
pub enum FootNote<'a> {
    Words(&'a str),
    /// Words that do something, and what is told they were clicked.
    Link {
        text: &'a str,
        enabled: bool,
        clicked: &'a mut bool,
    },
}

impl FootNote<'_> {
    fn text(&self) -> &str {
        match self {
            FootNote::Words(text) | FootNote::Link { text, .. } => text,
        }
    }

    fn show(self, ui: &mut Ui) {
        match self {
            FootNote::Words(text) => drop(ui.add(egui::Label::new(words(text, 12.5, th().muted)).wrap())),
            FootNote::Link { text, enabled, clicked } => *clicked |= link(ui, words(text, BODY_SIZE, th().jade_text), enabled).clicked(),
        }
    }
}

/// A button in a window's last row, and what is told it was clicked.
pub struct FootButton<'a> {
    button: Flat,
    enabled: bool,
    clicked: &'a mut bool,
}

impl<'a> FootButton<'a> {
    /// A little taller and wider than a row's.
    pub fn new(text: impl Into<String>, look: Look, clicked: &'a mut bool) -> FootButton<'a> {
        FootButton { button: Flat::new(text, look).height(32.0).padding(16.0), enabled: true, clicked }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        FootButton { enabled, ..self }
    }
}

/// A window's last row: a note at the left, and the buttons from the right edge, the main one
/// first. The note goes over the buttons when they don't fit on one line.
pub fn window_foot<const N: usize>(ui: &mut Ui, mut note: Option<FootNote>, buttons: [FootButton; N]) {
    let said = note.as_ref().map_or(0.0, |note| galley(ui, note.text(), BODY_SIZE, th().text).size().x + 16.0);
    let asked: f32 = buttons.iter().map(|button| button.button.size(ui).x + 8.0).sum();
    if said + asked > ui.available_width() {
        if let Some(note) = note.take() {
            note.show(ui);
        }
    }
    ui.horizontal(|ui| {
        if let Some(note) = note {
            note.show(ui);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for button in buttons {
                *button.clicked |= ui.add_enabled(button.enabled, button.button).clicked();
            }
        });
    });
}

/// A choice in a card: a round button, and what `add` says about it. The chosen card is washed
/// in jade, the others a shade apart. Returns whether the card was clicked. Only a card not chosen
/// yet can be: sensed over the chosen card's buttons, which come before it, the card would take
/// their clicks.
pub fn choice(ui: &mut Ui, selected: bool, name: &str, add: impl FnOnce(&mut Ui, bool)) -> bool {
    let fill = if selected { th().wash } else { th().surface };
    let card = egui::Frame::new().fill(fill).corner_radius(12).inner_margin(Margin { left: 14, right: 16, top: 14, bottom: 14 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, line_height(ui, 14.0)), Sense::hover());
            if selected {
                ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.5_f32, th().jade));
                ui.painter().circle_filled(rect.center(), 4.0, th().jade);
            } else {
                ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.5_f32, th().caption));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                add(ui, selected);
            });
        });
    });
    // Only the card not chosen takes a click: the chosen one's buttons take their own.
    let response = if selected { card.response } else { card.response.interact(Sense::click()) };
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, name));
    !selected && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// What was clicked in a folder's line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FolderClick {
    Remove,
    SaveHere,
}

/// A folder in the list of those an app may use. `saving`, for an app that saves into one of
/// its folders: whether it saves into this one, said, or could, with a link to make it so.
/// `removable`: with × to take it away.
pub fn folder_line(ui: &mut Ui, folder: &str, saving: Option<bool>, removable: bool) -> Option<FolderClick> {
    let mut clicked = None;
    egui::Frame::new().fill(th().popup).corner_radius(8).inner_margin(Margin { left: 12, right: 6, top: 2, bottom: 2 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(30.0);
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            let mark = saving.map(|here| if here { tr!("saves here") } else { tr!("Save here") });
            let mark_width = mark.as_ref().map_or(0.0, |mark| galley(ui, mark, SMALL_SIZE, th().muted).size().x + 12.0);
            let room = ui.available_width() - if removable { 30.0 } else { 0.0 } - mark_width;
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            label_up_to(ui, room, RichText::new(folder).font(FontId::monospace(12.5)).color(th().text)).on_hover_text(folder);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if removable {
                    let (rect, cross) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                    cross.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr!("Take it away")));
                    if cross.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), th().raised);
                    }
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "×", FontId::proportional(15.0), th().muted);
                    if cross.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Take it away")).clicked() {
                        clicked = Some(FolderClick::Remove);
                    }
                }
                match (saving, mark) {
                    (Some(true), Some(mark)) => drop(ui.label(RichText::new(mark).size(SMALL_SIZE).color(th().jade_text))),
                    (Some(false), Some(mark)) => {
                        let response = link(ui, RichText::new(mark).size(SMALL_SIZE).color(th().muted).underline(), true);
                        let response = response.on_hover_text(tr!("Save what it makes into this folder"));
                        if response.clicked() {
                            clicked = Some(FolderClick::SaveHere);
                        }
                    }
                    _ => {}
                }
            });
        });
    });
    clicked
}

/// A heading that folds what is under it.
pub fn fold(ui: &mut Ui, open: bool, heading: &str) -> egui::Response {
    let words = galley(ui, heading, BODY_SIZE, th().text);
    let (rect, response) = ui.allocate_exact_size(vec2(16.0 + words.size().x, 22.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, heading));
    let color = if response.hovered() { th().strong } else { th().text };
    paint_fold(ui.painter(), pos2(rect.left() + 4.0, rect.center().y), open, color);
    ui.painter().galley_with_override_text_color(pos2(rect.left() + 16.0, rect.center().y - words.size().y / 2.0), words, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Where to drop an app's command-line tool, with a button to choose it instead. Washed in jade
/// while a file is dragged over the window. Returns whether the button was clicked.
pub fn drop_zone(ui: &mut Ui, hovering: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(12), if hovering { th().wash } else { th().surface });
    dashed_rect(ui.painter(), rect.shrink(0.5), 12.0, Stroke::new(1.2_f32, if hovering { th().jade } else { th().caption }));
    // An arrow pointing down, into the box.
    let arrow = pos2(rect.center().x, rect.top() + 44.0);
    let stroke = Stroke::new(1.6_f32, if hovering { th().jade } else { th().muted });
    ui.painter().line_segment([arrow - vec2(0.0, 9.0), arrow + vec2(0.0, 9.0)], stroke);
    ui.painter().line_segment([arrow + vec2(-6.0, 3.0), arrow + vec2(0.0, 9.0)], stroke);
    ui.painter().line_segment([arrow + vec2(6.0, 3.0), arrow + vec2(0.0, 9.0)], stroke);
    let below = rect.with_min_y(rect.top() + 64.0).with_max_y(rect.bottom() - 16.0);
    let mut inside = cell(ui, below, 0.0, rect.width(), below.height(), Layout::top_down(Align::Center));
    inside.spacing_mut().item_spacing.y = 10.0;
    inside.label(RichText::new(tr!("Drop the app's command-line tool here")).size(14.0).color(th().text));
    inside.add(Flat::new(tr!("or choose the file…"), Look::Raised).compact()).clicked()
}

/// The tool that was dropped or chosen: its name, whether the hub can run it, and where it is,
/// with a button to choose another. Returns whether that was clicked.
pub fn chosen_file(ui: &mut Ui, cli: &str, recognized: Option<bool>) -> bool {
    let folder = std::path::Path::new(cli).parent().map(|folder| folder.display().to_string()).unwrap_or_default();
    egui::Frame::new()
        .fill(th().surface)
        .corner_radius(12)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                let center = rect.center();
                match recognized {
                    Some(true) => {
                        ui.painter().circle_filled(center, 15.0, th().wash);
                        paint_check(ui.painter(), center, 11.0, th().jade_text);
                    }
                    Some(false) => {
                        ui.painter().circle_filled(center, 15.0, th().tile_red);
                        ui.painter().text(center, egui::Align2::CENTER_CENTER, "×", FontId::proportional(17.0), th().red_text);
                    }
                    None => {
                        ui.painter().circle_filled(center, 15.0, th().raised);
                        paint_turning(ui, center, 6.5, th().jade_text);
                    }
                }
                let change = Flat::new(tr!("Change…"), Look::Raised).compact();
                let change_width = change.size(ui).x;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.set_max_width(ui.available_width() - change_width - 12.0);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    ui.label(RichText::new(paths::file_name(cli.as_ref())).font(FontId::monospace(BODY_SIZE)).color(th().strong));
                    let (verdict, color) = match recognized {
                        Some(true) => (tr!("It has an mcp command, so the hub can run it."), th().jade_text),
                        Some(false) => (tr!("It has no mcp command: the hub can't run it."), th().red_text),
                        None => (tr!("Looking at it…"), th().muted),
                    };
                    ui.add(egui::Label::new(RichText::new(verdict).size(12.5).color(color)).wrap());
                    ui.label(RichText::new(&folder).font(FontId::monospace(11.5)).color(th().caption)).on_hover_text(cli);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add(change).clicked()).inner
            })
            .inner
        })
        .inner
}

/// A field of a window: its label over it, the field on a fill a shade apart, and a hint under it.
pub fn window_field(ui: &mut Ui, label: &str, value: &mut String, mono: bool, hint: Option<(&str, Color32)>) -> egui::Response {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        let label = ui.label(RichText::new(label).size(12.0).color(th().muted));
        let font = if mono { FontId::monospace(BODY_SIZE) } else { FontId::proportional(BODY_SIZE) };
        let field =
            ui.add(egui::TextEdit::singleline(value).font(font).background_color(th().surface).margin(Margin::symmetric(12, 9)).desired_width(f32::INFINITY));
        let field = field.labelled_by(label.id);
        if let Some((hint, color)) = hint {
            ui.add(egui::Label::new(RichText::new(hint).size(SMALL_SIZE).color(color)).wrap());
        }
        field
    })
    .inner
}

/// The outline of a rounded box in dashes.
fn dashed_rect(painter: &egui::Painter, rect: Rect, radius: f32, stroke: Stroke) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let corners = [
        (pos2(rect.right() - radius, rect.top() + radius), -FRAC_PI_2),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (pos2(rect.left() + radius, rect.bottom() - radius), FRAC_PI_2),
        (pos2(rect.left() + radius, rect.top() + radius), PI),
    ];
    let mut points = vec![pos2(rect.left() + radius, rect.top())];
    for (center, from) in corners {
        for step in 0..=6 {
            let angle = from + FRAC_PI_2 * step as f32 / 6.0;
            points.push(center + radius * vec2(angle.cos(), angle.sin()));
        }
    }
    points.push(points[0]);
    painter.extend(egui::Shape::dashed_line(&points, stroke, 5.0, 4.0));
}

/// The panel's menus, each by what it is the menu of. What opens one and what draws it name it the
/// same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Menu<'a> {
    /// The hub's own, at the top.
    Hub,
    /// The states, and the assistants, to show in the Details.
    States,
    Assistants,
    /// An app's in the Details, by its id.
    App(&'a str),
    /// An assistant's in the overview, by its key.
    Assistant(&'a str),
    /// The assistants there are to add.
    AddAssistant,
}

impl Menu<'_> {
    fn id(self) -> egui::Id {
        egui::Id::new(self)
    }

    pub fn is_open(self, ctx: &egui::Context) -> bool {
        ctx.memory(|memory| memory.is_popup_open(self.id()))
    }

    pub fn open(self, ctx: &egui::Context) {
        ctx.memory_mut(|memory| memory.open_popup(self.id()));
    }

    /// Opens it, or closes it when it is open.
    pub fn toggle(self, ctx: &egui::Context) {
        ctx.memory_mut(|memory| memory.toggle_popup(self.id()));
    }
}

/// A menu, while it is open: `width` wide, with its `pivot` corner at `at`. A click outside it, or
/// Escape, closes it, and so does one in it.
pub struct Popup<'a> {
    pub menu: Menu<'a>,
    /// What screen readers call it: as what opens it.
    pub name: &'a str,
    /// What opens it, whose own click isn't one outside it.
    pub button: &'a egui::Response,
    pub at: Pos2,
    pub pivot: egui::Align2,
    pub width: f32,
    /// Several things can be picked in it: a click in it leaves it open.
    pub stays: bool,
}

impl Popup<'_> {
    pub fn show(self, ui: &Ui, add: impl FnOnce(&mut Ui)) {
        let Popup { menu, name, button, at, pivot, width, stays } = self;
        if !menu.is_open(ui.ctx()) {
            return;
        }
        let id = menu.id();
        let area = egui::Area::new(id).kind(egui::UiKind::Popup).order(egui::Order::Foreground).fixed_pos(at).pivot(pivot);
        let group = id.with("menu group");
        let shown = area.show(ui.ctx(), |ui| {
            egui::Frame::new().fill(th().surface).stroke(Stroke::new(1.0_f32, th().line)).corner_radius(8).inner_margin(Margin::same(4)).show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                let ctx = ui.ctx().clone();
                let height = (ctx.screen_rect().height() - 24.0).max(120.0);
                accessible_group(&ctx, group, egui::accesskit::Role::Menu, name, || scroll_up_to(ui, id.with("scroll"), height, add));
            });
        });
        set_group_bounds(ui.ctx(), group, shown.response.rect);
        let inside = shown.response.contains_pointer();
        let clicked_inside = inside && ui.input(|input| input.pointer.any_click());
        let clicked_outside = button.clicked_elsewhere() && !(stays && inside);
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) || clicked_outside || (clicked_inside && !stays) {
            ui.memory_mut(|memory| memory.close_popup());
        }
    }
}

/// A line of a menu, lit up under the pointer, with a note under it.
pub fn menu_item(ui: &mut Ui, text: &str, color: Color32, note: Option<&str>, enabled: bool) -> egui::Response {
    let words = galley(ui, text, BODY_SIZE, color);
    let height = if note.is_some() { 42.0 } else { 31.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text));
    describe(&response, note.unwrap_or_default());
    let note = note.map(|note| galley(ui, note, 10.5, th().caption));
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), th().button);
    }
    let color = if enabled { color } else { color.gamma_multiply(0.75) };
    match note {
        Some(note) => {
            ui.painter().galley_with_override_text_color(pos2(rect.left() + 12.0, rect.top() + 6.0), words, color);
            ui.painter().galley(pos2(rect.left() + 12.0, rect.bottom() - 6.0 - note.size().y), note, th().caption);
        }
        None => ui.painter().galley_with_override_text_color(pos2(rect.left() + 12.0, rect.center().y - words.size().y / 2.0), words, color),
    }
    response
}

/// A small triangle: pointing down when what it heads is unfolded, right when it is folded.
pub fn paint_fold(painter: &egui::Painter, center: Pos2, open: bool, color: Color32) {
    let points = if open {
        vec![center + vec2(-4.0, -2.0), center + vec2(4.0, -2.0), center + vec2(0.0, 3.0)]
    } else {
        vec![center + vec2(-2.0, -4.0), center + vec2(3.0, 0.0), center + vec2(-2.0, 4.0)]
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Puts what `add` draws, about `height` high, in the middle of what is left of the window.
pub fn in_the_middle(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    ui.add_space(((ui.available_height() - height) / 2.0).max(0.0));
    ui.vertical_centered(add);
}

/// Text in the panel's one font, sized.
pub fn words(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).size(size).color(color)
}

pub fn galley(ui: &Ui, text: &str, size: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(size), color)
}

/// Draws `text` at `at` (its left, vertically centred there), cut short to `width` with an ellipsis.
pub fn paint_text(ui: &Ui, at: Pos2, text: &str, size: f32, color: Color32, width: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let laid = ui.fonts(|fonts| fonts.layout_job(job));
    let rect = Rect::from_min_size(pos2(at.x, at.y - laid.size().y / 2.0), laid.size());
    ui.painter().galley(rect.min, laid, color);
    rect
}

/// A small arc that turns: something under way. Drawn again twenty times a second, which looks
/// smooth and costs little.
pub fn paint_turning(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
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

/// A button at a place of its own, its right edge at `right`, leaving where the rest goes as it is.
pub fn put_button(ui: &mut Ui, right: Pos2, button: Flat, enabled: bool) -> egui::Response {
    let size = button.size(ui);
    let mut place = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(right - vec2(size.x, size.y / 2.0), size)));
    let response = place.add_enabled(enabled, button);
    if !enabled {
        // A button that waits keeps its click from the card under it, and the keyboard passes it by.
        ui.interact(response.rect, response.id.with("waits"), Sense::CLICK);
    }
    response
}

/// A place for one of the things a list shows. What is in it goes by `id`, not by how many things
/// come before it: when the list changes, the focus and a click stay with their thing.
pub fn place_of(ui: &Ui, id: impl std::hash::Hash, rect: Rect) -> Ui {
    let builder = UiBuilder::new().layer_id(ui.layer_id()).max_rect(rect).style(ui.style().clone());
    let mut place = Ui::new(ui.ctx().clone(), ui.id().with(id), builder);
    place.set_clip_rect(ui.clip_rect());
    place
}

/// ⋯, as three dots.
pub fn paint_more(painter: &egui::Painter, center: Pos2, color: Color32) {
    for dx in [-5.0, 0.0, 5.0] {
        painter.circle_filled(center + vec2(dx, 0.0), 1.6, color);
    }
}

/// A heading in small capitals.
pub fn paint_caption(ui: &Ui, at: Pos2, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat { font_id: FontId::proportional(CAPTION_SIZE), color: th().caption, extra_letter_spacing: 1.2, ..Default::default() },
    );
    let laid = ui.fonts(|fonts| fonts.layout_job(job));
    ui.painter().galley(at, laid, th().caption);
}

/// A heading in a menu, in small capitals.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(caption(text));
    });
    ui.add_space(4.0);
}
