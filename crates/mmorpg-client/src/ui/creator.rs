//! The native appearance editor (#1374): the browser's Appearance section in egui, over the
//! same shared screen model (`mmorpg_client_model::creator`: six groups, their framing and the
//! reversible look session) and the same capability metadata (`mmorpg_presentation::units::
//! {hair, face, creator}` over the body's published descriptor). Every option shown is one the
//! body offers; the result is one durable [`Appearance`], cosmetic only.
use super::theme;
use crate::roster::Headwear;
use egui::Ui;
use mmorpg_client_model::creator::{CreatorGroup, Framing, LookSession, Part};
use mmorpg_core::{
    Age, Appearance, FaceControl, FaceFeature, FacialHair, HairColour, Iris, Mark, PHYSIQUE_SCALE,
    PhysiqueParam, Sex, value_byte,
};
use mmorpg_presentation::units::{creator, face, hair, imported::Figure};
use serde_json::Value;
use std::sync::OnceLock;
use strum::VariantArray;

/// What the player did in one editor frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The look changed (the session already shows it): `settled` once a slider is let go or
    /// for any button, so a client keeps it then and only previews a drag.
    Look { change: String, settled: bool },
    /// The look went back to the one the session opened with.
    Reverted,
    /// The viewer's headwear preference.
    Headwear(Headwear),
}

/// The editor's own state: the open group, the preview framing and whether a head style was
/// just picked in the portrait (#1528), which shows it over the hair until a hair choice.
#[derive(Clone, Copy, Debug)]
pub struct Editor {
    pub group: CreatorGroup,
    pub framing: Framing,
    pub headwear_picked: bool,
    randomized: u64,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            group: CreatorGroup::Body,
            framing: Framing::FullBody,
            headwear_picked: false,
            randomized: 0,
        }
    }
}

const fn figure(sex: Sex) -> Figure {
    match sex {
        Sex::Male => Figure::Male,
        Sex::Female => Figure::Female,
    }
}

/// The face editor metadata of `sex`'s body, read once.
fn face_options(sex: Sex) -> &'static Value {
    static OPTIONS: [OnceLock<Value>; 2] = [const { OnceLock::new() }; 2];
    OPTIONS[usize::from(sex == Sex::Female)]
        .get_or_init(|| face::editor_options(crate::presentation::body_descriptor(sex)))
}

/// `look` fitted to `sex`'s body for a draft that switches bodies: a hairstyle or facial hair
/// the body has no piece for becomes its default, as the browser's draft does.
#[must_use]
pub fn fit_to_body(mut look: Appearance, sex: Sex) -> Appearance {
    let figure = figure(sex);
    if !hair::HAIR[usize::from(look.hair.code())].offered(figure) {
        look.hair = hair::default_hair(figure);
    }
    if !hair::FACIAL_HAIR[usize::from(look.facial_hair.code())].offered(figure) {
        look.facial_hair = FacialHair::CleanShaven;
    }
    look
}

/// One row of choices; a pick is a settled change named `label: option`.
fn chips<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    options: &[(T, &str)],
    current: &mut T,
    events: &mut Vec<Event>,
) {
    if options.is_empty() {
        return;
    }
    ui.label(theme::muted(label));
    ui.horizontal_wrapped(|ui| {
        for &(value, name) in options {
            if ui.selectable_label(*current == value, name).clicked() && *current != value {
                *current = value;
                events.push(Event::Look {
                    change: format!("{label}: {name}"),
                    settled: true,
                });
            }
        }
    });
}

/// One `[0, 1]` slider; previews while dragged and settles when let go.
fn slider(ui: &mut Ui, label: &str, value: &mut f32, events: &mut Vec<Event>) {
    let response = ui.add(
        egui::Slider::new(value, 0.0..=1.0)
            .show_value(false)
            .text(label),
    );
    let settled = response.drag_stopped() || (response.changed() && !response.dragged());
    if response.changed() || settled {
        events.push(Event::Look {
            change: label.to_owned(),
            settled,
        });
    }
}

impl Editor {
    /// Opens `group` and takes its framing.
    pub fn select(&mut self, group: CreatorGroup) {
        self.group = group;
        self.framing = group.framing();
        self.headwear_picked = false;
    }

