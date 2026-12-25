//! `crafthub-panel`: the control panel window.
//!
//! The window never waits on anything: a worker thread refreshes what the apps are doing every
//! couple of seconds and runs the actions the buttons ask for, one at a time.
//!
//! It is drawn in the icon's colours, Ink & Jade: solid fills, no shadows or gradients, and egui's
//! own fonts in their one weight, so strong text is ivory rather than heavier. Green means turning
//! something on and nothing else; ivory confirms in a window; red is only for uninstalling.
//!
//! The icon's octopus is the hub: it comes out of the water under the band, and every chat is one of
//! its arms, from the assistant that opened it to the app it uses.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

/// The panel's own text in its language: the English given, translated when the language has it,
/// with the words in braces filled in from the names given after it.
macro_rules! tr {
    ($text:literal) => {
        $crate::lang::text($text)
    };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::lang::fill(&$crate::lang::text($text), &[$((stringify!($name), &$value as &dyn std::fmt::Display)),+])
    };
}

/// The panel's own text with a count in it, in its language: the first text for one, the second for
/// any other number, or the form that language gives the number. The number fills `{n}`; the other
/// words in braces are given after it.
macro_rules! trn {
    ($one:literal, $many:literal, $n:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        let n: usize = $n;
        let text = $crate::lang::counted($one, $many, n);
        $crate::lang::fill(&text, &[("n", &n as &dyn std::fmt::Display) $(, (stringify!($name), &$value as &dyn std::fmt::Display))*])
    }};
}

mod actions;
mod app;
mod arms;
mod band;
mod demo;
mod details;
mod forms;
mod jobs;
mod lang;
mod model;
mod motion;
mod note;
mod octopus;
mod overview;
mod shared;
mod text;
mod theme;
mod water;
mod widgets;
mod windows;
mod words;
mod worker;

#[cfg(test)]
#[path = "../../../tests/common/mod.rs"]
mod testing;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;

use app::{decode_png, Panel};
use eframe::egui;

/// The hub's icon, from the picture built into the program.
fn window_icon() -> Option<egui::IconData> {
    // On macOS the icon sits on the system's icon grid, with a margin, so it is the size of the
    // other apps' icons in the Dock. Elsewhere it is the rounded square Windows and Linux use (the
    // same picture as the largest size in the Windows icon file).
    #[cfg(target_os = "macos")]
    let picture = &include_bytes!("../../../assets/icons/macos/craft-mcp-hub-512.png")[..];
    #[cfg(not(target_os = "macos"))]
    let picture = &include_bytes!("../../../assets/icons/linux/hicolor/256x256/apps/craft-mcp-hub.png")[..];
    let (rgba, width, height) = decode_png(picture)?;
    Some(egui::IconData { rgba, width, height })
}

fn main() {
    let _ = crafthub::access::close_home();
    // `CRAFTHUB_PANEL_SIZE=800x500` opens the window at that size, to take a picture of it small.
    let size = std::env::var("CRAFTHUB_PANEL_SIZE").ok().and_then(|size| {
        let (width, height) = size.split_once('x')?;
        Some([width.parse::<f32>().ok()?, height.parse::<f32>().ok()?])
    });
    // The app id (Wayland) and window class (X11) are the name of the desktop file `crafthub
    // install-app` makes on Linux, so the desktop gives the window that entry's name and icon.
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Craft MCP Hub")
        .with_app_id(crafthub::linuxapp::APP_ID)
        .with_inner_size(size.unwrap_or([1000.0, 804.0]))
        .with_min_inner_size([480.0, 320.0]);
    // The window's own icon: its title bar, the taskbar, the dock.
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let shown = eframe::run_native(crafthub::linuxapp::APP_ID, options, Box::new(|cc| Ok(Box::new(Panel::new(cc)))));
    if let Err(why) = &shown {
        eprintln!("The panel could not be shown: {why}");
    }
    // Its threads may be asking an app's tool what it can do.
    crafthub::proc::exit(i32::from(shown.is_err()))
}
