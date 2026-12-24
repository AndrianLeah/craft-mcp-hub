//! The water line under the band, and the octopus in it: its head comes out in front of the moon, and
//! its eye says what is going on. It looks at the pointer, or at what needs the person; it is shut
//! when nobody uses the apps.

use crate::theme::{Palette, INK, IVORY};
use eframe::egui::epaint::{Mesh, Shape};
use eframe::egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke, TextureHandle, Vec2};
use std::f32::consts::TAU;

/// The head's height for its width.
const TALL: f32 = 230.0 / 300.0;

/// How much of the head's height is above the water.
pub fn head_height(width: f32) -> f32 {
    width * TALL
}

/// How far the head and the moon behind it reach to the left and to the right of its middle.
pub fn head_reach(width: f32) -> (f32, f32) {
    (width * 0.34, width * 0.74)
}

/// The band's lower edge at `x`: small waves over `level`, calm for `around` each side of the octopus.
fn edge(x: f32, level: f32, calm: Option<(f32, f32)>) -> f32 {
    let rise = 3.6 * (x / 52.0).sin() + 1.8 * (x / 21.0 + 1.0).sin();
    let part = calm.map_or(1.0, |(middle, around)| (((x - middle).abs() - around) / 70.0).clamp(0.0, 1.0));
    level + rise * part * part * (3.0 - 2.0 * part)
}

/// How high the highest wave is.
const WAVE: f32 = 5.4;

/// Where the octopus looks, and how open its eye is, on the way to where they should be.
pub struct Gaze {
    /// From -1 to 1 each way: left to right, up to down.
    at: Vec2,
    open: f32,
    clock: f32,
}

impl Default for Gaze {
    fn default() -> Gaze {
        Gaze { at: Vec2::ZERO, open: 1.0, clock: 0.0 }
    }
}

impl Gaze {
    /// Goes on by `seconds` towards looking at `at`, or to sleep. Returns whether it is still on its
    /// way. `still`: it is there at once.
    pub fn step(&mut self, at: Vec2, asleep: bool, seconds: f32, still: bool) -> bool {
        self.clock += seconds;
        let (at, open) = if asleep { (vec2(0.0, 0.6), 0.0) } else { (at, 1.0) };
        let part = if still { 1.0 } else { (seconds * 7.0).min(1.0) };
        self.at += (at - self.at) * part;
        self.open += (open - self.open) * part;
        if (at - self.at).length() < 0.01 && (open - self.open).abs() < 0.01 {
            (self.at, self.open) = (at, open);
            return false;
        }
        true
    }

    /// The way from the eye to a point, as somewhere to look: the nearer, the less it turns.
    pub fn towards(eye: Pos2, point: Pos2) -> Vec2 {
        let way = point - eye;
        way / way.length().max(60.0)
    }
}

/// What there is to draw at the water line.
pub struct Water<'a> {
    pub level: f32,
    /// The octopus's middle, and its head's width when it shows.
    pub hub: f32,
    pub head: Option<f32>,
    /// How much of the head is out of the water: 0 when it has dived, 1 when it is all out.
    pub out: f32,
    /// How wide the arms are at their roots, each side of the middle, when there are any.
    pub arms: Option<f32>,
    /// Rows of strokes on the water: fewer in a low window.
    pub foam: usize,
    pub gaze: &'a Gaze,
    /// The eye blinks now and then, while something else moves too.
    pub blinks: bool,
    pub picture: Option<&'a TextureHandle>,
}