    /// Whether the stage shows the head bare: see [`Framing::bare_head`].
    #[must_use]
    pub const fn bare_head(&self) -> bool {
        self.framing.bare_head(self.headwear_picked)
    }

    /// Draws the editor of `session`'s look on `sex`'s body with the viewer's `headwear`,
    /// offering `groups`: every group for a stored character, a creation step's own while
    /// creating (#1528); a single group shows no tabs.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        groups: &[CreatorGroup],
        sex: Sex,
        session: &mut LookSession,
        headwear: Headwear,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if !groups.contains(&self.group)
            && let Some(&first) = groups.first()
        {
            self.select(first);
        }
        ui.horizontal_wrapped(|ui| {
            for &group in groups.iter().filter(|_| groups.len() > 1) {
                if ui
                    .selectable_label(self.group == group, group.label())
                    .clicked()
                {
                    self.select(group);
                }
            }
        });
        // A one-group creation step already says what its group does.
        if groups.len() > 1 {
            ui.label(theme::muted(self.group.hint()));
        }
        ui.add_space(theme::shared().space.xs);
        let mut look = session.look();
        let mut hat = headwear;
        match self.group {
            CreatorGroup::Body => body(ui, sex, &mut look, &mut events),
            CreatorGroup::Face => face_group(ui, sex, &mut look, &mut events),
            CreatorGroup::Eyes => eyes(ui, sex, &mut look, &mut events),
            CreatorGroup::NoseMouth => nose_mouth(ui, sex, &mut look, &mut events),
            CreatorGroup::Skin => skin(ui, sex, &mut look, &mut events),
            CreatorGroup::Hair => hair_group(ui, sex, &mut look, &mut hat, &mut events),
        }
        if hat != headwear {
            self.headwear_picked = true;
            events.push(Event::Headwear(hat));
        } else if look != session.look() {
            self.headwear_picked = false;
        }
        ui.add_space(theme::shared().space.sm);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Randomize")
                .on_hover_text("A random look from what this body offers")
                .clicked()
            {
                self.randomized = self.randomized.wrapping_add(1);
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |time| time.as_nanos() as u64)
                    ^ self.randomized.rotate_left(32);
                look = creator::random_look(
                    figure(sex),
                    crate::presentation::body_descriptor(sex),
                    seed,
                );
                events.push(Event::Look {
                    change: "Random look".to_owned(),
                    settled: true,
                });
            }
            if ui
                .add_enabled(session.edited(), egui::Button::new("Undo changes"))
                .on_hover_text("Back to the look this editor opened with")
                .clicked()
            {
                events.push(Event::Reverted);
            }
            // The close-up toggles against the group's own framing (the portrait's or the
            // whole figure's), or the whole figure for a group framed on the face.
            let own = match self.group.framing() {
                Framing::Face => Framing::FullBody,
                framing => framing,
            };
            let (text, next) = match self.framing {
                Framing::Face => (
                    if own == Framing::Portrait {
                        "Head & shoulders"
                    } else {
                        "Full body"
                    },
                    own,
                ),
                _ => ("Face close-up", Framing::Face),
            };
            if ui.button(text).clicked() {
                self.framing = next;
            }
        });
        if events.contains(&Event::Reverted) {
            session.revert();
        } else if look != session.look() {
            session.set(look);
        }
        events
    }
}

/// The cosmetic morphs of `part` the body offers, as sliders.
fn morphs(ui: &mut Ui, sex: Sex, part: Part, look: &mut Appearance, events: &mut Vec<Event>) {
    let descriptor = crate::presentation::body_descriptor(sex);
    for param in creator::morphs(descriptor) {
        if Part::of_physique(param) != part {
            continue;
        }
        let before = look.physique.normalized(param) as f32;
        let mut value = before;
        slider(ui, morph_label(param), &mut value, events);
        if value != before {
            // In 0..=PHYSIQUE_SCALE by the slider's range.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let fixed = (value * f32::from(PHYSIQUE_SCALE)).round() as u16;
            look.physique = look.physique.with(param, fixed).unwrap_or(look.physique);
        }
    }
}

