//! Diagnose: an app's checks as they come in, what is wrong, and what puts it right.

use crate::app::Panel;
use crate::jobs::Job;
use crate::shared::{DiagnosisView, Note};
use crate::theme::th;
use crate::widgets::{check_line, foot_fits, list_box, modal, modal_head, window_button, window_link, LineMark, Look, DIAGNOSE_WIDTH};
use crate::{lang, model};
use crafthub::doctor::{self, Fix, Mark};
use crafthub::sync::lock;
use eframe::egui::{self, Align, Layout, Margin, RichText};

impl Panel {
    /// Opens an app's diagnosis at once, with its checks waiting, and has the worker run them.
    pub fn diagnose(&mut self, id: &str) {
        let row = lock(&self.shared).rows.iter().find(|row| row.app.id == id).map(|row| (row.app.name.clone(), row.state.is_on()));
        let (name, on) = row.unwrap_or_else(|| (id.to_string(), false));
        lock(&self.shared).diagnosis = Some(DiagnosisView { id: id.to_string(), name, on, planned: doctor::planned(id), checks: Vec::new(), report: None });
        self.send(Job::Diagnose(id.to_string()));
    }

    /// Diagnose: the checks as a list, the fix for what failed in its line, and the full report
    /// one click away.
    pub fn diagnosis_window(&mut self, ctx: &egui::Context, view: &DiagnosisView, busy: bool) {
        let running = view.report.is_none();
        let verdict = model::verdict(view);
        let mut close = false;
        let mut fix_clicked: Option<Job> = None;
        let mut turn_on = false;
        let shown = modal(ctx, "diagnosis", DIAGNOSE_WIDTH, |ui| {
            close |= modal_head(ui, Some(verdict.badge), &verdict.title, &verdict.about, true);
            list_box(ui, |ui| {
                for check in &view.checks {
                    let fix = check.fix.as_ref().filter(|_| model::needs_fixing(view, check)).map(|fix| match fix {
                        Fix::Port(port) => (tr!("Use port {port}", port = port), Job::SetPort(view.id.clone(), *port)),
                        Fix::Restart => (tr!("Restart it"), Job::Restart(view.id.clone())),
                        Fix::TurnOn => (tr!("Add it"), Job::TurnOn(view.id.clone())),
                    });
                    let mark = match check.mark {
                        Mark::Ok => LineMark::Done,
                        Mark::Fail => LineMark::Failed,
                        Mark::Warn | Mark::Unknown => LineMark::Warned,
                        Mark::Off => LineMark::Skipped,
                        Mark::Pending => LineMark::Current,
                    };
                    // What the doctor found comes from the hub, in English: translated as shown.
                    let (name, found) = (lang::any(&check.name), lang::any(&check.found));
                    if check_line(ui, mark, &name, &found, fix.as_ref().map(|(label, _)| label.as_str()), busy) {
                        fix_clicked = fix.map(|(_, job)| job);
                    }
                }
                // While the checks run, the ones still to come: the next is being checked.
                if running {
                    let pending = view.planned.iter().filter(|(topic, name)| !view.checks.iter().any(|check| check.topic == *topic && &check.name == name));
                    for (index, (_, name)) in pending.enumerate() {
                        let (mark, found) = if index == 0 { (LineMark::Current, tr!("checking…")) } else { (LineMark::Waiting, tr!("waiting")) };
                        check_line(ui, mark, &lang::any(name), &found, None, true);
                    }
                }
            });
            if !verdict.advice.is_empty() {
                ui.add(egui::Label::new(RichText::new(&verdict.advice).color(th().text)).wrap());
            }
            if self.show_report {
                if let Some(report) = &view.report {
                    egui::Frame::new().fill(th().window).corner_radius(10).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::both().max_height(220.0).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(report).monospace().size(11.5).color(th().text)).extend());
                        });
                    });
                }
            }
            // The last line: the report's link, and the buttons. An app that is off has Turn on.
            let toggle = if self.show_report { tr!("Hide the full report") } else { tr!("Show the full report") };
            let settled = !running && verdict.to_fix == 0;
            let off = settled && !view.on;
            let buttons = match (settled, off) {
                (true, true) => [tr!("Close"), tr!("Turn on")],
                (true, false) => [tr!("Copy report"), tr!("Close")],
                _ => [tr!("Copy report"), tr!("Check again")],
            };
            let stacked = !foot_fits(ui, &toggle, &[&buttons[0], &buttons[1]]);
            if stacked && ui.add_enabled_ui(!running, |ui| window_link(ui, &toggle)).inner.clicked() {
                self.show_report = !self.show_report;
            }
            ui.horizontal(|ui| {
                if !stacked && ui.add_enabled_ui(!running, |ui| window_link(ui, &toggle)).inner.clicked() {
                    self.show_report = !self.show_report;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if off {
                        turn_on = ui.add_enabled(!busy, window_button(tr!("Turn on"), Look::Primary)).clicked();
                        close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                        return;
                    }
                    if settled {
                        close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                    } else if ui.add_enabled(!running && !busy, window_button(tr!("Check again"), Look::Raised)).clicked() {
                        self.diagnose(&view.id);
                    }
                    if ui.add_enabled(!running, window_button(tr!("Copy report"), Look::Raised)).clicked() {
                        ctx.copy_text(view.report.clone().unwrap_or_default());
                        lock(&self.shared).note = Some(Note::done(tr!("Report copied."), tr!("Paste it wherever you ask for help.")));
                    }
                });
            });
        });
        if turn_on {
            // Turned on, then checked again.
            self.send(Job::TurnOn(view.id.clone()));
            self.diagnose(&view.id);
            return;
        }
        if let Some(job) = fix_clicked {
            // Fixed, then checked again.
            self.send(job);
            self.diagnose(&view.id);
        } else if close || shown.should_close() {
            lock(&self.shared).diagnosis = None;
        }
    }
}
