//! The octopus's arms: for each chat, one to the assistant that opened it and one to the app it uses,
//! in the assistant's colour. Thick, with suckers and a curled tip, while the chat works; thin when
//! it is idle; a dashed line when the app failed.
//!
//! egui fills only shapes that bulge outwards, so an arm is a strip of triangles here. egui smooths
//! the edges of its own shapes and not of these, so the strip has a rim that fades over a pixel.

use eframe::egui::epaint::{Mesh, Shape};
use eframe::egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Stroke, Vec2};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// How a chat holds its app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hold {
    /// The app isn't working.
    Failed,
    /// It used the app recently.
    Idle,
    /// It is working in it.
    Working,
}

impl Hold {
    /// How thick an arm is where it leaves the octopus.
    fn root(self) -> f32 {
        match self {
            Hold::Failed => 2.0,
            Hold::Idle => IDLE_ROOT,
            Hold::Working => WORKING_ROOT,
        }
    }
}

const IDLE_ROOT: f32 = 5.0;
const WORKING_ROOT: f32 = 11.0;
/// Between one root and the next.
const ROOT_GAP: f32 = 1.5;

/// What tells a chat's arms from the others' from one frame to the next: its assistant, its app, and
/// which of the chats between those two it is.
pub type Key = (String, String, usize);

/// A chat on the map.
#[derive(Clone, Debug)]
pub struct Line {
    pub key: Key,
    /// Its assistant and its app, by their places on the map, from the top.
    pub assistant: usize,
    pub app: usize,
    pub hold: Hold,
    pub color: Color32,
}

/// Where the arms are: under the octopus, between the assistants and the apps.
#[derive(Clone, Copy, Debug)]
pub struct Sea {
    /// The octopus's middle.
    pub hub: f32,
    /// The water line, where the arms come out.
    pub level: f32,
    /// How wide the arms are together at their roots, on each side of the middle.
    pub trunk: f32,
    /// The assistants' right edge, and the apps' left one.
    pub left: f32,
    pub right: f32,
}

impl Sea {
    /// Between the assistants, which end at `left`, and the apps, which start at `right`: the octopus
    /// is in the middle, with room on both sides for its arms to spread.
    pub fn between(left: f32, right: f32, level: f32) -> Sea {
        Sea { hub: (left + right) / 2.0, level, trunk: ((right - left) * 0.24).min(47.0), left, right }
    }
}

/// An arm at rest: a curve from the octopus to an assistant (`way` -1) or to an app (`way` 1).
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    /// The chat it is of, in the lines it was made from.
    pub line: usize,
    pub way: f32,
    /// How far its root is from the octopus's middle.
    pub root: f32,
    /// The curve after the root: how far straight down it starts, its handle from the end, and its end.
    lead: f32,
    late: Vec2,
    pub end: Pos2,
    /// The height it has at its end before the next arm's.
    pub room: f32,
    /// How much thinner it is than it would be, when there are many: 1 for not at all.
    pub thin: f32,
}

/// The two arms of each chat. The nearer to the top an arm's end is, the further out its root, so no
/// arm crosses another. `assistant_y` and `app_y` are the middles of the assistants and of the cards.
pub fn curves(lines: &[Line], sea: &Sea, assistant_y: impl Fn(usize) -> f32, app_y: impl Fn(usize) -> f32) -> Vec<Curve> {
    let handle = ((sea.right - sea.left) * 0.26).min(74.0);
    let mut all = Vec::with_capacity(lines.len() * 2);
    for way in [-1.0, 1.0] {
        let to_app = way > 0.0;
        let place = |i: usize| if to_app { (lines[i].app, i) } else { (lines[i].assistant, i) };
        let mut mine: Vec<usize> = (0..lines.len()).collect();
        mine.sort_by_key(|i| place(*i));
        let wide: f32 = mine.iter().map(|i| lines[*i].hold.root() + ROOT_GAP).sum();
        let fit = (sea.trunk / wide.max(1.0)).min(1.0);
        let mut at = 0.0;
        for i in &mine {
            let taken = (lines[*i].hold.root() + ROOT_GAP) * fit;
            let mid = at + taken / 2.0;
            at += taken;
            // Its place among those that end on the same card.
            let together: Vec<usize> = mine.iter().copied().filter(|other| place(*other).0 == place(*i).0).collect();
            let nth = together.iter().position(|other| other == i).unwrap_or(0) as f32 - (together.len() as f32 - 1.0) / 2.0;
            let (most, height) = if to_app { (16.0, 44.0) } else { (13.0, 46.0) };
            let room = (height / (together.len() - 1).max(1) as f32).min(most);
            let end = if to_app {
                pos2(sea.right - 1.0, app_y(lines[*i].app) + nth * room)
            } else {
                pos2(sea.left + 1.0, assistant_y(lines[*i].assistant) + nth * room)
            };
            all.push(Curve {
                line: *i,
                way,
                root: way * (sea.trunk + 3.0 - mid),
                lead: ((end.y - sea.level + UNDER) * 0.72).max(34.0),
                late: vec2(-way * handle, 3.0),
                end,
                room,
                thin: 0.55 + 0.45 * fit,
            });
        }
    }
    all
}

