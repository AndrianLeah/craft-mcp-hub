//! The files an app may use.

use crate::app::Panel;
use crate::forms::RootEdit;
use crate::jobs::Job;
use crate::theme::th;
use crate::widgets::{choice, folder_line, foot_fits, modal, modal_head, window_button, window_link, Flat, FolderClick, Look, WINDOW_WIDTH};
use crafthub::paths;
use eframe::egui::{self, Align, Layout, RichText, Ui};

impl Panel {
    /// Files it may use: any file, which is where it starts, or only some folders, which can be
    /// added and taken away. An app that saves into one folder only has that folder chosen too.
    pub fn files_window(&self, ctx: &egui::Context, edit: &mut RootEdit, busy: bool) -> bool {
        // A folder dropped on the window is added to the list (or takes the place of the one
        // folder an engine can have).
        for dropped in ctx.input(|input| input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect::<Vec<_>>()) {
            if dropped.is_dir() {
                edit.add(dropped.to_string_lossy().into_owned());
            }
        }
        let pick = |title: String| rfd::FileDialog::new().set_title(title).pick_folder().map(|folder| folder.to_string_lossy().into_owned());
        let (mut close, mut save) = (false, false);
        let shown = modal(ctx, "files", WINDOW_WIDTH, |ui| {
            let (title, about) = (tr!("Files {name} may use", name = edit.name), tr!("Assistants can open and save files only where you allow it."));
            close |= modal_head(ui, None, &title, &about, true);
            let any = choice(ui, edit.any, &tr!("Any file I can open"), |ui, selected| {
                ui.label(RichText::new(tr!("Any file I can open")).size(14.0).color(th().text));
                ui.add(
                    egui::Label::new(
                        RichText::new(tr!("An assistant could open or overwrite any of your files with {name}.", name = edit.name))
                            .size(12.5)
                            .color(th().amber_text),
                    )
                    .wrap(),
                );
                // It takes one folder only: the drive of the home folder.
                if selected && edit.every_drive && !edit.several {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr!("{name} takes one folder only, so it is given this drive:", name = edit.name)).size(12.5).color(th().muted),
                        )
                        .wrap(),
                    );
                    folder_line(ui, &paths::home_drive(), None, false);
                }
                // It reads from every drive, but saves into one folder.
                if selected && edit.single_save && edit.every_drive {
                    ui.label(RichText::new(tr!("{name} saves into one folder only:", name = edit.name)).size(12.5).color(th().muted));
                    folder_line(ui, &edit.save, None, false);
                    if ui.add(Flat::new(tr!("Choose another folder…"), Look::Raised).height(26.0).padding(11.0)).clicked() {
                        if let Some(folder) = pick(tr!("The folder the app saves into")) {
                            edit.save = folder;
                        }
                    }
                }
            });
            if any {
                edit.any = true;
            }
            let only = choice(ui, !edit.any, &tr!("Only these folders"), |ui, selected| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Only these folders")).size(14.0).color(th().text));
                    let everything = if edit.several { tr!("and everything in them") } else { tr!("and everything in it") };
                    ui.label(RichText::new(everything).size(12.5).color(th().muted));
                });
                if !selected {
                    return;
                }
                if edit.folders.is_empty() {
                    ui.label(RichText::new(tr!("No folder yet: add the first one.")).size(12.5).color(th().muted));
                }
                // Of two folders or more, the one it saves into is marked, and another can be.
                let saving = edit.saving().filter(|_| edit.folders.len() > 1).map(str::to_owned);
                let mut clicked = None;
                for (index, folder) in edit.folders.iter().enumerate() {
                    let here = saving.as_ref().map(|saving| saving == folder);
                    if let Some(click) = folder_line(ui, folder, here, true) {
                        clicked = Some((index, click));
                    }
                }
                match clicked {
                    Some((index, FolderClick::Remove)) => {
                        edit.folders.remove(index);
                    }
                    Some((index, FolderClick::SaveHere)) => edit.save = edit.folders[index].clone(),
                    None => {}
                }
                let add = if edit.several || edit.folders.is_empty() { tr!("+ Add a folder…") } else { tr!("Choose another folder…") };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if window_link(ui, &add).clicked() {
                        if let Some(folder) = pick(tr!("A folder the app may use")) {
                            edit.add(folder);
                        }
                    }
                    ui.label(RichText::new(tr!("or drop one on this window")).size(12.0).color(th().caption));
                });
            });
            if only {
                edit.any = false;
            }
            let note = if edit.running { tr!("{name} restarts to apply it.", name = edit.name) } else { String::new() };
            let stacked = !foot_fits(ui, &note, &[&tr!("Cancel"), &tr!("Save")]);
            let say = |ui: &mut Ui| drop(ui.add(egui::Label::new(RichText::new(&note).size(12.5).color(th().muted)).wrap()));
            if stacked && !note.is_empty() {
                say(ui);
            }
            ui.horizontal(|ui| {
                if !stacked && !note.is_empty() {
                    say(ui);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let ready = edit.any || !edit.folders.is_empty();
                    save = ui.add_enabled(!busy && ready, window_button(tr!("Save"), Look::Primary)).clicked();
                    close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
                });
            });
        });
        if save {
            let folders = if edit.any { Vec::new() } else { edit.folders.clone() };
            self.send(Job::SetRoots(edit.id.clone(), folders, edit.saving().map(str::to_owned)));
        }
        !(save || close || shown.should_close())
    }
}
