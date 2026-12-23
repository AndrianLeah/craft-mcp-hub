//! The panel's windows over the main one: Diagnose, the files an app may use, the folders to look
//! in for apps, a custom app, something that went wrong, and uninstalling.

use crate::app::Panel;
use crate::jobs::Job;
use crate::lang;
use crate::shared::{DiagnosisView, Failure, Note, Uninstalling};
use crate::text::{and_list, sentence};
use crate::theme::th;
use crate::widgets::{
    check_line, choice, chosen_file, drop_zone, fold, folder_line, foot_fits, left_to_do, list_box, modal, modal_head, step_line, window_button, window_field,
    window_link, Badge, Flat, FolderClick, LineMark, Look, DIAGNOSE_WIDTH, FAILURE_WIDTH, WINDOW_WIDTH,
};
use crafthub::doctor::{self, Check, Fix, Mark, Topic};
use crafthub::hub::{valid_id, AddOptions};
use crafthub::sync::lock;
use crafthub::{paths, uninstall};
use eframe::egui::{self, Align, Layout, Margin, RichText, Ui};
use std::path::Path;

/// What uninstalling will do, in the three parts it does it in, as they read before it begins.
pub fn uninstall_steps(summary: &uninstall::Summary) -> Vec<(uninstall::Stage, String)> {
    let mut steps = Vec::new();
    if summary.apps > 0 {
        let step = match (summary.apps, summary.clients.as_slice()) {
            (1, []) => tr!("Turn off your app"),
            (n, []) => tr!("Turn off your {n} apps", n = n),
            (1, clients) => tr!("Turn off your app and take it out of {clients}", clients = and_list(clients)),
            (n, clients) => tr!("Turn off your {n} apps and take them out of {clients}", n = n, clients = and_list(clients)),
        };
        steps.push((uninstall::Stage::Apps, step));
    }
    if summary.programs {
        steps.push((uninstall::Stage::Programs, tr!("Delete the Craft MCP Hub app and its programs")));
    }
    if summary.data {
        steps.push((uninstall::Stage::Data, tr!("Delete its settings, logs and downloaded tools")));
    }
    steps
}

/// A part of uninstalling as it reads while it is under way, once done, and before.
pub fn uninstall_stage(stage: uninstall::Stage, apps: usize) -> [String; 3] {
    match (stage, apps) {
        (uninstall::Stage::Apps, 1) => [
            tr!("Turning off your app and taking it out of your assistants…"),
            tr!("Turned off your app and took it out of your assistants"),
            tr!("Turn off your app and take it out of your assistants"),
        ],
        (uninstall::Stage::Apps, n) => [
            tr!("Turning off your {n} apps and taking them out of your assistants…", n = n),
            tr!("Turned off your {n} apps and took them out of your assistants", n = n),
            tr!("Turn off your {n} apps and take them out of your assistants", n = n),
        ],
        (uninstall::Stage::Programs, _) => {
            [tr!("Deleting the app and its programs…"), tr!("Deleted the app and its programs"), tr!("Delete the app and its programs")]
        }
        (uninstall::Stage::Data, _) => [
            tr!("Deleting its settings, logs and downloaded tools…"),
            tr!("Deleted its settings, logs and downloaded tools"),
            tr!("Delete its settings, logs and downloaded tools"),
        ],
    }
}

