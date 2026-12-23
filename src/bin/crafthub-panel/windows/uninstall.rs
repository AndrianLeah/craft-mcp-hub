//! Uninstalling the hub: first what it will do, then how far along it is, then what it did.

use crate::app::Panel;
use crate::jobs::Job;
use crate::lang;
use crate::model::Badge;
use crate::shared::Uninstalling;
use crate::text::{and_list, sentence};
use crate::theme::th;
use crate::widgets::{foot_fits, left_to_do, list_box, modal, modal_head, step_line, window_button, LineMark, Look, WINDOW_WIDTH};
use crafthub::sync::lock;
use crafthub::uninstall::{Stage, Summary};
use eframe::egui::{self, Align, Layout, RichText, Ui};

/// What uninstalling will do, in the three parts it does it in, as they read before it begins.
fn steps_of(summary: &Summary) -> Vec<(Stage, String)> {
    let mut steps = Vec::new();
    if summary.apps > 0 {
        let step = match (summary.apps, summary.clients.as_slice()) {
            (1, []) => tr!("Turn off your app"),
            (n, []) => tr!("Turn off your {n} apps", n = n),
            (1, clients) => tr!("Turn off your app and take it out of {clients}", clients = and_list(clients)),
            (n, clients) => tr!("Turn off your {n} apps and take them out of {clients}", n = n, clients = and_list(clients)),
        };
        steps.push((Stage::Apps, step));
    }
    if summary.programs {
        steps.push((Stage::Programs, tr!("Delete the Craft MCP Hub app and its programs")));
    }
    if summary.data {
        steps.push((Stage::Data, tr!("Delete its settings, logs and downloaded tools")));
    }
    steps
}

/// A part of uninstalling as it reads while it is under way, once done, and before.
fn stage_words(stage: Stage, apps: usize) -> [String; 3] {
    match (stage, apps) {
        (Stage::Apps, 1) => [
            tr!("Turning off your app and taking it out of your assistants…"),
            tr!("Turned off your app and took it out of your assistants"),
            tr!("Turn off your app and take it out of your assistants"),
        ],
        (Stage::Apps, n) => [
            tr!("Turning off your {n} apps and taking them out of your assistants…", n = n),
            tr!("Turned off your {n} apps and took them out of your assistants", n = n),
            tr!("Turn off your {n} apps and take them out of your assistants", n = n),
        ],
        (Stage::Programs, _) => [tr!("Deleting the app and its programs…"), tr!("Deleted the app and its programs"), tr!("Delete the app and its programs")],
        (Stage::Data, _) => [
            tr!("Deleting its settings, logs and downloaded tools…"),
            tr!("Deleted its settings, logs and downloaded tools"),
            tr!("Delete its settings, logs and downloaded tools"),
        ],
    }
}

/// Uninstalling under way, then what it did.
pub fn progress_window(ctx: &egui::Context, progress: &Uninstalling) {
    let failures: Vec<&String> = progress.done.iter().filter_map(|(_, _, outcome)| outcome.as_ref().err()).collect();
    let (badge, title, about) = match (progress.finished, failures.is_empty()) {
        (false, _) => (Badge::Working, tr!("Uninstalling Craft MCP Hub…"), tr!("This takes a few seconds.")),
        (true, true) => (Badge::Good, tr!("Craft MCP Hub is uninstalled"), tr!("Thanks for trying it.")),
        (true, false) => (Badge::Problem, tr!("Not everything could be deleted"), tr!("What is left is below.")),
    };
    let mut close = false;
    modal(ctx, "uninstalling", WINDOW_WIDTH, |ui| {
        modal_head(ui, Some(badge), &title, &about, false);
        list_box(ui, |ui| {
            for &stage in &progress.stages {
                let [doing, done, to_do] = stage_words(stage, progress.apps);
                let failed: Vec<&String> =
                    progress.done.iter().filter(|(part, _, _)| *part == stage).filter_map(|(_, _, outcome)| outcome.as_ref().err()).collect();
                if !failed.is_empty() {
                    for why in failed {
                        step_line(ui, LineMark::Failed, &lang::any(&sentence(why)), th().red);
                    }
                } else if progress.finished || progress.stage.is_some_and(|current| current > stage) {
                    step_line(ui, LineMark::Done, &done, th().text);
                } else if progress.stage == Some(stage) {
                    step_line(ui, LineMark::Current, &doing, th().text);
                } else {
                    step_line(ui, LineMark::Waiting, &to_do, th().muted);
                }
            }
        });
        if let Some(left) = &progress.left_over {
            // The fonts have no arrow for "Settings → …".
            left_to_do(ui, &lang::any(&left.replace(" → ", ", then ")));
        }
        if progress.finished {
            step_line(ui, LineMark::Done, &tr!("Your ArtCraft apps are still here."), th().text);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                });
            });
        } else {
            ui.label(RichText::new(tr!("Keep this window open until it's done.")).size(12.5).color(th().muted));
        }
    });
    if close {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl Panel {
    /// Asks before uninstalling, saying what it will do; `plan` is all of it, step by step.
    pub fn uninstall_window(&self, ctx: &egui::Context, summary: &Summary, plan: &[String], busy: bool) -> bool {
        let (mut close, mut confirm) = (false, false);
        let steps = steps_of(summary);
        let shown = modal(ctx, "uninstall", WINDOW_WIDTH, |ui| {
            if steps.is_empty() {
                close |= modal_head(ui, Some(Badge::Off), &tr!("Uninstall Craft MCP Hub?"), "", true);
                ui.label(RichText::new(tr!("There is nothing to remove.")).color(th().text));
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= ui.add(window_button(tr!("Close"), Look::Raised)).clicked();
                    });
                });
                return;
            }
            // Asking first needs the person: amber; the button that removes is the red one.
            close |= modal_head(ui, Some(Badge::Notice), &tr!("Uninstall Craft MCP Hub?"), &tr!("Here is what happens:"), true);
            {
                list_box(ui, |ui| {
                    for (index, (_, step)) in steps.iter().enumerate() {
                        step_line(ui, LineMark::Number(index + 1), step, th().text);
                    }
                })
                .on_hover_text(plan.join("\n"));
            }
            step_line(ui, LineMark::Done, &tr!("Your ArtCraft apps and their files stay as they are."), th().text);
            let note = tr!("Open chats lose these apps.");
            let stacked = !foot_fits(ui, &note, &[&tr!("Cancel"), &tr!("Uninstall")]);
            let say = |ui: &mut Ui| drop(ui.add(egui::Label::new(RichText::new(&note).size(12.5).color(th().muted)).wrap()));
            if stacked {
                say(ui);
            }
            ui.horizontal(|ui| {
                if !stacked {
                    say(ui);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    confirm = ui.add_enabled(!busy, window_button(tr!("Uninstall"), Look::Danger)).clicked();
                    close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
                });
            });
        });
        if confirm {
            let stages = steps.iter().map(|(stage, _)| *stage).collect();
            lock(&self.shared).uninstalling =
                Some(Uninstalling { apps: summary.apps, stages, stage: None, done: Vec::new(), left_over: None, finished: false });
            self.send(Job::Uninstall);
        }
        !(confirm || close || shown.should_close())
    }
}
