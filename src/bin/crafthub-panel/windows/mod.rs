//! The panel's windows over the main one, each an `egui::Modal` over the dimmed panel: those the
//! person opens, one at a time, and those that come with what the worker is doing or found.

mod app_folders;
mod custom;
mod diagnosis;
mod failure;
mod files;
mod uninstall;

use crate::app::{Now, Panel};
use crate::forms::{refused_id, CustomForm, RootEdit};
use crate::jobs::Job;
use crate::shared::Failure;
use crate::{lang, widgets};
use crafthub::sync::lock;
use crafthub::uninstall::Summary;
use eframe::egui::{self, Ui};

/// The window the person opened over the panel, with what they are filling in.
pub enum Window {
    /// The files an app may use.
    Files(RootEdit),
    /// The folders the hub also looks in for apps, as they are being edited.
    AppFolders(Vec<String>),
    /// A custom app to add.
    Custom(CustomForm),
    /// Uninstalling, before it begins: what it would do, in short and in full.
    Uninstall(Summary, Vec<String>),
}

/// What a window the person opened came to in a frame.
enum Step {
    Open,
    Close,
    /// What was filled in is a job now.
    Ask(Job),
}

impl Step {
    /// A form's: `ask` when its main button was clicked, closed or still open otherwise.
    fn of(ask: Option<Job>, closed: bool) -> Step {
        match ask {
            Some(job) => Step::Ask(job),
            None if closed => Step::Close,
            None => Step::Open,
        }
    }
}

impl Panel {
    /// Once the job of a form is over, the form comes back if the job couldn't be done, and says
    /// why in place of the window that would. One that added its app all the same, and only
    /// couldn't turn it on, isn't filled in again.
    fn answered(&mut self) {
        let shared = &mut *lock(&self.shared);
        let Some((window, job)) = self.sent.take_if(|(_, job)| !shared.asked.contains(job)) else { return };
        let again = self.window.is_none() && !matches!(&job, Job::AddCustom { id, .. } if refused_id(id, &shared.rows).is_some());
        if let Some(failure) = shared.failure.take_if(|failure| again && failure.job.as_ref() == Some(&job)) {
            shared.note = None;
            (self.window, self.refused) = (Some(window), Some(failure));
        }
    }

    /// The windows over the panel. The last one drawn is on top: what went wrong comes last.
    pub fn windows(&mut self, ctx: &egui::Context, now: &Now) {
        let busy = now.working();
        self.answered();
        let (diagnosis, uninstalling) = {
            let shared = lock(&self.shared);
            (shared.diagnosis.clone(), shared.uninstalling.clone())
        };
        match diagnosis {
            Some(view) => self.diagnosis_window(ctx, &view, busy),
            None => self.show_report = false,
        }
        if let Some(progress) = uninstalling {
            uninstall::progress_window(ctx, &progress);
        } else if let Some(mut window) = self.window.take() {
            let step = match &mut window {
                Window::Files(edit) => self.files_window(ctx, edit, busy),
                Window::AppFolders(folders) => self.app_folders_window(ctx, folders, busy),
                Window::Custom(form) => self.custom_window(ctx, form, now),
                Window::Uninstall(summary, plan) => self.uninstall_window(ctx, summary, plan, busy),
            };
            if !matches!(step, Step::Open) {
                self.refused = None;
            }
            match step {
                Step::Open => self.window = Some(window),
                Step::Close => {}
                Step::Ask(job) => {
                    self.send(job.clone());
                    self.sent = Some((window, job));
                }
            }
        }
        let failure = lock(&self.shared).failure.clone();
        if let Some(failure) = failure {
            self.failure_window(ctx, &failure, busy);
        }
    }
}

/// Why the form couldn't be done as it was filled in, over its last row.
fn why_refused(ui: &mut Ui, refused: Option<&Failure>) {
    if let Some(failure) = refused {
        // Why comes from the hub, in English: translated as shown.
        widgets::problem_box(ui, &failure.title, &lang::any(&failure.text));
    }
}

/// The folders just dropped on the panel.
fn dropped_folders(ctx: &egui::Context) -> Vec<String> {
    let dropped: Vec<_> = ctx.input(|input| input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect());
    dropped.into_iter().filter(|path| path.is_dir()).map(|folder| folder.to_string_lossy().into_owned()).collect()
}

/// Asks for a folder with the system's own dialog.
fn pick_folder(title: String) -> Option<String> {
    rfd::FileDialog::new().set_title(title).pick_folder().map(|folder| folder.to_string_lossy().into_owned())
}
