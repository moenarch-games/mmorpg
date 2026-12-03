use super::{GameUi, UiFrame, UiIntent};
use egui::{Align2, Color32, RichText, Vec2};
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
            self.training_geometry = false;
            return;
        };
        if self.training_geometry {
            let g = training::geometry(snapshot, frame.content);
            let painter = ctx.layer_painter(egui::LayerId::background());
            for (lines, color) in [
                (g.targets, Color32::LIGHT_GREEN),
                (g.selected, Color32::GOLD),
                (g.strikes, Color32::LIGHT_RED),
            ] {
                for [a, b] in lines {
                    if let (Some(a), Some(b)) = ((frame.project)(a), (frame.project)(b)) {
                        painter.line_segment([a, b], egui::Stroke::new(1.6, color));
                    }
                }
            }
        }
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
                            ui.checkbox(&mut self.training_geometry, "Show hitboxes and hurtboxes");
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
