//! The panel's colours, taken from the icon: jade, ivory and ink. Two themes: light (ivory print,
//! ivory paper with ink type) and dark (ink print, the other way round). The band at the top is the
//! sky over the octopus's sea: the icon's jade by day, with ink type on it, and a deep green by night,
//! with ivory. The panel follows the system's theme until one is chosen in its ⋯ menu.
//!
//! Green means on, working or the thing to do; amber, that something needs the person; red, that
//! something failed. The AI clients each have a colour of their own, kept away from those three.

use crafthub::clients;
use crafthub::config::Theme;
use eframe::egui::{self, Color32, CornerRadius, Stroke};
use std::cell::Cell;

/// The icon's three colours, the same in both themes.
pub const JADE: Color32 = Color32::from_rgb(0x1B, 0xA5, 0x72);
pub const IVORY: Color32 = Color32::from_rgb(0xEF, 0xE9, 0xDC);
pub const INK: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0C);

/// The colours of one theme, by what they are for.
pub struct Palette {
    /// The band at the top, and what sits on it: the tabs and the quiet buttons, a shade apart.
    pub sky: Color32,
    pub sky_soft: Color32,
    pub sky_soft_hover: Color32,
    /// Words on the band, and its second lines.
    pub on_sky: Color32,
    pub on_sky_soft: Color32,
    /// The dot of what needs the person, on the band.
    pub sky_alert: Color32,
    /// The band's main button, and the words on it.
    pub go: Color32,
    pub go_hover: Color32,
    pub on_go: Color32,
    /// The moon behind the octopus, and the strokes on the water.
    pub moon: Color32,
    pub foam: Color32,
    /// The window's paper.
    pub window: Color32,
    /// Cards, rows and fields: a shade from the paper.
    pub surface: Color32,
    /// The deepest fill: text fields.
    pub deep: Color32,
    /// Menus and what floats over the window.
    pub popup: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    /// A button in a window over the panel: a shade apart from the window's own fill.
    pub raised: Color32,
    pub raised_hover: Color32,
    pub line: Color32,
    pub line_hover: Color32,
    /// Jade as a fill, for the thing to do.
    pub jade: Color32,
    pub jade_hover: Color32,
    /// Jade for words, readable on the paper.
    pub jade_text: Color32,
    /// The dot of something on or working.
    pub on: Color32,
    /// Jade washed into the paper: a quiet button, the update notice.
    pub wash: Color32,
    pub wash_hover: Color32,
    /// The strongest text: names and headings.
    pub strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub caption: Color32,
    /// Needs the person: the dot, and words.
    pub amber: Color32,
    pub amber_text: Color32,
    /// Failed: the dot, and words.
    pub red: Color32,
    pub red_text: Color32,
    pub red_hover: Color32,
    /// A card that needs the person, or that failed.
    pub tile_amber: Color32,
    pub tile_red: Color32,
    /// An empty minute in an activity graph.
    pub empty: Color32,
    pub shadow: Color32,
    /// The note after an action.
    pub toast: Color32,
    pub toast_text: Color32,
}

pub static LIGHT: Palette = Palette {
    sky: JADE,
    sky_soft: Color32::from_rgb(0x17, 0x94, 0x63),
    sky_soft_hover: Color32::from_rgb(0x15, 0x8C, 0x5E),
    on_sky: INK,
    on_sky_soft: Color32::from_rgb(0x0A, 0x30, 0x22),
    sky_alert: Color32::from_rgb(0xA3, 0x2F, 0x2A),
    go: INK,
    go_hover: Color32::from_rgb(0x22, 0x22, 0x24),
    on_go: IVORY,
    moon: Color32::from_rgb(0xCF, 0xE6, 0xD9),
    foam: Color32::from_rgb(0xCD, 0xC4, 0xAF),
    window: IVORY,
    surface: Color32::from_rgb(0xE6, 0xDF, 0xD0),
    deep: Color32::from_rgb(0xF7, 0xF4, 0xEC),
    popup: Color32::from_rgb(0xF6, 0xF2, 0xE9),
    button: Color32::from_rgb(0xD7, 0xCF, 0xBC),
    button_hover: Color32::from_rgb(0xCB, 0xC2, 0xAD),
    raised: Color32::from_rgb(0xD7, 0xCF, 0xBC),
    raised_hover: Color32::from_rgb(0xCB, 0xC2, 0xAD),
    line: Color32::from_rgb(0xD3, 0xCB, 0xB9),
    line_hover: Color32::from_rgb(0xBD, 0xB4, 0xA0),
    jade: JADE,
    jade_hover: Color32::from_rgb(0x17, 0x96, 0x67),
    jade_text: Color32::from_rgb(0x0E, 0x6E, 0x4B),
    on: Color32::from_rgb(0x13, 0x8A, 0x5E),
    wash: Color32::from_rgb(0xCF, 0xE6, 0xD9),
    wash_hover: Color32::from_rgb(0xC0, 0xDE, 0xCD),
    strong: INK,
    text: Color32::from_rgb(0x24, 0x22, 0x1E),
    muted: Color32::from_rgb(0x57, 0x53, 0x49),
    caption: Color32::from_rgb(0x65, 0x60, 0x57),
    amber: Color32::from_rgb(0xB7, 0x79, 0x1F),
    amber_text: Color32::from_rgb(0x85, 0x56, 0x0D),
    red: Color32::from_rgb(0xB2, 0x3A, 0x35),
    red_text: Color32::from_rgb(0x9E, 0x30, 0x2B),
    red_hover: Color32::from_rgb(0xC2, 0x46, 0x3F),
    tile_amber: Color32::from_rgb(0xEE, 0xDF, 0xC0),
    tile_red: Color32::from_rgb(0xEE, 0xD8, 0xCD),
    empty: Color32::from_rgb(0xD3, 0xCB, 0xB9),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 40),
    toast: INK,
    toast_text: IVORY,
};