impl Water<'_> {
    /// Where the eye is.
    pub fn eye(level: f32, hub: f32, width: f32) -> Pos2 {
        let scale = width / 300.0;
        pos2(hub - width * 0.29 + 115.0 * scale, level - head_height(width) + 1.5 + 197.4 * scale)
    }

    /// Draws it over the band and the map, across the `window`.
    pub fn paint(&self, painter: &Painter, window: Rect, palette: &Palette) {
        let around = self.head.map_or(62.0, |width| (width * 0.75).max(62.0));
        let calm = (self.head.is_some() || self.arms.is_some()).then_some((self.hub, around));
        self.waves(painter, window, calm, palette);
        if let Some(width) = self.head.filter(|_| self.out > 0.0) {
            self.octopus(painter, window, width, palette);
        }
        self.strokes(painter, window, calm, palette);
        // Rings where the arms come out.
        if let Some(trunk) = self.arms {
            for (wide, down, deep) in [(trunk + 12.0, 1.5, 4.5), (trunk + 26.0, 4.0, 7.5)] {
                painter.add(sagging(pos2(self.hub - wide, self.level + down), 2.0 * wide, deep, Stroke::new(1.8_f32, palette.window)));
            }
        }
    }

    /// The band's edge. The band itself ends straight, at the water line.
    fn waves(&self, painter: &Painter, window: Rect, calm: Option<(f32, f32)>, palette: &Palette) {
        let top = self.level - WAVE - 1.0;
        painter.rect_filled(Rect::from_min_max(pos2(window.left(), top), pos2(window.right(), self.level)), CornerRadius::ZERO, palette.window);
        let pixel = 1.0 / painter.pixels_per_point();
        let mut mesh = Mesh::default();
        let pieces = (window.width() / 6.0).ceil().max(1.0) as u32;
        for i in 0..=pieces {
            let x = window.left() + window.width() * i as f32 / pieces as f32;
            let y = edge(x, self.level, calm);
            mesh.colored_vertex(pos2(x, top - 1.0), palette.sky);
            mesh.colored_vertex(pos2(x, y - pixel / 2.0), palette.sky);
            mesh.colored_vertex(pos2(x, y + pixel / 2.0), Color32::TRANSPARENT);
            if i > 0 {
                let (now, before) = (3 * i, 3 * (i - 1));
                for row in 0..2 {
                    mesh.add_triangle(before + row, before + row + 1, now + row);
                    mesh.add_triangle(before + row + 1, now + row + 1, now + row);
                }
            }
        }
        painter.add(mesh);
    }

    /// The moon and the head, cut at the water line.
    fn octopus(&self, painter: &Painter, window: Rect, width: f32, palette: &Palette) {
        let above = painter.with_clip_rect(Rect::from_min_max(window.min, pos2(window.right(), self.level)).intersect(painter.clip_rect()));
        let (tall, sunk) = (head_height(width), (1.0 - self.out) * width);
        above.circle_filled(pos2(self.hub + width * 0.2, self.level - tall * 0.3 + sunk), width * 0.53, palette.moon);
        let Some(picture) = self.picture else { return };
        let corner = pos2(self.hub - width * 0.29, self.level - tall + 1.5 + sunk);
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        above.image(picture.id(), Rect::from_min_size(corner, vec2(width, tall)), whole, Color32::WHITE);
        // The eye, a little turned: the white, and the pupil, a bar as a real octopus has.
        let scale = width / 300.0;
        let eye = Water::eye(self.level, self.hub, width) + vec2(0.0, sunk);
        let turned = |x: f32, y: f32| {
            let (sin, cos) = (-0.13_f32).sin_cos();
            eye + vec2(x * cos - y * sin, x * sin + y * cos) * scale
        };
        let white = (0..32).map(|i| (i as f32 / 32.0 * TAU).sin_cos()).map(|(sin, cos)| turned(18.5 * cos, 14.0 * sin)).collect();
        above.add(Shape::convex_polygon(white, IVORY, Stroke::NONE));
        let blink = self.blinks && self.gaze.clock % 5.3 > 5.14;
        let open = if blink { self.gaze.open.min(0.06) } else { self.gaze.open };
        let (x, y) = (self.gaze.at.x * 5.0, self.gaze.at.y * 4.0 * open);
        let (long, high) = (16.5, 4.3 * open + 0.9);
        let pupil = (0..=12)
            .map(|i| (-90.0 + i as f32 * 15.0, 1.0))
            .chain((0..=12).map(|i| (90.0 + i as f32 * 15.0, -1.0)))
            .map(|(degrees, way): (f32, f32)| {
                let (sin, cos) = degrees.to_radians().sin_cos();
                turned(x + way * (long - high) + high * cos, y + high * sin)
            })
            .collect();
        above.add(Shape::convex_polygon(pupil, INK, Stroke::NONE));
    }

    /// Short strokes on the water, away from the arms.
    fn strokes(&self, painter: &Painter, window: Rect, calm: Option<(f32, f32)>, palette: &Palette) {
        let stroke = Stroke::new(1.6_f32, palette.foam);
        let mut seed: u32 = 5;
        let mut any = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65_536.0
        };
        for row in 0..self.foam {
            let mut x = window.left() - 14.0 + row as f32 * 30.0;
            while x < window.right() {
                let long = 16.0 + any() * 22.0;
                if self.arms.is_none() || (x + long / 2.0 - self.hub).abs() > 84.0 {
                    let y = edge(x, self.level, calm) + 9.0 + row as f32 * 8.0;
                    painter.add(sagging(pos2(x, y), long, 1.3, stroke));
                }
                x += long + 40.0 + any() * 60.0;
            }
        }
    }
}

/// A line from `from` to the point `long` to its right, sagging by `deep` in the middle.
fn sagging(from: Pos2, long: f32, deep: f32, stroke: Stroke) -> Shape {
    const PIECES: usize = 12;
    let points = (0..=PIECES)
        .map(|i| {
            let part = i as f32 / PIECES as f32;
            from + vec2(long * part, deep * 4.0 * part * (1.0 - part))
        })
        .collect();
    Shape::line(points, stroke)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The waves stay small, and the water is flat where the arms and the head come out of it.
    #[test]
    fn the_water_is_calm_around_the_octopus() {
        for x in 0..2000 {
            let x = x as f32;
            let y = edge(x, 200.0, Some((438.0, 84.0)));
            assert!((y - 200.0).abs() <= WAVE, "{y} at {x}");
            assert!((x - 438.0).abs() > 84.0 || y == 200.0, "{y} at {x}");
        }
    }

    /// The eye gets to where it looks and rests there, open or shut, and never leaves its place.
    #[test]
    fn the_eye_comes_to_rest() {
        let mut gaze = Gaze::default();
        for (at, asleep) in [(vec2(1.0, 0.0), false), (vec2(0.0, 0.0), true), (Gaze::towards(Pos2::ZERO, pos2(-3000.0, 900.0)), false)] {
            let steps = (0..300).take_while(|_| gaze.step(at, asleep, 1.0 / 30.0, false)).count();
            assert!((2..60).contains(&steps), "{steps} steps to {at:?}");
            assert!(gaze.at.length() <= 1.0 && (0.0..=1.0).contains(&gaze.open));
            assert_eq!(gaze.open, if asleep { 0.0 } else { 1.0 });
        }
        assert!(!gaze.step(vec2(1.0, 0.0), false, 1.0 / 30.0, true), "there at once");
        assert_eq!(Gaze::towards(pos2(5.0, 5.0), pos2(5.0, 5.0)), Vec2::ZERO);
    }
}
