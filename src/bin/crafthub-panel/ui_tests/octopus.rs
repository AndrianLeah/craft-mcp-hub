//! The octopus at the water line: its arms come out of the water and reach the cards, it covers no
//! words, it dives when the Details open, and it rests when nobody works.

use super::*;
use crate::theme::th;
use eframe::egui::epaint::Shape;
use eframe::egui::Color32;

/// The arms drawn in the last frame, apart from the dashed ones: where each can be seen, and the
/// points of its two edges, from the root to the tip.
fn arms(driver: &Driver) -> Vec<(Rect, Vec<Pos2>)> {
    let arms = driver.shapes.iter().filter_map(|drawn| match &drawn.shape {
        // Its rim is drawn first, and that is transparent; the water's edge starts with the band's colour.
        Shape::Mesh(mesh) if mesh.vertices.first().is_some_and(|vertex| vertex.color == Color32::TRANSPARENT) => {
            Some((drawn.clip_rect, mesh.vertices.iter().map(|vertex| vertex.pos).collect()))
        }
        _ => None,
    });
    arms.collect()
}

/// What can be seen of the moon and of the octopus's head.
fn head(driver: &Driver) -> Vec<Rect> {
    let head = driver.shapes.iter().filter_map(|drawn| match &drawn.shape {
        Shape::Circle(moon) if moon.fill == th().moon && moon.radius > 20.0 => {
            Some(Rect::from_center_size(moon.center, vec2(moon.radius, moon.radius) * 2.0).intersect(drawn.clip_rect))
        }
        // The one large picture in the panel: the other is the header's small icon.
        Shape::Mesh(picture) if picture.texture_id != egui::TextureId::default() && picture.calc_bounds().width() > 60.0 => {
            Some(picture.calc_bounds().intersect(drawn.clip_rect))
        }
        _ => None,
    });
    head.filter(|rect| rect.is_positive()).collect()
}

/// Every chat has its two arms, from under the octopus: they start at the water line, never cover the
/// band or the notice at the foot, and stay there while the cards are scrolled.
#[test]
fn the_arms_come_out_of_the_water() {
    for scene in [Scene::Main, Scene::Many, Scene::ClientsMany, Scene::FeedbackDone] {
        for (width, height) in [(640.0, 800.0), (860.0, 480.0), (1000.0, 380.0), (1400.0, 900.0)] {
            let mut panel = Driver::new(scene, width, height);
            for scrolled in [0.0, -140.0] {
                let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, scrolled), modifiers: Default::default() };
                panel.frame(vec![egui::Event::PointerMoved(pos2(width / 2.0, height - 100.0)), wheel]);
                panel.settle();
                let level = panel.panel.octopus.level;
                let arms = arms(&panel);
                assert!(arms.len() >= 6 && arms.len().is_multiple_of(2), "{scene:?} at {width}×{height}: {} arms", arms.len());
                let notice = panel.bounds(Role::Label, &tr!("Craft MCP Hub {version} is available", version = "0.7.0")).expect("the notice");
                for (seen, points) in &arms {
                    assert_eq!(seen.top(), level, "{scene:?} at {width}×{height}: an arm is cut where it leaves the water");
                    assert!(f64::from(seen.bottom()) < notice.y0, "{scene:?} at {width}×{height}: an arm covers the notice");
                    assert!(
                        points[0].y < level && (points[0].x - panel.panel.octopus.hub).abs() < 56.0,
                        "{scene:?} at {width}×{height}: an arm starts at {:?}",
                        points[0]
                    );
                }
            }
        }
    }
}

/// Each app in use has an arm that ends at its card.
#[test]
fn an_arm_reaches_each_app_in_use() {
    let panel = Driver::new(Scene::Main, 1000.0, 900.0);
    let tips: Vec<Pos2> = arms(&panel).into_iter().filter_map(|(_, points)| points.last().copied()).collect();
    for app in ["PhotoCraft", "FigCraft", "SolidCraft", "WordCraft"] {
        let card = panel.bounds(Role::Button, app).unwrap_or_else(|| panic!("{app} is on the map"));
        let ends = |tip: &Pos2| (f64::from(tip.x) - card.x0).abs() < 8.0 && f64::from(tip.y) > card.y0 && f64::from(tip.y) < card.y1;
        assert!(tips.iter().any(ends), "{app}'s card is at {card:?}, the arms end at {tips:?}");
    }
}