/// The arms start this much above the water line, behind the octopus.
const UNDER: f32 = 10.0;

impl Curve {
    /// Its four points, swaying by up to a few points while the chat works: the root and the end stay
    /// where they are. `sway` is how much of that, from 0 to 1.
    fn through(&self, sea: &Sea, root: f32, clock: f32, phase: f32, sway: f32) -> [Pos2; 4] {
        let from = pos2(sea.hub + root, sea.level - UNDER);
        let at = |speed: f32, after: f32| (clock * speed + phase + after).sin() * sway;
        [from, from + vec2(at(1.1, 0.0) * 7.0, self.lead), self.end + self.late + vec2(at(0.8, 1.0) * 5.0, at(1.3, 0.0) * 7.0), self.end]
    }
}

/// The curve through these four points, as short straight pieces.
fn bent([p0, p1, p2, p3]: [Pos2; 4]) -> Vec<Pos2> {
    let long = p0.distance(p1) + p1.distance(p2) + p2.distance(p3);
    let pieces = (long / 9.0).clamp(16.0, 80.0) as usize;
    (0..=pieces)
        .map(|i| {
            let t = i as f32 / pieces as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            pos2(a * p0.x + b * p1.x + c * p2.x + d * p3.x, a * p0.y + b * p1.y + c * p2.y + d * p3.y)
        })
        .collect()
}

/// The tip goes on from the end of `points`, closing in on itself.
fn curl(points: &mut Vec<Pos2>, radius: f32, way: f32) {
    const PIECES: usize = 22;
    let Some(mut at) = points.last().copied().filter(|_| radius > 0.2) else { return };
    let step = radius * 0.95 * TAU * 0.62 / PIECES as f32;
    let mut heading = if way > 0.0 { 0.0 } else { PI };
    for i in 1..=PIECES {
        heading -= way * step / (radius * (1.0 - 0.74 * i as f32 / PIECES as f32));
        at += vec2(heading.cos(), heading.sin()) * step;
        points.push(at);
    }
}

/// An arm as it is drawn: the line in its middle, and half its width along it.
struct Arm {
    points: Vec<Pos2>,
    /// The way to its side at each point.
    side: Vec<Vec2>,
    half: Vec<f32>,
    /// How far each point is along it.
    run: Vec<f32>,
}

