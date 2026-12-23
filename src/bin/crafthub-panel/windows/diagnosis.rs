//! Diagnose: an app's checks as they come in, what is wrong, and what puts it right.

use crate::app::Panel;
use crate::jobs::Job;
use crate::shared::{DiagnosisView, Note};
use crate::theme::th;
use crate::widgets::{check_line, list_box, modal, window_foot, FootButton, FootNote, Head, LineMark, Look, DIAGNOSE_WIDTH};
use crate::{lang, model};
use crafthub::doctor::{self, Fix, Mark};
use crafthub::sync::lock;
use eframe::egui::{self, Margin, RichText};

impl Panel {
    /// Opens an app's diagnosis at once, with its checks waiting, and has the worker run them.
    pub fn diagnose(&mut self, id: &str) {
        {
            let mut shared = lock(&self.shared);
            let row = shared.rows.iter().find(|row| row.app.id == id);
            let (name, on) = row.map_or_else(|| (id.to_string(), false), |row| (row.app.name.clone(), row.state.is_on()));
            let planned = doctor::planned(row.map(|row| &row.app), shared.clients.iter().filter(|client| client.enabled).map(|client| client.name));
            shared.diagnosis = Some(DiagnosisView { id: id.to_string(), name, on, planned, checks: Vec::new(), report: None });
        }
        self.send(Job::Diagnose(id.to_string()));
    }

    /// Diagnose: the checks as a list, the fix for what failed in its line, and the full report
    /// one click away.
    pub fn diagnosis_window(&mut self, ctx: &egui::Context, view: &DiagnosisView, busy: bool) {
        let running = view.report.is_none();
        let verdict = model::verdict(view);
        let mut close = false;
        let mut fix_clicked: Option<Job> = None;
        let (mut turn_on, mut again, mut copy, mut report_clicked) = (false, false, false, false);
        let head = Head { badge: Some(verdict.badge), title: &verdict.title, about: &verdict.about, closable: true };
        let closed = modal(ctx, "diagnosis", DIAGNOSE_WIDTH, &head, |ui| {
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
            // The report's link, and the buttons. An app that is off has Turn on.
            let toggle = if self.show_report { tr!("Hide the full report") } else { tr!("Show the full report") };
            let link = Some(FootNote::Link { text: &toggle, enabled: !running, clicked: &mut report_clicked });
            let close = FootButton::new(tr!("Close"), Look::Raised, &mut close);
            let copy = FootButton::new(tr!("Copy report"), Look::Raised, &mut copy).enabled(!running);
            match (!running && verdict.to_fix == 0, view.on) {
                (true, false) => window_foot(ui, link, [FootButton::new(tr!("Turn on"), Look::Primary, &mut turn_on).enabled(!busy), close]),
                (true, true) => window_foot(ui, link, [close, copy]),
                (false, _) => window_foot(ui, link, [FootButton::new(tr!("Check again"), Look::Raised, &mut again).enabled(!running && !busy), copy]),
            }
        });
        if report_clicked {
            self.show_report = !self.show_report;
        }
        if copy {
            ctx.copy_text(view.report.clone().unwrap_or_default());
            lock(&self.shared).say(Note::done(tr!("Report copied."), tr!("Paste it wherever you ask for help.")));
        }
        let job = if turn_on { Some(Job::TurnOn(view.id.clone())) } else { fix_clicked };
        if again || job.is_some() {
            // Fixed or turned on first, then checked.
            if let Some(job) = job {
                self.send(job);
            }
            self.diagnose(&view.id);
        } else if close || closed {
            lock(&self.shared).diagnosis = None;
        }
    }
}
