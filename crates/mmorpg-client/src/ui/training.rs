use super::{GameUi, UiFrame, UiIntent};
use egui::{Align2, RichText, Vec2};
use mmorpg_client_model::training;
use mmorpg_core::{ZoneCommand, ZoneSnapshot, training::Control};

impl GameUi {
    pub(super) fn training_panel(
        &mut self,
        ctx: &egui::Context,
        frame: &UiFrame<'_>,
        snapshot: &ZoneSnapshot,
        intents: &mut Vec<UiIntent>,
    ) {
        let Some(view) = training::readout(snapshot, frame.content) else {
            if std::mem::take(&mut self.training_geometry) {
                intents.push(UiIntent::TrainingGeometry(false));
            }
            return;
        };
        egui::Area::new(egui::Id::unique("outpost-training"))
            .anchor(
                if self.training_open {
                    Align2::LEFT_CENTER
                } else {
                    Align2::LEFT_BOTTOM
                },
                Vec2::new(12., if self.training_open { 0. } else { -82. }),
            )
            .show(ctx, |ui| {
                egui::Frame::window(ui.style()).show(ui, |ui| {
                    ui.set_max_width(315.);
                    ui.horizontal(|ui| {
                        ui.strong("Training");
                        if ui
                            .small_button(if self.training_open { "−" } else { "+" })
                            .clicked()
                        {
                            self.training_open = !self.training_open;
                        }
                        if !self.training_open {
                            ui.label(format!("{} DPS · {} total", view.current, view.total));
                        }
                    });
                    if !self.training_open {
                        return;
                    }
                    for (title, rows) in [
                        (
                            "Damage & DPS",
                            vec![
                                ("DPS · last 5 s", &view.current),
                                ("Average DPS", &view.average),
                                ("Total damage", &view.total),
                                ("Elapsed", &view.elapsed),
                                ("Hits", &view.hits),
                                ("Critical hits", &view.critical),
                            ],
                        ),
                        ("Target", vec![("Selected", &view.target)]),
                    ] {
                        egui::CollapsingHeader::new(title)
                            .default_open(true)
                            .show(ui, |ui| {
                                for (label, value) in rows {
                                    ui.horizontal(|ui| {
                                        ui.label(label);
                                        ui.label(RichText::new(value).strong());
                                    });
                                }
                            });
                    }
                    egui::CollapsingHeader::new("Recent attacks")
                        .default_open(true)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(90.).show(ui, |ui| {
                                for line in &view.log {
                                    ui.small(line);
                                }
                            });
                        });
                    egui::CollapsingHeader::new("Practice controls")
                        .default_open(true)
                        .show(ui, |ui| {
                            if ui
                                .checkbox(
                                    &mut self.training_geometry,
                                    "Show hitboxes and hurtboxes",
                                )
                                .changed()
                            {
                                intents.push(UiIntent::TrainingGeometry(self.training_geometry));
                            }
                            for (label, cmd) in [
                                (format!("Reset {}", view.resource), Control::ResetResource),
                                (format!("Refill {}", view.resource), Control::RefillResource),
                                ("Reset cooldowns".into(), Control::ResetCooldowns),
                                ("Clear statistics".into(), Control::ClearStats),
                            ] {
                                if ui
                                    .add_enabled(
                                        !matches!(
                                            cmd,
                                            Control::ResetResource | Control::RefillResource
                                        ) || !view.resource.is_empty(),
                                        egui::Button::new(label),
                                    )
                                    .clicked()
                                {
                                    intents.push(UiIntent::Command(ZoneCommand::Training(cmd)));
                                }
                            }
                        });
                })
            });
    }
}