impl Arm {
    /// An arm along `points`, as far as `out` of its length (from 0 to 1), from `root` wide to `tip`.
    /// None when nothing of it would show.
    fn along(points: Vec<Pos2>, out: f32, root: f32, tip: f32) -> Option<Arm> {
        let mut line: Vec<Pos2> = Vec::with_capacity(points.len());
        let mut run: Vec<f32> = Vec::with_capacity(points.len());
        for point in points.into_iter().filter(|point| point.x.is_finite() && point.y.is_finite()) {
            match (line.last(), run.last()) {
                (Some(last), Some(far)) => {
                    let step = last.distance(point);
                    if step > 0.01 {
                        run.push(far + step);
                        line.push(point);
                    }
                }
                _ => {
                    run.push(0.0);
                    line.push(point);
                }
            }
        }
        // Cut where it has got to, between two points.
        let reach = run.last().copied().unwrap_or(0.0) * out.clamp(0.0, 1.0);
        if let Some(i) = run.iter().position(|far| *far > reach + 0.01).filter(|i| *i > 0) {
            let part = (reach - run[i - 1]) / (run[i] - run[i - 1]);
            line[i] = line[i - 1] + (line[i] - line[i - 1]) * part;
            run[i] = reach;
            line.truncate(i + 1);
            run.truncate(i + 1);
        }
        if line.len() < 2 || reach < 1.0 {
            return None;
        }
        let half = run.iter().map(|far| (tip + (root - tip) * (1.0 - far / reach).max(0.0).powf(0.85)) / 2.0).collect();
        let side = (0..line.len())
            .map(|i| {
                let along = (line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)]).normalized();
                vec2(-along.y, along.x)
            })
            .collect();
        Some(Arm { points: line, side, half, run })
    }

    /// The strip: at each point its two edges, each with the rim outside it that fades away.
    /// `pixel` is how wide that is.
    fn strip(&self, color: Color32, pixel: f32) -> Mesh {
        let mut mesh = Mesh::default();
        mesh.reserve_vertices(self.points.len() * 4);
        mesh.reserve_triangles(self.points.len() * 6);
        for (i, point) in self.points.iter().enumerate() {
            let half = self.half[i];
            // Thinner than a pixel, it gets fainter instead.
            let color = if half * 2.0 < pixel { color.gamma_multiply(half * 2.0 / pixel) } else { color };
            let (inner, outer) = ((half - pixel / 2.0).max(0.0), half + pixel / 2.0);
            for (off, color) in [(outer, Color32::TRANSPARENT), (inner, color), (-inner, color), (-outer, Color32::TRANSPARENT)] {
                mesh.colored_vertex(*point + self.side[i] * off, color);
            }
            if i > 0 {
                let (now, before) = (4 * i as u32, 4 * (i as u32 - 1));
                for edge in 0..3 {
                    mesh.add_triangle(before + edge, before + edge + 1, now + edge);
                    mesh.add_triangle(before + edge + 1, now + edge + 1, now + edge);
                }
            }
        }
        mesh
    }

    /// Its suckers, on one side, each with its radius: smaller towards the tip, until they would be
    /// too small to see.
    fn suckers(&self, way: f32) -> Vec<(Pos2, f32)> {
        let mut found = Vec::new();
        let (mut at, mut i) = (5.0, 0);
        while at < self.run[self.run.len() - 1] {
            while i + 2 < self.run.len() && self.run[i + 1] < at {
                i += 1;
            }
            let part = ((at - self.run[i]) / (self.run[i + 1] - self.run[i])).clamp(0.0, 1.0);
            let half = self.half[i] + (self.half[i + 1] - self.half[i]) * part;
            if half < 1.5 {
                break;
            }
            let middle = self.points[i] + (self.points[i + 1] - self.points[i]) * part;
            found.push((middle + self.side[i] * half * 0.4 * way, half * 0.36));
            at += half * 1.5;
        }
        found
    }
}