pub static DARK: Palette = Palette {
    sky: Color32::from_rgb(0x0C, 0x33, 0x25),
    sky_soft: Color32::from_rgb(0x14, 0x46, 0x34),
    sky_soft_hover: Color32::from_rgb(0x1A, 0x55, 0x40),
    on_sky: IVORY,
    on_sky_soft: Color32::from_rgb(0xA9, 0xC2, 0xB2),
    sky_alert: Color32::from_rgb(0xE0, 0x7A, 0x73),
    go: JADE,
    go_hover: Color32::from_rgb(0x22, 0xB5, 0x7E),
    on_go: INK,
    moon: JADE,
    foam: Color32::from_rgb(0x34, 0x32, 0x2D),
    window: Color32::from_rgb(0x12, 0x12, 0x11),
    surface: Color32::from_rgb(0x1C, 0x1B, 0x19),
    deep: Color32::from_rgb(0x0B, 0x0B, 0x0C),
    popup: Color32::from_rgb(0x26, 0x25, 0x22),
    button: Color32::from_rgb(0x2A, 0x29, 0x26),
    button_hover: Color32::from_rgb(0x35, 0x33, 0x2F),
    raised: Color32::from_rgb(0x3A, 0x39, 0x35),
    raised_hover: Color32::from_rgb(0x45, 0x43, 0x3E),
    line: Color32::from_rgb(0x2C, 0x2B, 0x28),
    line_hover: Color32::from_rgb(0x3E, 0x3C, 0x37),
    jade: JADE,
    jade_hover: Color32::from_rgb(0x22, 0xB5, 0x7E),
    jade_text: Color32::from_rgb(0x3C, 0xC4, 0x8F),
    on: JADE,
    wash: Color32::from_rgb(0x12, 0x29, 0x1F),
    wash_hover: Color32::from_rgb(0x16, 0x33, 0x27),
    strong: IVORY,
    text: Color32::from_rgb(0xCF, 0xC9, 0xBC),
    muted: Color32::from_rgb(0xA3, 0x9E, 0x92),
    caption: Color32::from_rgb(0x91, 0x8D, 0x82),
    amber: Color32::from_rgb(0xE3, 0xB3, 0x41),
    amber_text: Color32::from_rgb(0xE3, 0xB3, 0x41),
    red: Color32::from_rgb(0xD9, 0x66, 0x5F),
    red_text: Color32::from_rgb(0xE0, 0x7A, 0x73),
    red_hover: Color32::from_rgb(0xE2, 0x78, 0x71),
    tile_amber: Color32::from_rgb(0x26, 0x21, 0x0F),
    tile_red: Color32::from_rgb(0x2A, 0x17, 0x14),
    empty: Color32::from_rgb(0x2C, 0x2B, 0x28),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 110),
    toast: IVORY,
    toast_text: INK,
};

thread_local! {
    /// Of the thread that draws: the panel has one, and each of its tests its own.
    static DARK_NOW: Cell<bool> = const { Cell::new(false) };
}

/// The colours of the theme the panel is in now.
pub fn th() -> &'static Palette {
    if DARK_NOW.get() {
        &DARK
    } else {
        &LIGHT
    }
}

/// Keeps [`th`] in step with the theme egui draws in: the system's, or the one chosen.
pub fn follow(ctx: &egui::Context) {
    DARK_NOW.set(ctx.theme() == egui::Theme::Dark);
}

/// The theme chosen in the panel, for egui; none is the system's.
pub fn preference(chosen: Option<Theme>) -> egui::ThemePreference {
    match chosen {
        Some(Theme::Light) => egui::ThemePreference::Light,
        Some(Theme::Dark) => egui::ThemePreference::Dark,
        None => egui::ThemePreference::System,
    }
}

