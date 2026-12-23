//! The panel's windows over the main one, each an `egui::Modal` over the dimmed panel: those the
//! person opens, one at a time, and those that come with what the worker is doing or found.

mod app_folders;
mod custom;
mod diagnosis;
mod failure;
mod files;
mod uninstall;

use crate::app::{Now, Panel};
use crate::forms::{CustomForm, RootEdit};
use crafthub::sync::lock;
use crafthub::uninstall::Summary;
use eframe::egui;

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

impl Panel {
    /// The windows over the panel. The last one drawn is on top: what went wrong comes last.
    pub fn windows(&mut self, ctx: &egui::Context, now: &Now) {
        let busy = now.working();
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
            // Each says whether it stays open.
            let open = match &mut window {
                Window::Files(edit) => self.files_window(ctx, edit, busy),
                Window::AppFolders(folders) => self.app_folders_window(ctx, folders, busy),
                Window::Custom(form) => self.custom_window(ctx, form, now),
                Window::Uninstall(summary, plan) => self.uninstall_window(ctx, summary, plan, busy),
            };
            if open {
                self.window = Some(window);
            }
        }
        let failure = lock(&self.shared).failure.clone();
        if let Some(failure) = failure {
            self.failure_window(ctx, &failure, busy);
        }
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