/// From 0 to 1, slow at both ends.
pub fn ease(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// A chat's arms, from one frame to the next.
struct Held {
    line: Line,
    /// The curves it had last, to the assistant and to the app: where it withdraws from once its chat
    /// is closed.
    curves: Vec<Curve>,
    /// Where its roots are, on their way to where they should be.
    roots: Vec<f32>,
    /// How much it works, and how far it reaches: from 0 to 1.
    work: f32,
    out: f32,
}

/// The movement of the arms: they reach out for a new chat, thicken while it works, and go back into
/// the water when it is closed.
#[derive(Default)]
pub struct Reaching {
    clock: f32,
    held: HashMap<Key, Held>,
    /// Drawn once: the arms of the chats there were when the panel opened don't have to grow.
    begun: bool,
}

/// How long, in seconds, an arm takes to get thick, to reach out, and for its root to move over.
const THICKENS: f32 = 0.7;
const REACHES: f32 = 1.0;
const MOVES_OVER: f32 = 0.25;

impl Reaching {
    /// Goes on by `seconds`, with these chats and their curves. `still`: everything is where it ends
    /// up at once, and nothing sways.
    pub fn step(&mut self, lines: &[Line], curves: &[Curve], seconds: f32, still: bool) {
        let at_once = still || !self.begun;
        self.begun = true;
        if !still {
            self.clock += seconds;
        }
        let towards = |now: f32, to: f32, takes: f32| if at_once { to } else { now + (to - now).clamp(-seconds / takes, seconds / takes) };
        for (i, line) in lines.iter().enumerate() {
            let mine: Vec<Curve> = curves.iter().filter(|curve| curve.line == i).copied().collect();
            let working = if line.hold == Hold::Working { 1.0 } else { 0.0 };
            let held = self.held.entry(line.key.clone()).or_insert_with(|| Held {
                line: line.clone(),
                curves: Vec::new(),
                roots: mine.iter().map(|curve| curve.root).collect(),
                work: working,
                out: 0.0,
            });
            held.line = line.clone();
            held.work = towards(held.work, working, THICKENS);
            held.out = towards(held.out, 1.0, REACHES);
            for (root, curve) in held.roots.iter_mut().zip(&mine) {
                let left = curve.root - *root;
                *root = if at_once || left.abs() < 0.1 { curve.root } else { *root + left * (seconds / MOVES_OVER).min(1.0) };
            }
            held.curves = mine;
        }
        // Those whose chat was closed go back into the water.
        self.held.retain(|key, held| {
            let there = lines.iter().any(|line| line.key == *key);
            if !there {
                held.out = towards(held.out, 0.0, REACHES);
            }
            there || held.out > 0.0
        });
    }

    /// Whether any arm is out.
    pub fn any(&self) -> bool {
        !self.held.is_empty()
    }

    /// Whether anything still moves: a chat works, or an arm is on its way.
    pub fn moves(&self) -> bool {
        self.held.values().any(|held| {
            let settled = held.roots.iter().zip(&held.curves).all(|(root, curve)| *root == curve.root);
            held.work > 0.0 || held.out < 1.0 || !settled
        })
    }

    /// Whether an arm is on its way out or back: quicker than the swaying.
    pub fn reaches(&self) -> bool {
        self.held.values().any(|held| held.out < 1.0)
    }

    /// Draws the arms, inside the painter's clip. Those of the assistant `focus`, when there is one,
    /// stand out from the rest. `paper` is what the suckers show through to.
    pub fn paint(&self, painter: &Painter, sea: &Sea, focus: Option<&str>, paper: Color32, still: bool) {
        let pixel = 1.0 / painter.pixels_per_point();
        let dimmed = |held: &Held| focus.is_some_and(|focus| held.line.key.0 != focus);
        let mut order: Vec<&Held> = self.held.values().collect();
        // Those that stand out over the others, those that work over those that don't.
        order.sort_by(|a, b| (!dimmed(a), a.line.hold, &a.line.key).cmp(&(!dimmed(b), b.line.hold, &b.line.key)));
        for held in order {
            let shows = if dimmed(held) { 0.12 } else { 1.0 };
            let work = ease(held.work);
            for (curve, root) in held.curves.iter().zip(&held.roots) {
                let phase = curve.way * 1.7 + held.line.app as f32 * 1.3 + held.line.assistant as f32 * 2.1;
                let mut points = bent(curve.through(sea, *root, self.clock, phase, if still { 0.0 } else { work }));
                if held.line.hold == Hold::Failed {
                    let stroke = Stroke::new(1.8_f32, held.line.color.gamma_multiply(0.85 * shows));
                    if let Some(arm) = Arm::along(points, ease(held.out), 0.0, 0.0) {
                        painter.extend(Shape::dashed_line(&arm.points, stroke, 5.0, 5.0));
                    }
                    continue;
                }
                curl(&mut points, (4.0 + 2.6 * work).min(curve.room * 0.45), curve.way);
                let thick = (IDLE_ROOT + (WORKING_ROOT - IDLE_ROOT) * work) * curve.thin;
                let Some(arm) = Arm::along(points, ease(held.out), thick, 1.2 + 0.3 * work) else { continue };
                painter.add(arm.strip(held.line.color.gamma_multiply((0.5 + 0.5 * work) * shows), pixel));
                if work > 0.0 {
                    let color = paper.gamma_multiply(work * shows);
                    painter.extend(arm.suckers(curve.way).into_iter().map(|(at, radius)| Shape::circle_filled(at, radius, color)));
                }
            }
        }
    }
}

/// The water's part of the window: where arms can be seen.
pub fn under_water(window: Rect, level: f32, bottom: f32) -> Rect {
    Rect::from_min_max(pos2(window.left(), level), pos2(window.right(), bottom.max(level)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overview::{columns, Room};

    const SEA: Sea = Sea { hub: 438.0, level: 210.0, trunk: 47.0, left: 220.0, right: 656.0 };

    /// The seas there are, from the narrowest map to the widest.
    fn seas() -> Vec<Sea> {
        let between = |width: f32| {
            let (assistants, apps) = columns(Room::of(width), width);
            Sea::between(24.0 + assistants, 24.0 + width - apps, 210.0)
        };
        [560.0, 640.0, 700.0, 849.0, 850.0, 1000.0, 1149.0, 1150.0, 1400.0, 2400.0].map(between).into()
    }

    fn line(assistant: usize, app: usize, nth: usize, hold: Hold) -> Line {
        Line { key: (format!("assistant {assistant}"), format!("app {app}"), nth), assistant, app, hold, color: Color32::from_rgb(0x7B, 0x5C, 0xE0) }
    }

    /// Chats between so many assistants and apps, in the order the map has them: the apps from the
    /// top, one to four chats in each.
    fn crowd(assistants: usize, apps: usize) -> Vec<Line> {
        let holds = [Hold::Working, Hold::Idle, Hold::Working, Hold::Failed];
        (0..apps).flat_map(|app| (0..=app % 4).map(move |chat| line((app * 2 + chat) % assistants, app, chat, holds[(app + chat) % 4]))).collect()
    }

    fn placed(lines: &[Line], sea: &Sea) -> Vec<Curve> {
        curves(lines, sea, |i| 289.0 + i as f32 * 72.0, |i| 288.0 + i as f32 * 68.0)
    }

    /// The arms at rest, without their curls.
    fn drawn(curves: &[Curve], sea: &Sea) -> Vec<Vec<Pos2>> {
        curves.iter().map(|curve| bent(curve.through(sea, curve.root, 0.0, 0.0, 0.0))).collect()
    }

    fn cross(a: &[Pos2], b: &[Pos2]) -> bool {
        let turn = |p: Pos2, q: Pos2, r: Pos2| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
        a.windows(2)
            .any(|s| b.windows(2).any(|t| turn(s[0], s[1], t[0]) * turn(s[0], s[1], t[1]) < 0.0 && turn(t[0], t[1], s[0]) * turn(t[0], t[1], s[1]) < 0.0))
    }

    #[test]
    fn no_arm_crosses_another() {
        for (assistants, apps) in [(1, 1), (3, 5), (5, 14), (7, 9)] {
            for sea in seas() {
                let lines = crowd(assistants, apps);
                let curves = placed(&lines, &sea);
                assert_eq!(curves.len(), lines.len() * 2, "two arms for each chat");
                let arms = drawn(&curves, &sea);
                for (i, a) in arms.iter().enumerate() {
                    for (j, b) in arms.iter().enumerate().skip(i + 1) {
                        assert!(!cross(a, b), "{assistants} assistants, {apps} apps, {sea:?}: {:?} and {:?}", curves[i], curves[j]);
                    }
                }
            }
        }
    }

    /// Every arm leaves from under the octopus, on its own side, and ends on its card, in a place of
    /// its own there.
    #[test]
    fn each_arm_goes_from_the_octopus_to_its_card() {
        let lines = crowd(5, 14);
        let curves = placed(&lines, &SEA);
        for curve in &curves {
            assert!(curve.root * curve.way > 0.0 && curve.root.abs() <= SEA.trunk + 3.0, "{curve:?}");
            let (x, middle) = if curve.way > 0.0 {
                (SEA.right, 288.0 + lines[curve.line].app as f32 * 68.0)
            } else {
                (SEA.left, 289.0 + lines[curve.line].assistant as f32 * 72.0)
            };
            assert!((curve.end.x - x).abs() <= 1.0 && (curve.end.y - middle).abs() <= 23.5, "{curve:?}, on {x}, {middle}");
        }
        for (i, a) in curves.iter().enumerate() {
            assert!(curves[i + 1..].iter().all(|b| a.end.distance(b.end) > 1.0), "{a:?} ends where another does");
        }
    }

    /// Many chats of one assistant in one app, as when it opens one for each thing it does.
    #[test]
    fn many_chats_in_one_app_keep_their_places() {
        let lines: Vec<Line> = (0..30).map(|nth| line(0, 0, nth, Hold::Working)).collect();
        let curves = placed(&lines, &SEA);
        for (i, a) in curves.iter().enumerate() {
            assert!((a.end.y - 288.5).abs() < 24.0 && a.root.abs() <= SEA.trunk + 3.0, "{a:?}");
            assert!(curves[i + 1..].iter().all(|b| a.end.distance(b.end) > 1.0 && (a.root - b.root).abs() > 1.0), "{a:?}");
        }
    }

    /// The strip is a whole shape whatever the arm: also with its end on the water line, above it, or
    /// far below, and when it has only just come out.
    #[test]
    fn an_arm_is_a_whole_shape_wherever_it_goes() {
        for y in [-900.0, 200.0, 210.0, 211.0, 300.0, 4000.0] {
            let lines = [line(0, 0, 0, Hold::Working)];
            for curve in curves(&lines, &SEA, |_| y, |_| y) {
                for out in [0.0, 0.001, 0.02, 0.5, 1.0] {
                    let mut points = bent(curve.through(&SEA, curve.root, 3.0, 1.0, 1.0));
                    curl(&mut points, 6.6, curve.way);
                    let Some(arm) = Arm::along(points, out, 11.0, 1.5) else {
                        assert!(out < 0.02, "nothing to see at {y}, {out} of the way");
                        continue;
                    };
                    let mesh = arm.strip(Color32::RED, 1.0);
                    assert!(mesh.is_valid() && !mesh.is_empty());
                    assert!(mesh.vertices.iter().all(|vertex| vertex.pos.x.is_finite() && vertex.pos.y.is_finite()), "at {y}, {out} of the way");
                    for (at, radius) in arm.suckers(curve.way) {
                        // Inside the arm: nearer to its middle line than the arm is wide there.
                        let off = arm.points.windows(2).map(|ends| {
                            let along = ends[1] - ends[0];
                            let part = ((at - ends[0]).dot(along) / along.length_sq()).clamp(0.0, 1.0);
                            (ends[0] + along * part).distance(at)
                        });
                        let off = off.fold(f32::MAX, f32::min);
                        assert!(off < 5.5 && radius > 0.5 && radius < 2.1, "a sucker of {radius} at {at:?}, {off} from the middle");
                    }
                }
            }
        }
        // With no length at all, or with a place that can't be drawn.
        assert!(Arm::along(vec![pos2(5.0, 5.0); 9], 1.0, 11.0, 1.5).is_none());
        assert!(Arm::along(vec![pos2(f32::NAN, 5.0); 9], 1.0, 11.0, 1.5).is_none());
        assert!(Arm::along(Vec::new(), 1.0, 11.0, 1.5).is_none());
    }

    fn step(reaching: &mut Reaching, lines: &[Line], seconds: f32, still: bool) {
        let curves = placed(lines, &SEA);
        for _ in 0..(seconds * 30.0).ceil() as usize {
            reaching.step(lines, &curves, 1.0 / 30.0, still);
        }
    }

    /// Arms move only while there is a reason to: a chat works, or an arm is on its way.
    #[test]
    fn nothing_moves_once_no_chat_works() {
        let mut reaching = Reaching::default();
        let mut lines = vec![line(0, 0, 0, Hold::Idle), line(1, 1, 0, Hold::Failed)];
        step(&mut reaching, &lines, 0.01, false);
        assert!(!reaching.moves(), "those there from the start don't grow");
        lines[0].hold = Hold::Working;
        step(&mut reaching, &lines, 0.2, false);
        assert!(reaching.moves());
        step(&mut reaching, &lines, 5.0, false);
        assert!(reaching.moves(), "for as long as it works");
        lines[0].hold = Hold::Idle;
        step(&mut reaching, &lines, 2.0, false);
        assert!(!reaching.moves(), "and then it rests");
        // A new chat's arm reaches out for its app.
        lines.push(line(0, 2, 0, Hold::Idle));
        step(&mut reaching, &lines, 0.1, false);
        assert!(reaching.moves());
        step(&mut reaching, &lines, 2.0, false);
        assert!(!reaching.moves());
    }

    /// A chat that is closed, with its card gone too: its arm goes back into the water.
    #[test]
    fn a_closed_chat_s_arm_goes_away() {
        let mut reaching = Reaching::default();
        step(&mut reaching, &crowd(3, 5), 0.2, false);
        let held = reaching.held.len();
        step(&mut reaching, &[], 0.3, false);
        assert!(reaching.held.len() == held && reaching.moves(), "on their way");
        step(&mut reaching, &[], 1.0, false);
        assert!(reaching.held.is_empty() && !reaching.moves());
    }

    /// With less movement asked for, all is where it ends up at once, and nothing sways.
    #[test]
    fn less_movement_is_no_movement() {
        let mut reaching = Reaching::default();
        let lines = crowd(3, 5);
        step(&mut reaching, &lines[..4], 0.01, true);
        step(&mut reaching, &lines, 0.01, true);
        assert!(reaching.held.values().all(|held| held.out == 1.0 && held.roots.iter().zip(&held.curves).all(|(root, curve)| *root == curve.root)));
        assert_eq!(reaching.clock, 0.0);
        step(&mut reaching, &lines[..2], 0.01, true);
        assert_eq!(reaching.held.len(), 2);
    }
}