/// A colour by its red, green and blue: an app's, as the hub has it.
pub fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The colour an AI client is drawn in, by its id; a neutral one for a client the hub doesn't know.
pub fn client_color(id: Option<&str>) -> Color32 {
    let [r, g, b] = clients::color(id);
    Color32::from_rgb(r, g, b)
}

/// egui's own widgets in a theme's colours: flat, nothing growing under the pointer.
pub fn visuals(palette: &Palette, dark: bool) -> egui::Visuals {
    let widget = |fill: Color32, border: Color32, text: Color32| egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0_f32, border),
        corner_radius: CornerRadius::same(6),
        fg_stroke: Stroke::new(1.0_f32, text),
        expansion: 0.0,
    };
    let p = palette;
    let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.widgets.noninteractive = widget(p.window, p.line, p.text);
    visuals.widgets.inactive = widget(p.button, p.line, p.text);
    visuals.widgets.hovered = widget(p.button_hover, p.line_hover, p.strong);
    visuals.widgets.active = widget(p.button_hover, p.jade_text, p.strong);
    visuals.widgets.open = widget(p.button_hover, p.line, p.text);
    visuals.selection = egui::style::Selection { bg_fill: p.wash, stroke: Stroke::new(1.0_f32, p.jade_text) };
    visuals.hyperlink_color = p.jade_text;
    visuals.faint_bg_color = p.surface;
    visuals.extreme_bg_color = p.deep;
    visuals.code_bg_color = p.button;
    visuals.warn_fg_color = p.amber_text;
    visuals.error_fg_color = p.red_text;
    visuals.panel_fill = p.window;
    visuals.window_fill = p.window;
    visuals.window_stroke = Stroke::new(1.0_f32, p.line);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: p.shadow };
    visuals.window_highlight_topmost = false;
    visuals.indent_has_left_vline = false;
    visuals
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests each draw a panel of their own, side by side: one that changes its theme must leave
    /// the others' as they are.
    #[test]
    fn a_panel_s_theme_is_its_own() {
        let show = |theme| {
            let ctx = egui::Context::default();
            ctx.set_theme(theme);
            follow(&ctx);
        };
        show(egui::ThemePreference::Light);
        std::thread::spawn(move || show(egui::ThemePreference::Dark)).join().unwrap();
        assert_eq!(th().moon, LIGHT.moon);
    }

    /// How far apart two colours are to the eye, from 1 to 21 (WCAG's contrast ratio).
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |colour: Color32| {
            let channel = |value: u8| {
                let value = f32::from(value) / 255.0;
                if value <= 0.039_28 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(colour.r()) + 0.7152 * channel(colour.g()) + 0.0722 * channel(colour.b())
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Every colour words are written in reads at 4.5:1 or more on every fill words sit on, in
    /// both themes: the panel's words are small (11 to 13.5 points) and in a light face.
    #[test]
    fn every_text_colour_reads_on_every_fill_it_sits_on() {
        for (theme, p) in [("light", &LIGHT), ("dark", &DARK)] {
            let words = [
                ("strong", p.strong),
                ("text", p.text),
                ("muted", p.muted),
                ("caption", p.caption),
                ("jade_text", p.jade_text),
                ("amber_text", p.amber_text),
                ("red_text", p.red_text),
            ];
            let fills = [
                ("window", p.window),
                ("surface", p.surface),
                ("popup", p.popup),
                ("deep", p.deep),
                ("wash", p.wash),
                ("tile_amber", p.tile_amber),
                ("tile_red", p.tile_red),
            ];
            for (word, colour) in words {
                for (fill, under) in fills {
                    let ratio = contrast(colour, under);
                    assert!(ratio >= 4.5, "{theme}: {word} on {fill} is {ratio:.2}:1");
                }
            }
            assert!(contrast(p.toast_text, p.toast) >= 4.5, "{theme}: the note after an action");
            for (button, fill) in [("button", p.button), ("raised", p.raised)] {
                assert!(contrast(p.text, fill) >= 4.5, "{theme}: words on a {button}");
            }
            for (word, colour, fill) in [
                ("words on the band", p.on_sky, p.sky),
                ("its second lines", p.on_sky_soft, p.sky),
                ("words on its tabs and buttons", p.on_sky, p.sky_soft),
                ("the same under the pointer", p.on_sky, p.sky_soft_hover),
                ("words on its main button", p.on_go, p.go),
                ("those under the pointer", p.on_go, p.go_hover),
                ("the open tab", INK, IVORY),
            ] {
                let ratio = contrast(colour, fill);
                assert!(ratio >= 4.5, "{theme}: {word} are {ratio:.2}:1");
            }
            assert!(contrast(p.moon, p.sky) >= 2.0, "{theme}: the moon shows on the sky");
        }
    }
}
