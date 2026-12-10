//! The dev feel panel (#1763), debug builds only: F6 opens every movement and combat feel knob
//! of `mmorpg_client_model::feel_panel`. The presentation (the drawn body's turn, the camera's
//! follow, hit-stop, hit feedback and hit sounds) plays a change at once. The zone's knobs (walk,
//! roll, queue window, melee forgiveness) belong to Host World's own process, whose durable
//! saves recover only under the content revision it was built with, so they reach it on its next
//! build: "Save as preset" writes the tuning files for that, and for the browser's tuning loop
//! (#1591), where they apply live.

use super::GameUi;
use egui::{Align2, Color32, RichText, Vec2};
use mmorpg_client_model::feel_panel::{FeelFile, FeelPanel, KNOBS};

/// The open panel: its model and the last action's word.
pub struct FeelPanelState {
    model: FeelPanel,
    status: Option<(String, bool)>,
    /// Closing keeps the tuning: reopening shows what plays.
    open: bool,
}

impl FeelPanelState {
    fn new() -> Self {
        Self {
            model: FeelPanel::default(),
            status: None,
            open: true,
        }
    }
}

/// Where a debug build's tuning files live: the checkout it was built from.
fn content_path(file: FeelFile) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content")
        .join(file.path())
}

fn save(model: &FeelPanel) -> Result<(), String> {
    let (movement, combat) = model.texts();
    for (file, text) in [(FeelFile::Movement, movement), (FeelFile::Combat, combat)] {
        let path = content_path(file);
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

impl GameUi {
    /// F6 in a debug build: opens or closes the feel panel.
    pub fn toggle_feel_panel(&mut self) {
        match self.feel.as_mut() {
            Some(state) => state.open = !state.open,
            None => self.feel = Some(FeelPanelState::new()),
        }
    }

    pub(super) fn feel_panel(&mut self, ctx: &egui::Context) {
        let Some(state) = self.feel.as_mut().filter(|state| state.open) else {
            return;
        };
        egui::Area::new(egui::Id::unique("feel-panel"))
            .anchor(Align2::RIGHT_TOP, Vec2::new(-12., 60.))
            .show(ctx, |ui| {
                egui::Frame::window(ui.style()).show(ui, |ui| {
                    ui.set_max_width(360.);
                    ui.horizontal(|ui| {
                        ui.strong("Feel (F6)");
                        if state.model.edited() {
                            ui.label(RichText::new("edited").italics());
                        }
                    });
                    ui.label(
                        RichText::new(
                            "Body, camera and hit feel play at once. ● zone knobs reach Host \
                             World on its next build; save them as the preset.",
                        )
                        .small(),
                    );
                    egui::ScrollArea::vertical()
                        .max_height(520.)
                        .show(ui, |ui| {
                            let mut group = "";
                            for knob in KNOBS {
                                if knob.group != group {
                                    group = knob.group;
                                    ui.add_space(4.);
                                    ui.strong(group);
                                }
                                let Some(mut value) = state.model.value(knob) else {
                                    continue;
                                };
                                ui.horizontal(|ui| {
                                    let mark = if knob.authoritative { "● " } else { "" };
                                    ui.label(format!("{mark}{}", knob.label));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let slider =
                                                egui::Slider::new(&mut value, knob.min..=knob.max)
                                                    .step_by(knob.step)
                                                    .suffix(format!(" {}", knob.unit));
                                            if ui.add(slider).changed() {
                                                state.status = state
                                                    .model
                                                    .set(knob.id, value)
                                                    .err()
                                                    .map(|error| (error, false));
                                            }
                                        },
                                    );
                                });
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui.button("Save as preset").clicked() {
                            state.status = Some(match save(&state.model) {
                                Ok(()) => {
                                    state.model.saved();
                                    ("Saved content/feel/".to_owned(), true)
                                }
                                Err(error) => (error, false),
                            });
                        }
                        if ui.button("Revert").clicked() {
                            state.model.revert();
                            state.status = None;
                        }
                        if ui.button("Close").clicked() {
                            state.open = false;
                        }
                    });
                    if let Some((text, fine)) = &state.status {
                        let colour = if *fine {
                            Color32::LIGHT_GREEN
                        } else {
                            Color32::LIGHT_RED
                        };
                        ui.label(RichText::new(text).color(colour).small());
                    }
                });
            });
    }
}
