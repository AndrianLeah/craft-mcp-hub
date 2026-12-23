//! The note after an action, under either tab: what was done and what to do next, or what went
//! wrong with a way to see why.

use crate::app::Panel;
use crate::shared::{Link, Note, Tone};
use crate::theme::th;
use crate::widgets::{galley, link, paint_check, words};
use crafthub::sync::lock;
use eframe::egui::{self, vec2, Margin, Sense, Ui};
use std::time::{Duration, Instant};

/// How long the note after an action stays, when it isn't about a problem.
const NOTE_SECS: u64 = 8;

impl Panel {
    /// The note after an action, at the bottom for a few seconds; one about a problem stays until
    /// the next, or until it is put away.
    pub fn note(&mut self, ctx: &egui::Context, note: Option<&Note>) {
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
}