const fn morph_label(param: PhysiqueParam) -> &'static str {
    match param {
        PhysiqueParam::BustFullness => "Bust fullness",
        PhysiqueParam::GluteFullness => "Glute fullness",
        PhysiqueParam::JawWidth => "Jaw width",
        PhysiqueParam::JawProjection => "Jaw projection",
        _ => "Shape",
    }
}

fn body(ui: &mut Ui, sex: Sex, look: &mut Appearance, events: &mut Vec<Event>) {
    let base = match sex {
        Sex::Male => "Male body",
        Sex::Female => "Female body",
    };
    ui.label(egui::RichText::new(base).strong());
    ui.label(theme::muted(
        "Every player stands at the same height; nothing here changes stats.",
    ));
    let before = look.physique;
    morphs(ui, sex, Part::BodyShape, look, events);
    if before == look.physique
        && !creator::morphs(crate::presentation::body_descriptor(sex))
            .into_iter()
            .any(|param| Part::of_physique(param) == Part::BodyShape)
    {
        ui.label(theme::muted("This body has no fullness morphs."));
    }
}

/// The discrete face `feature`'s options the body declares, as a chip row.
fn feature(
    ui: &mut Ui,
    sex: Sex,
    feature: FaceFeature,
    look: &mut Appearance,
    events: &mut Vec<Event>,
) {
    let rows = creator::features(crate::presentation::body_descriptor(sex));
    let Some(row) = rows.iter().find(|row| row.feature == feature) else {
        return;
    };
    let options: Vec<(u8, &str)> = row
        .options
        .iter()
        .filter_map(|(id, label)| Some((feature.option_code(id)?, label.as_str())))
        .collect();
    let mut codes = look.face.codes();
    chips(
        ui,
        &row.label,
        &options,
        &mut codes[feature as usize],
        events,
    );
    look.face = mmorpg_core::Face::from_codes(codes).unwrap_or(look.face);
}

/// The body's face controls in `group`, as sliders.
fn controls(
    ui: &mut Ui,
    sex: Sex,
    group: CreatorGroup,
    look: &mut Appearance,
    events: &mut Vec<Event>,
) {
    for control in face_options(sex)["controls"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let declared = control["group"].as_str().unwrap_or("face");
        let Some(key) = control["id"]
            .as_str()
            .and_then(FaceControl::from_key)
            .filter(|_| CreatorGroup::of_control(declared) == group)
        else {
            continue;
        };
        let before = look.detail.control_value(key);
        let mut value = before;
        slider(
            ui,
            control["label"].as_str().unwrap_or(key.key()),
            &mut value,
            events,
        );
        if value != before {
            look.detail.controls[key as usize] = value_byte(value);
        }
    }
}

fn face_group(ui: &mut Ui, sex: Sex, look: &mut Appearance, events: &mut Vec<Event>) {
    let presets = face_options(sex)["presets"].as_array();
    if let Some(presets) = presets.filter(|presets| !presets.is_empty()) {
        ui.label(theme::muted("Starting faces"));
        ui.horizontal_wrapped(|ui| {
            for preset in presets {
                let label = preset["label"].as_str().unwrap_or("Preset");
                if ui.button(label).clicked() {
                    *look = creator::with_preset(*look, preset);
                    events.push(Event::Look {
                        change: format!("{label} face"),
                        settled: true,
                    });
                }
            }
            if ui.button("Reset").clicked() {
                *look = creator::without_preset(*look);
                events.push(Event::Look {
                    change: "Authored face".to_owned(),
                    settled: true,
                });
            }
        });
    }
    feature(ui, sex, FaceFeature::Face, look, events);
    morphs(ui, sex, Part::Jaw, look, events);
    controls(ui, sex, CreatorGroup::Face, look, events);
}

/// The stable keys of an editor option list (`irises`, `ages`).
fn keyed(sex: Sex, list: &str) -> Vec<(String, String)> {
    face_options(sex)[list]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            Some((
                option["id"].as_str()?.to_owned(),
                option["label"].as_str().unwrap_or_default().to_owned(),
            ))
        })
        .collect()
}

fn eyes(ui: &mut Ui, sex: Sex, look: &mut Appearance, events: &mut Vec<Event>) {
    feature(ui, sex, FaceFeature::Eyes, look, events);
    let irises = keyed(sex, "irises");
    let options: Vec<(Iris, &str)> = irises
        .iter()
        .filter_map(|(id, label)| Some((Iris::from_key(id)?, label.as_str())))
        .collect();
    chips(ui, "Eye colour", &options, &mut look.detail.iris, events);
    controls(ui, sex, CreatorGroup::Eyes, look, events);
}

