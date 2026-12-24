//! The octopus from one frame to the next: where it is, how far it is out of the water, where it
//! looks and what its arms hold. The band above it and the map under it are drawn first, then it goes
//! over both.

use crate::app::Now;
use crate::arms::Reaching;
use crate::overview::{columns, Room};
use crate::theme::th;
use crate::water::{Gaze, Water};
use eframe::egui::{self, vec2, LayerId, Pos2, Vec2, ViewportInfo};
use std::time::Duration;

/// How often the panel is drawn while arms sway or the eye turns, as for all that goes on for long: they
/// are slow, and at the screen's full rate they would keep the processor busy for nothing. And while the
/// octopus dives, or an arm reaches out: quick, and soon over.
const SLOW: Duration = Duration::from_millis(50);
const QUICK: Duration = Duration::from_millis(33);
/// How long, in seconds, it takes to dive, or to come up.
const DIVES: f32 = 0.22;

/// How the window is laid out, for one frame: worked out once, so the band and what is under it agree.
pub struct Fit {
    pub room: Room,
    /// The margin at the left and at the right.
    pub side: f32,
    /// The Details are open.
    pub details: bool,
    /// The overview shows its map, and the arms come down to it.
    pub map: bool,
    /// The apps are still looked for, or none is set up yet: the octopus is by the words.
    pub starting: bool,
    /// The numbers go under the words.
    pub stacked: bool,
    /// A low window, where the apps need the height more than the band does; and one so low that the
    /// octopus stays under water, its arms alone coming out.
    pub low: bool,
    pub lowest: bool,
    /// The octopus's middle, which the map moves a little when it has no scroll bar, and its head's
    /// width where there is room for it.
    pub hub: f32,
    pub head: Option<f32>,
}

impl Fit {
    pub fn of(now: &Now, details: bool, window: Vec2) -> Fit {
        let side = if window.x < 600.0 { 16.0 } else { 24.0 };
        // As with a scroll bar: whether there is one is known only once the map is laid out.
        let width = window.x - 2.0 * side - SCROLL_BAR;
        let room = Room::of(width);
        let details = details && now.loaded && now.has_details;
        let starting = !now.loaded || !now.has_apps || now.first_run;
        let stacked = window.x - 2.0 * side < 760.0;
        let (low, lowest) = (window.y < 560.0, window.y < 420.0);
        let small = room == Room::Small;
        let (hub, head) = if starting {
            (window.x - 170.0, (!small).then_some(150.0))
        } else if small {
            (window.x - 92.0, (!low).then_some(96.0))
        } else {
            let (assistants, apps) = columns(room, width);
            let width = if low {
                76.0
            } else if stacked {
                96.0
            } else {
                112.0
            };
            (side + assistants + (window.x - 2.0 * side - SCROLL_BAR - assistants - apps) / 2.0, Some(width))
        };
        Fit { room, side, details, map: !details && !starting && !small, starting, stacked, low, lowest, hub, head: head.filter(|_| !lowest) }
    }
}

/// The scroll bar's width, with the margin that keeps the cards off it.
pub const SCROLL_BAR: f32 = 10.0;

pub struct Octopus {
    /// The water line: the band's lower edge.
    pub level: f32,
    pub hub: f32,
    /// How much of it is out of the water, from 0 to 1.
    out: f32,
    gaze: Gaze,
    pub reaching: Reaching,
    /// How wide its arms are at their roots, each side of its middle, when it has any out.
    pub arms: Option<f32>,
    /// What needs the person, on the map or in the list: it looks there.
    pub sees: Option<Pos2>,
    /// The seconds since the last frame, for what moves in this one.
    pub seconds: f32,
    /// The person asked the system for less movement.
    pub still: bool,
    begun: bool,
    picture: Option<egui::TextureHandle>,
}

impl Octopus {
    pub fn new(picture: Option<egui::TextureHandle>) -> Octopus {
        Octopus {
            level: 0.0,
            hub: 0.0,
            out: 0.0,
            gaze: Gaze::default(),
            reaching: Reaching::default(),
            arms: None,
            sees: None,
            seconds: 0.0,
            still: false,
            begun: false,
            picture,
        }
    }

    /// The start of a frame: it dives when the Details open, and comes up again after them.
    pub fn begin(&mut self, ctx: &egui::Context, fit: &Fit) {
        // Not the time since the last frame when nothing moved for a while: movement starts gently.
        self.seconds = ctx.input(|input| input.unstable_dt).clamp(0.0, 0.1);
        let out = if fit.details || fit.head.is_none() { 0.0 } else { 1.0 };
        let step = self.seconds / DIVES;
        self.out = if self.still || !self.begun { out } else { self.out + (out - self.out).clamp(-step, step) };
        self.begun = true;
        (self.hub, self.arms, self.sees) = (fit.hub, None, None);
    }

    /// How much of it is out of the water, slow at both ends.
    pub fn risen(&self) -> f32 {
        crate::arms::ease(self.out)
    }

    /// The end of a frame: draws it, and asks for the next one while something moves.
    pub fn paint(&mut self, ctx: &egui::Context, fit: &Fit, now: &Now) {
        let asleep = !fit.starting && now.overview.in_use.is_empty();
        let eye = fit.head.map(|width| Water::eye(self.level, self.hub, width));
        let at = match (eye, ctx.pointer_hover_pos().or(self.sees)) {
            _ if !now.loaded && !self.still => vec2((ctx.input(|input| input.time) as f32 * 1.3).sin() * 0.9, -0.25),
            (Some(eye), Some(point)) => Gaze::towards(eye, point),
            _ => Vec2::ZERO,
        };
        let turns = self.gaze.step(at, asleep, self.seconds, self.still) && fit.head.is_some();
        let sways = fit.map && self.reaching.moves();
        let water = Water {
            level: self.level,
            hub: self.hub,
            head: fit.head,
            out: self.risen(),
            arms: self.arms,
            foam: if fit.lowest { 1 } else { 2 },
            gaze: &self.gaze,
            blinks: sways && !self.still,
            picture: self.picture.as_ref(),
        };
        water.paint(&ctx.layer_painter(LayerId::background()), ctx.screen_rect(), th());
        let dives = self.out > 0.0 && self.out < 1.0;
        let seen = ctx.input(|input| !minimised(input.viewport()));
        if (turns || sways || dives) && !self.still && seen {
            ctx.request_repaint_after(if dives || (fit.map && self.reaching.reaches()) { QUICK } else { SLOW });
        }
    }
}

fn minimised(window: &ViewportInfo) -> bool {
    window.minimized == Some(true)
}