/// The octopus covers no words and nothing to click, whatever there is to say and however long it is.
fn the_octopus_covers_nothing() {
    // Those with a window over them have one of these under it.
    for scene in Scene::EVERY.iter().copied().filter(|scene| looks::open_in(*scene).is_none()) {
        for width in [480.0, 600.0, 640.0, 800.0, 860.0, 1000.0] {
            // A low window, and one with all the height the band can use. The lowest has no octopus.
            for height in [430.0, 570.0] {
                let panel = Driver::new(scene, width, height);
                let head = head(&panel);
                for node in panel.panel_widgets() {
                    let Some((what, bounds)) = Driver::name(node).zip(node.bounds()) else { continue };
                    let bounds = Rect::from_min_max(pos2(bounds.x0 as f32, bounds.y0 as f32), pos2(bounds.x1 as f32, bounds.y1 as f32));
                    let level = panel.panel.octopus.level;
                    // What is scrolled out of sight isn't covered.
                    if bounds.center().y < level {
                        assert!(
                            !head.iter().any(|rect| rect.intersects(bounds.shrink(1.0))),
                            "{scene:?} at {width}×{height}: {what:?} at {bounds:?} is under {head:?}"
                        );
                        assert!(bounds.bottom() <= level - 5.0, "{scene:?} at {width}×{height}: {what:?} at {bounds:?} is in the water, at {level}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_octopus_covers_no_words() {
    the_octopus_covers_nothing();
}

#[test]
fn the_octopus_covers_no_words_in_italian() {
    alone("octopus::the_octopus_covers_no_words_in_italian", "it", the_octopus_covers_nothing);
}

/// The Details need the height more than the octopus does: it dives when they open, and comes back.
/// With less movement asked for, it does so at once.
#[test]
fn the_octopus_dives_when_the_details_open() {
    for still in [false, true] {
        let mut panel = Driver::with(Scene::Main, 1000.0, 800.0, |panel| panel.still.store(still, std::sync::atomic::Ordering::Relaxed));
        let level = panel.panel.octopus.level;
        assert_eq!(head(&panel).len(), 2, "the moon and the head");
        let details = panel.find(Role::Button, "Details").or(panel.find(Role::Tab, "Details")).expect("the tab");
        panel.press(details);
        panel.frame(Vec::new());
        assert_eq!(head(&panel).is_empty(), still, "on its way down, or there at once");
        panel.frames(20);
        assert!(head(&panel).is_empty() && arms(&panel).is_empty());
        assert!(panel.panel.octopus.level < level - 40.0, "{} from {level}", panel.panel.octopus.level);
        let overview = panel.find(Role::Button, "Overview").or(panel.find(Role::Tab, "Overview")).expect("the tab");
        panel.press(overview);
        panel.frames(20);
        assert_eq!((head(&panel).len(), panel.panel.octopus.level), (2, level));
    }
}

/// While chats work the arms sway, drawn about twenty times a second. When nobody works, or with less
/// movement asked for, nothing is drawn until something happens.
#[test]
fn the_octopus_rests_when_nobody_works() {
    let mut panel = Driver::new(Scene::Main, 1000.0, 800.0);
    panel.frames(60);
    assert!((25..=60).contains(&panel.waits.as_millis()), "waits {:?}", panel.waits);
    let before = arms(&panel);
    panel.frames(30);
    assert!(before != arms(&panel), "the arms sway");
    for (scene, still) in [(Scene::Quiet, false), (Scene::Main, true)] {
        let mut panel = Driver::with(scene, 1000.0, 800.0, |panel| panel.still.store(still, std::sync::atomic::Ordering::Relaxed));
        panel.frames(120);
        assert!(panel.waits.as_secs() >= 1, "{scene:?} waits {:?}", panel.waits);
        let before = arms(&panel);
        panel.frames(30);
        assert!(before == arms(&panel), "{scene:?} keeps still");
    }
}