fn nose_mouth(ui: &mut Ui, sex: Sex, look: &mut Appearance, events: &mut Vec<Event>) {
    feature(ui, sex, FaceFeature::Nose, look, events);
    feature(ui, sex, FaceFeature::Mouth, look, events);
    controls(ui, sex, CreatorGroup::NoseMouth, look, events);
}

fn skin(ui: &mut Ui, sex: Sex, look: &mut Appearance, events: &mut Vec<Event>) {
    let options = face_options(sex);
    if options["skinTone"].is_object() {
        let before = f32::from(look.skin_tone) / 255.;
        let mut value = before;
        slider(ui, "Skin tone", &mut value, events);
        if value != before {
            // In 0..=255 by the slider's range.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let tone = (value * 255.).round() as u8;
            look.skin_tone = tone;
        }
    }
    let ages = keyed(sex, "ages");
    let ages: Vec<(Age, &str)> = ages
        .iter()
        .filter_map(|(id, label)| Some((Age::from_key(id)?, label.as_str())))
        .collect();
    chips(ui, "Age", &ages, &mut look.detail.age, events);
    let marks = keyed(sex, "marks");
    if !marks.is_empty() {
        ui.label(theme::muted("Complexion"));
    }
    for (id, label) in &marks {
        let Some(mark) = Mark::from_key(id) else {
            continue;
        };
        let before = look.detail.mark(mark);
        let mut value = before;
        slider(ui, label, &mut value, events);
        if value != before {
            // In 0..=255 by the slider's range.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let strength = (value * 255.).round() as u8;
            look.detail.marks[mark as usize] = strength;
        }
    }
}

fn hair_group(
    ui: &mut Ui,
    sex: Sex,
    look: &mut Appearance,
    hat: &mut Headwear,
    events: &mut Vec<Event>,
) {
    let figure = figure(sex);
    let styles: Vec<_> = hair::HAIR
        .iter()
        .filter(|row| row.offered(figure))
        .map(|row| (row.style, row.label))
        .collect();
    chips(ui, "Hairstyle", &styles, &mut look.hair, events);
    if !hair::HAIR[usize::from(look.hair.code())].offered(figure) {
        ui.label(theme::muted(
            "The saved hairstyle does not fit this body; its default shows.",
        ));
    }
    let colours: Vec<(HairColour, &str)> = hair::COLOURS
        .iter()
        .map(|row| (row.colour, row.label))
        .collect();
    chips(ui, "Hair colour", &colours, &mut look.hair_colour, events);
    let facial: Vec<_> = hair::FACIAL_HAIR
        .iter()
        .filter(|row| row.offered(figure))
        .map(|row| (row.option, row.label))
        .collect();
    if facial.len() > 1 {
        chips(ui, "Facial hair", &facial, &mut look.facial_hair, events);
    }
    let mut facial_colours: Vec<(Option<HairColour>, &str)> = vec![(None, "As hair")];
    facial_colours.extend(colours.iter().map(|&(colour, label)| (Some(colour), label)));
    chips(
        ui,
        "Brow and beard colour",
        &facial_colours,
        &mut look.facial_hair_colour,
        events,
    );
    let hats: Vec<_> = Headwear::VARIANTS
        .iter()
        .map(|&headwear| (headwear, headwear.title()))
        .collect();
    let mut chosen = *hat;
    let mut picked = Vec::new();
    chips(
        ui,
        "Headwear (this machine)",
        &hats,
        &mut chosen,
        &mut picked,
    );
    *hat = chosen;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_switching_bodies_takes_what_the_new_body_draws() {
        let mut look = Appearance::DEFAULT;
        look.hair = mmorpg_core::HairStyle::Buzzed;
        look.facial_hair = FacialHair::FullBeard;
        let woman = fit_to_body(look, Sex::Female);
        assert_eq!(woman.hair, hair::default_hair(Figure::Female));
        assert_eq!(woman.facial_hair, FacialHair::CleanShaven);
        assert_eq!(fit_to_body(look, Sex::Male), look);
    }
}
