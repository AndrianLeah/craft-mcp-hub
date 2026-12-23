//! Adding a custom app: a fork or a build of one's own.

use crate::app::{Now, Panel};
use crate::forms::{refused_id, CustomForm};
use crate::jobs::Job;
use crate::theme::th;
use crate::widgets::{chosen_file, drop_zone, fold, modal, window_field, window_foot, FootButton, Head, Look, SMALL_SIZE, WINDOW_WIDTH};
use crate::windows::{why_refused, Step};
use crafthub::hub::AddOptions;
use crafthub::sync::lock;
use eframe::egui::{self, Margin, RichText};

impl Panel {
    /// Add a custom app: its command-line tool, dropped or chosen, then its names, filled in from
    /// the file. How to start it is folded away under More options.
    pub(super) fn custom_window(&self, ctx: &egui::Context, form: &mut CustomForm, now: &Now) -> Step {
        // A file dropped on the window is the app's command-line tool.
        if let Some(dropped) = ctx.input(|input| input.raw.dropped_files.first().and_then(|file| file.path.clone())) {
            form.choose(&dropped, &now.rows);
        }
        let hovering = ctx.input(|input| !input.raw.hovered_files.is_empty());
        let recognized = *lock(&form.recognized);
        let (mut close, mut add) = (false, false);
        let (title, about) = (tr!("Add a custom app"), tr!("A fork or your own build of an ArtCraft app."));
        let head = Head { title: &title, about: &about, closable: true, ..Head::default() };
        let closed = modal(ctx, "custom", WINDOW_WIDTH, &head, |ui| {
            if form.cli.is_empty() {
                if drop_zone(ui, hovering) {
                    form.pick(&now.rows);
                }
                ui.add(
                    egui::Label::new(RichText::new(tr!("It's the file whose name ends in -cli, next to the app's main program.")).size(12.5).color(th().muted))
                        .wrap(),
                );
            } else {
                if chosen_file(ui, &form.cli, recognized) {
                    form.pick(&now.rows);
                }
                // Its names: side by side, or one over the other in a narrow window.
                let refused = refused_id(&form.id, &now.rows).filter(|_| !form.id.is_empty());
                let hint_color = if refused.is_none() { th().caption } else { th().red_text };
                let hint = refused.unwrap_or_else(|| tr!("lowercase letters, numbers and dashes"));
                if ui.available_width() < 440.0 {
                    window_field(ui, &tr!("Name"), &mut form.name, false, None);
                    window_field(ui, &tr!("Name the assistants see"), &mut form.id, true, Some((&hint, hint_color)));
                } else {
                    ui.columns(2, |columns| {
                        window_field(&mut columns[0], &tr!("Name"), &mut form.name, false, None);
                        window_field(&mut columns[1], &tr!("Name the assistants see"), &mut form.id, true, Some((&hint, hint_color)));
                    });
                }
                let roomy = ui.available_width() >= 440.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let more = fold(ui, form.more, &tr!("More options"));
                    if roomy {
                        ui.label(RichText::new(tr!("how to start it, where it lists recent libraries")).size(SMALL_SIZE).color(th().caption));
                    }
                    if more.clicked() {
                        form.more = !form.more;
                    }
                });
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
                        let label = ui.label(RichText::new(tr!("Settings folder")).color(th().text));
                        let settings = ui.add(
                            egui::TextEdit::singleline(&mut form.settings)
                                .hint_text(tr!("where a photo app lists its recent libraries"))
                                .background_color(th().surface)
                                .margin(Margin::symmetric(12, 9))
                                .desired_width(260.0),
                        );
                        settings.labelled_by(label.id);
                        ui.end_row();
                    });
                }
            }
            why_refused(ui, self.refused.as_ref());
            let ready = !form.cli.is_empty() && refused_id(&form.id, &now.rows).is_none() && recognized != Some(false);
            let add = FootButton::new(tr!("Add and turn on"), Look::Primary, &mut add).enabled(!now.working() && ready);
            window_foot(ui, None, [add, FootButton::new(tr!("Cancel"), Look::Raised, &mut close)]);
        });
        let ask = add.then(|| {
            let text = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
            let options = AddOptions {
                cli: text(&form.cli.replace('"', "")),
                desktop: None,
                name: text(&form.name),
                like: text(&form.like),
                port: None,
                settings: text(&form.settings).into_iter().collect(),
            };
            Job::AddCustom { id: form.id.trim().to_string(), options }
        });
        Step::of(ask, close || closed)
    }
}
