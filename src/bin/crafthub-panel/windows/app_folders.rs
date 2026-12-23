//! Where to look for apps, besides where they are installed.

use crate::app::Panel;
use crate::jobs::Job;
use crate::theme::th;
use crate::widgets::{folder_line, modal, modal_head, window_button, window_link, FolderClick, Look, WINDOW_WIDTH};
use crate::windows::Window;
use crafthub::sync::lock;
use eframe::egui::{self, Align, Layout, RichText};
use std::path::Path;

impl Panel {
    /// Opens the window of the folders the hub also looks in for apps, with the folders it has.
    pub fn open_app_folders(&mut self) {
        let folders = lock(&self.shared).app_folders.clone();
        self.window = Some(Window::AppFolders(folders));
    }

    /// Where else to look for apps: portable apps, or apps installed somewhere unusual. Folders are
    /// added (chosen or dropped) and taken away, and kept with Save.
    pub fn app_folders_window(&self, ctx: &egui::Context, folders: &mut Vec<String>, busy: bool) -> bool {
        for dropped in ctx.input(|input| input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect::<Vec<_>>()) {
            let dropped = dropped.to_string_lossy().into_owned();
            if Path::new(&dropped).is_dir() && !folders.contains(&dropped) {
                folders.push(dropped);
            }
        }
        let (mut close, mut save) = (false, false);
        let shown = modal(ctx, "app-folders", WINDOW_WIDTH, |ui| {
            let about = tr!("The hub finds the apps the ArtCraft launcher installs by itself. For portable apps, or apps installed somewhere else, add the folder they are in: the hub looks in it, and in the folders inside it.");
            close |= modal_head(ui, None, &tr!("Where to look for apps"), &about, true);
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
                    if let Some(folder) = rfd::FileDialog::new().set_title(tr!("A folder with apps")).pick_folder() {
                        let folder = folder.to_string_lossy().into_owned();
                        if !folders.contains(&folder) {
                            folders.push(folder);
                        }
                    }
                }
                ui.label(RichText::new(tr!("or drop one on this window")).size(12.0).color(th().caption));
            });
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    save = ui.add_enabled(!busy, window_button(tr!("Save"), Look::Primary)).clicked();
                    close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
                });
            });
        });
        if save {
            self.send(Job::SetAppFolders(folders.clone()));
        }
        !(save || close || shown.should_close())
    }
}