/// Uninstalling under way, then what it did.
pub fn uninstall_progress(ctx: &egui::Context, progress: &Uninstalling) {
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
                let [doing, done, to_do] = uninstall_stage(stage, progress.apps);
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
    /// The windows over the panel, each an `egui::Modal` over the dimmed panel. The last one shown
    /// is on top: what went wrong comes last.
    pub fn windows(&mut self, ctx: &egui::Context, busy: bool) {
        let diagnosis = lock(&self.shared).diagnosis.clone();
        match diagnosis {
            Some(view) => self.diagnosis_window(ctx, &view, busy),
            None => self.show_report = false,
        }
        self.files_window(ctx, busy);
        self.app_folders_window(ctx, busy);
        self.custom_window(ctx, busy);
        self.uninstall_windows(ctx, busy);
        let failure = lock(&self.shared).failure.clone();
        if let Some(failure) = failure {
            self.failure_window(ctx, &failure);
        }
    }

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
        let name = &view.name;
        let running = view.report.is_none();
        // What is wrong: what failed, and what has a fix. Not being in a client is no problem for an
        // app that is off.
        let problem = |check: &Check| check.mark == Mark::Fail || (check.fix.is_some() && (view.on || check.topic != Topic::Client));
        let problems: Vec<&Check> = view.checks.iter().filter(|check| problem(check)).collect();
        let server_up = view.checks.iter().any(|check| check.topic == Topic::Server && check.mark == Mark::Ok);
        let (badge, title, about) = if running {
            (Some(Badge::Working), tr!("Checking {name}…", name = name), tr!("This takes a few seconds."))
        } else if let Some(first) = problems.first() {
            let title = match first.topic {
                Topic::Program => tr!("{name} can't be found", name = name),
                Topic::Client => tr!("{name} is missing from an assistant", name = name),
                Topic::Settings => tr!("{name} runs with old settings", name = name),
                _ => tr!("{name} doesn't answer", name = name),
            };
            let about = if problems.len() == 1 { tr!("One thing to fix.") } else { tr!("{n} things to fix.", n = problems.len()) };
            // What needs the person (a client without it, older settings) is amber, as on its card;
            // what failed is red.
            let needs_you = problems.iter().all(|check| check.mark != Mark::Fail && matches!(check.topic, Topic::Client | Topic::Settings));
            (Some(if needs_you { Badge::Notice } else { Badge::Problem }), title, about)
        } else if !view.on {
            (Some(Badge::Off), tr!("{name} is off", name = name), tr!("Turn it on to use it in your assistants."))
        } else if server_up {
            (Some(Badge::Good), tr!("{name} is working", name = name), tr!("New chats connect to it."))
        } else {
            (Some(Badge::Good), tr!("{name} is ready", name = name), tr!("It starts with the next chat."))
        };

        let mut close = false;
        let mut fix_clicked: Option<Job> = None;
        let mut turn_on = false;
        let shown = modal(ctx, "diagnosis", DIAGNOSE_WIDTH, |ui| {
            close |= modal_head(ui, badge, &title, &about, true);
            list_box(ui, |ui| {
                for check in &view.checks {
                    let fix = check.fix.as_ref().filter(|_| problem(check)).map(|fix| match fix {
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
            // What the fixes do, and what else to know, in a sentence or two.
            if !running && !problems.is_empty() {
                let mut advice: Vec<String> = Vec::new();
                for check in &problems {
                    let line = match (&check.fix, check.topic) {
                        (Some(Fix::Port(_)), _) => tr!("Move {name} to a free port and it starts by itself.", name = name),
                        (Some(Fix::Restart), Topic::Settings) => tr!("Restart it to apply the current settings."),
                        (Some(Fix::Restart), _) => tr!("Restart it to try again: the full report has the engine's last lines."),
                        (Some(Fix::TurnOn), _) => tr!("Add it to every assistant that is on."),
                        (None, Topic::Program) => tr!("Install or update {name} with the ArtCraft launcher.", name = name),
                        (None, _) => continue,
                    };
                    if !advice.contains(&line) {
                        advice.push(line);
                    }
                }
                if problems.iter().any(|check| matches!(check.topic, Topic::Port | Topic::Server | Topic::Engine)) {
                    advice.push(tr!("Chats open while it wasn't working can't reach it: start a new chat."));
                }
                if !advice.is_empty() {
                    ui.add(egui::Label::new(RichText::new(advice.join(" ")).color(th().text)).wrap());
                }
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
            let settled = !running && problems.is_empty();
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

    /// Files it may use: any file, which is where it starts, or only some folders, which can be
    /// added and taken away. An app that saves into one folder only has that folder chosen too.
    pub fn files_window(&mut self, ctx: &egui::Context, busy: bool) {
        let Some(edit) = &mut self.root_edit else { return };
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
            let _ = self.jobs.send(Job::SetRoots(edit.id.clone(), folders, edit.saving().map(str::to_owned)));
        }
        if save || close || shown.should_close() {
            self.root_edit = None;
        }
    }

    /// Opens the window of the folders the hub also looks in for apps, with the folders it has.
    pub fn open_app_folders(&mut self) {
        self.app_folders_edit = Some(lock(&self.shared).app_folders.clone());
    }

    /// Where else to look for apps: portable apps, or apps installed somewhere unusual. Folders are
    /// added (chosen or dropped) and taken away, and kept with Save.
    pub fn app_folders_window(&mut self, ctx: &egui::Context, busy: bool) {
        let Some(folders) = &mut self.app_folders_edit else { return };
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
            let _ = self.jobs.send(Job::SetAppFolders(folders.clone()));
        }
        if save || close || shown.should_close() {
            self.app_folders_edit = None;
        }
    }

    /// Add a custom app: its command-line tool, dropped or chosen, then its names, filled in from
    /// the file. How to start it is folded away under More options.
    pub fn custom_window(&mut self, ctx: &egui::Context, busy: bool) {
        let Some(form) = &mut self.custom else { return };
        // A file dropped on the window is the app's command-line tool.
        if let Some(dropped) = ctx.input(|input| input.raw.dropped_files.first().and_then(|file| file.path.clone())) {
            form.choose(&dropped);
        }
        let hovering = ctx.input(|input| !input.raw.hovered_files.is_empty());
        let recognized = *lock(&form.recognized);
        let (mut close, mut add) = (false, false);
        let shown = modal(ctx, "custom", WINDOW_WIDTH, |ui| {
            close |= modal_head(ui, None, &tr!("Add a custom app"), &tr!("A fork or your own build of an ArtCraft app."), true);
            if form.cli.is_empty() {
                if drop_zone(ui, hovering) {
                    form.pick();
                }
                ui.add(
                    egui::Label::new(RichText::new(tr!("It's the file whose name ends in -cli, next to the app's main program.")).size(12.5).color(th().muted))
                        .wrap(),
                );
            } else {
                if chosen_file(ui, &form.cli, recognized) {
                    form.pick();
                }
                // Its names: side by side, or one over the other in a narrow window.
                let hint = tr!("lowercase letters, numbers and dashes");
                let hint_color = if form.id.is_empty() || valid_id(&form.id) { th().caption } else { th().red_text };
                if ui.available_width() < 440.0 {
                    window_field(ui, &tr!("Name"), &mut form.name, false, None);
                    window_field(ui, &tr!("Name the assistants see"), &mut form.id, true, Some((&hint, hint_color)));
                } else {
                    ui.columns(2, |columns| {
                        window_field(&mut columns[0], &tr!("Name"), &mut form.name, false, None);
                        window_field(&mut columns[1], &tr!("Name the assistants see"), &mut form.id, true, Some((&hint, hint_color)));
                    });
                }
                if fold(ui, form.more, &tr!("More options"), &tr!("how to start it, where it lists recent libraries")) {
                    form.more = !form.more;
                }
                if form.more {
                    egui::Grid::new("more-options").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                        ui.label(RichText::new(tr!("Start it like")).color(th().text));
                        egui::ComboBox::from_id_salt("like")
                            .width(260.0)
                            .selected_text(if form.like.is_empty() { tr!("work it out from its --help") } else { form.like.clone() })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut form.like, String::new(), tr!("work it out from its --help"));
                                for (known, _) in crafthub::profiles::verified() {
                                    ui.selectable_value(&mut form.like, known.to_string(), known);
                                }
                            });
                        ui.end_row();
                        ui.label(RichText::new(tr!("Settings folder")).color(th().text));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.settings)
                                .hint_text(tr!("where a photo app lists its recent libraries"))
                                .background_color(th().surface)
                                .margin(Margin::symmetric(12, 9))
                                .desired_width(260.0),
                        );
                        ui.end_row();
                    });
                }
            }
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let ready = !form.cli.is_empty() && valid_id(&form.id) && recognized != Some(false);
                    add = ui.add_enabled(!busy && ready, window_button(tr!("Add and turn on"), Look::Primary)).clicked();
                    close |= ui.add(window_button(tr!("Cancel"), Look::Raised)).clicked();
                });
            });
        });
        if add {
            let text = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
            let options = AddOptions {
                cli: text(&form.cli.replace('"', "")),
                desktop: None,
                name: text(&form.name),
                like: text(&form.like),
                port: None,
                settings: text(&form.settings).into_iter().collect(),
            };
            let _ = self.jobs.send(Job::AddCustom { id: form.id.trim().to_string(), options });
        }
        if add || close || shown.should_close() {
            self.custom = None;
        }
    }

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

    /// Uninstalling: first what it will do, then how far along it is, then what it did.
    pub fn uninstall_windows(&mut self, ctx: &egui::Context, busy: bool) {
        let progress = lock(&self.shared).uninstalling.clone();
        if let Some(progress) = progress {
            return uninstall_progress(ctx, &progress);
        }
        let Some((summary, plan)) = &self.uninstall else { return };
        let (mut close, mut confirm) = (false, false);
        let steps = uninstall_steps(summary);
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
        if confirm || close || shown.should_close() {
            self.uninstall = None;
        }
    }
}
