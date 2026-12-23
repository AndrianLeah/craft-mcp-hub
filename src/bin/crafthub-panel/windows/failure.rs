//! What went wrong.

use crate::app::Panel;
use crate::jobs::Job;
use crate::lang;
use crate::model::Badge;
use crate::shared::Failure;
use crate::theme::th;
use crate::widgets::{modal, modal_head, window_foot, FootButton, FootNote, Look, FAILURE_WIDTH};
use crafthub::sync::lock;
use eframe::egui::{self, RichText};

impl Panel {
    /// What went wrong, with the fix as the main button when there is one.
    pub fn failure_window(&mut self, ctx: &egui::Context, failure: &Failure, busy: bool) {
        let (mut close, mut fix, mut diagnose) = (false, false, false);
        let shown = modal(ctx, "failure", FAILURE_WIDTH, |ui| {
            close |= modal_head(ui, Some(Badge::Problem), &failure.title, "", true);
            // Why comes from the hub, in English: translated as shown.
            ui.add(egui::Label::new(RichText::new(lang::any(&failure.text)).color(th().text)).wrap());
            let label = tr!("Diagnose");
            let link = failure.app.as_ref().map(|_| FootNote::Link { text: &label, enabled: true, clicked: &mut diagnose });
            let close = FootButton::new(tr!("Close"), Look::Raised, &mut close);
            match &failure.fix {
                Some((label, _)) => window_foot(ui, link, [FootButton::new(label, Look::Primary, &mut fix).enabled(!busy), close]),
                None => window_foot(ui, link, [close]),
            }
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
