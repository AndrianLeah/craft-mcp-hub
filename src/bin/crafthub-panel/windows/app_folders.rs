//! Where to look for apps, besides where they are installed.

use crate::app::Panel;
use crate::jobs::Job;
use crate::theme::th;
use crate::widgets::{folder_line, modal, window_foot, window_link, FolderClick, FootButton, Head, Look, WINDOW_WIDTH};
use crate::windows::{dropped_folders, pick_folder, why_refused, Step, Window};
use crafthub::sync::lock;
use eframe::egui::{self, RichText};

impl Panel {
    /// Opens the window of the folders the hub also looks in for apps, with the folders it has.
    pub fn open_app_folders(&mut self) {
        let folders = lock(&self.shared).app_folders.clone();
        self.window = Some(Window::AppFolders(folders));
    }

    /// Where else to look for apps: portable apps, or apps installed somewhere unusual. Folders are
    /// added (chosen or dropped) and taken away, and kept with Save.
    pub(super) fn app_folders_window(&self, ctx: &egui::Context, folders: &mut Vec<String>, busy: bool) -> Step {
        let add = |folders: &mut Vec<String>, folder: String| {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        };
        for folder in dropped_folders(ctx) {
            add(folders, folder);
        }
        let (mut close, mut save) = (false, false);
        let about = tr!("The hub finds the apps the ArtCraft launcher installs by itself. For portable apps, or apps installed somewhere else, add the folder they are in: the hub looks in it, and in the folders inside it.");
        let head = Head { title: &tr!("Where to look for apps"), about: &about, closable: true, ..Head::default() };
        let closed = modal(ctx, "app-folders", WINDOW_WIDTH, &head, |ui| {
            if folders.is_empty() {
                ui.label(RichText::new(tr!("No folder yet: the hub looks only where apps are installed.")).size(12.5).color(th().muted));
            }
            let mut taken = None;
            for (index, folder) in folders.iter().enumerate() {
                if let Some(FolderClick::Remove) = folder_line(ui, folder, None, true) {
                    taken = Some(index);
                }
            }
            if let Some(index) = taken {
                folders.remove(index);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if window_link(ui, &tr!("+ Add a folder…")).clicked() {
                    if let Some(folder) = pick_folder(tr!("A folder with apps")) {
                        add(folders, folder);
                    }
                }
                ui.label(RichText::new(tr!("or drop one on this window")).size(12.0).color(th().caption));
            });
            why_refused(ui, self.refused.as_ref());
            let save = FootButton::new(tr!("Save"), Look::Primary, &mut save).enabled(!busy);
            window_foot(ui, None, [save, FootButton::new(tr!("Cancel"), Look::Raised, &mut close)]);
        });
        Step::of(save.then(|| Job::SetAppFolders(folders.clone())), close || closed)
    }
}
