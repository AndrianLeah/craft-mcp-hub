//! What went wrong.

use crate::app::Panel;
use crate::jobs::Job;
use crate::lang;
use crate::model::Badge;
use crate::shared::Failure;
use crate::theme::th;
use crate::widgets::{foot_fits, modal, modal_head, window_button, window_link, Look, FAILURE_WIDTH};
use crafthub::sync::lock;
use eframe::egui::{self, Align, Layout, RichText};

impl Panel {
    /// What went wrong, with the fix as the main button when there is one.
    pub fn failure_window(&mut self, ctx: &egui::Context, failure: &Failure) {
        let (mut close, mut fix, mut diagnose) = (false, false, false);
        let shown = modal(ctx, "failure", FAILURE_WIDTH, |ui| {
            close |= modal_head(ui, Some(Badge::Problem), &failure.title, "", true);
            // Why comes from the hub, in English: translated as shown.
            ui.add(egui::Label::new(RichText::new(lang::any(&failure.text)).color(th().text)).wrap());
            let link = if failure.app.is_some() { tr!("Diagnose") } else { String::new() };
            let close_label = tr!("Close");
            let mut buttons: Vec<&str> = failure.fix.iter().map(|(label, _)| label.as_str()).collect();
            buttons.push(&close_label);
            let stacked = !foot_fits(ui, &link, &buttons);
            if stacked && !link.is_empty() {
                diagnose = window_link(ui, &link).clicked();
            }
            ui.horizontal(|ui| {
                if !stacked && !link.is_empty() {
                    diagnose = window_link(ui, &link).clicked();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if let Some((label, _)) = &failure.fix {
                        fix = ui.add(window_button(label, Look::Primary)).clicked();
                    }
                    close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                });
            });
        });
        if fix || diagnose || close || shown.should_close() {
            lock(&self.shared).failure = None;
        }
        if let (true, Some(app), Some((_, port))) = (fix, &failure.app, &failure.fix) {
            self.send(Job::MoveAndTurnOn(app.clone(), *port));
        }
        if let (true, Some(app)) = (diagnose, &failure.app) {
            self.diagnose(app);
        }
    }
}
