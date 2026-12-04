//! The character creator's capability operations both clients share (#1374): which face
//! features and cosmetic morphs a body's published descriptor offers, applying one of its
//! authored face presets, and a random look drawn only from what the body offers.
//!
//! Every option comes from the body's own capability metadata: [`super::hair`]'s fit catalogue
//! and [`super::face::editor_options`] over its `humanoid-appearance` descriptor. Nothing here
//! invents an option, and the result is always one durable [`Appearance`] held to its cosmetic
//! values, which the zone validates and stores like any other edit. Nothing here changes stature,
//! collision or stats (Atlas 5.1.i1370).
use super::{face, hair, imported::Figure};
use mmorpg_core::{
    Age, Appearance, Face, FaceControl, FaceFeature, FacialHair, HairColour, Iris, Mark,
    PHYSIQUE_SCALE, PhysiqueParam, value_byte,
};
use serde_json::Value;

/// One discrete face feature the body offers: its label and its options as `(id, label)`, in
/// the core's code order, only those the descriptor declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureOptions {
    pub feature: FaceFeature,
    pub label: String,
    pub options: Vec<(&'static str, String)>,
}

/// The discrete face features (face shape, eyes, nose, mouth) `descriptor`'s `face.features`
/// declares, with the options both it and the durable look know. Empty for a body without face
/// morphs, so the editor shows none.
#[must_use]
pub fn features(descriptor: &Value) -> Vec<FeatureOptions> {
    let declared = descriptor["face"]["features"].as_array();
    FaceFeature::ALL
        .into_iter()
        .filter_map(|feature| {
            let row = declared?.iter().find(|row| row["id"] == feature.key())?;
            let options: Vec<_> = feature
                .options()
                .iter()
                .filter_map(|id| {
                    let option = row["options"]
                        .as_array()?
                        .iter()
                        .find(|option| option["id"] == *id)?;
                    Some((*id, option["label"].as_str().unwrap_or(id).to_owned()))
                })
                .collect();
            (!options.is_empty()).then(|| FeatureOptions {
                feature,
                label: row["label"].as_str().unwrap_or(feature.key()).to_owned(),
                options,
            })
        })
        .collect()
}

/// The cosmetic morphs `descriptor` can draw (#1370): each with a lower and upper target in
/// `physique.controls`, and the jaw width wherever the face shape offers the broad and narrow
/// keys it composes onto. The man's body has no bust target, so it offers none.
#[must_use]
pub fn morphs(descriptor: &Value) -> Vec<PhysiqueParam> {
    let controls = &descriptor["physique"]["controls"];
    let jaw = features(descriptor).iter().any(|row| {
        row.feature == FaceFeature::Face
            && ["face.broad", "face.narrow"]
                .iter()
                .all(|key| row.options.iter().any(|(id, _)| id == key))
    });
    PhysiqueParam::COSMETIC
        .into_iter()
        .filter(|param| match param {
            PhysiqueParam::JawWidth => jaw,
            _ => {
                let control = &controls[param.key()];
                control["lower"].is_string() && control["upper"].is_string()
            }
        })
        .collect()
}

/// `look` with the authored face `preset` (an entry of [`face::editor_options`]'s `presets`):
/// its controls replace the face controls (the rest neutral) and its `features` set the face
/// options it names. Iris, age, marks, skin, hair and body are kept.
#[must_use]
pub fn with_preset(mut look: Appearance, preset: &Value) -> Appearance {
    let mut controls = mmorpg_core::FaceDetail::DEFAULT.controls;
    for control in FaceControl::ALL {
        if let Some(value) = preset["controls"][control.key()].as_f64() {
            #[allow(clippy::cast_possible_truncation)]
            let value = value.clamp(0., 1.) as f32;
            controls[control as usize] = value_byte(value);
        }
    }
    look.detail.controls = controls;
    let mut codes = Face::DEFAULT.codes();
    for (feature, code) in FaceFeature::ALL.into_iter().zip(&mut codes) {
        if let Some(option) = preset["features"][feature.key()].as_str() {
            *code = feature.option_code(option).unwrap_or(0);
        }
    }
    look.face = Face::from_codes(codes).unwrap_or(Face::DEFAULT);
    look
}

/// The default face again: the authored controls and the base face options.
#[must_use]
pub fn without_preset(mut look: Appearance) -> Appearance {
    look.detail.controls = mmorpg_core::FaceDetail::DEFAULT.controls;
    look.face = Face::DEFAULT;
    look
}

/// A small deterministic generator (SplitMix64), so a seed always gives the same look.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// An index below `len` (> 0).
    fn index(&mut self, len: usize) -> usize {
        // `len` is a short option list, far below u64.
        #[allow(clippy::cast_possible_truncation)]
        let index = (self.next() % len as u64) as usize;
        index
    }

    /// A value in `[0, 1)`.
    fn unit(&mut self) -> f32 {
        #[allow(clippy::cast_precision_loss)]
        let value = (self.next() >> 40) as f32 / (1u64 << 24) as f32;
        value
    }

    fn chance(&mut self, probability: f32) -> bool {
        self.unit() < probability
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.index(items.len())])
    }
}

/// A random look for `figure` from `seed`, drawn only from what its `descriptor` and the hair fit
/// catalogue offer (#1374): a fitted hairstyle and colour, the body's facial hair (often
/// clean-shaven), one option per declared face feature, an authored face preset loosened a
/// little, a skin tone over the declared stops, a declared iris, a mostly younger declared age, a
/// few marks now and then and gentle cosmetic morphs. Held to the cosmetic values; the facial
/// hair follows the hair colour.
#[must_use]
pub fn random_look(figure: Figure, descriptor: &Value, seed: u64) -> Appearance {
    let mut draw = Draw(seed);
    let mut look = Appearance::DEFAULT;
    let styles: Vec<_> = hair::HAIR
        .iter()
        .filter(|row| row.offered(figure))
        .map(|row| row.style)
        .collect();
    look.hair = draw.pick(&styles).unwrap_or(hair::default_hair(figure));
    look.hair_colour = draw.pick(&HairColour::ALL).unwrap_or_default();
    let facial: Vec<_> = hair::FACIAL_HAIR
        .iter()
        .filter(|row| row.offered(figure) && row.option != FacialHair::CleanShaven)
        .map(|row| row.option)
        .collect();
    look.facial_hair = if draw.chance(0.5) {
        draw.pick(&facial).unwrap_or_default()
    } else {
        FacialHair::CleanShaven
    };
    let options = face::editor_options(descriptor);
    if let Some(preset) = options["presets"]
        .as_array()
        .and_then(|presets| (!presets.is_empty()).then(|| &presets[draw.index(presets.len())]))
    {
        look = with_preset(look, preset);
    }
    let mut codes = look.face.codes();
    for row in features(descriptor) {
        if draw.chance(0.5) {
            let ids: Vec<_> = row.options.iter().map(|(id, _)| *id).collect();
            if let Some(id) = draw.pick(&ids) {
                codes[row.feature as usize] = row.feature.option_code(id).unwrap_or(0);
            }
        }
    }
    look.face = Face::from_codes(codes).unwrap_or(Face::DEFAULT);
    for control in options["controls"].as_array().into_iter().flatten() {
        let Some(control) = control["id"].as_str().and_then(FaceControl::from_key) else {
            continue;
        };
        let value = look.detail.control_value(control) + (draw.unit() - 0.5) * 0.3;
        look.detail.controls[control as usize] = value_byte(value.clamp(0., 1.));
    }
    if options["skinTone"].is_object() {
        // Any byte is a tone between the declared stops.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let tone = (draw.unit() * 255.).round() as u8;
        look.skin_tone = tone;
    }
    let keyed = |list: &str| -> Vec<String> {
        options[list]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| option["id"].as_str().map(str::to_owned))
            .collect()
    };
    let irises: Vec<_> = keyed("irises")
        .iter()
        .filter_map(|key| Iris::from_key(key))
        .collect();
    look.detail.iris = draw.pick(&irises).unwrap_or_default();
    // Mostly the younger ages: the first three declared.
    let ages: Vec<_> = keyed("ages")
        .iter()
        .filter_map(|key| Age::from_key(key))
        .collect();
    look.detail.age = draw
        .pick(&ages[..ages.len().min(3)])
        .unwrap_or(look.detail.age);
    for key in keyed("marks") {
        let Some(mark) = Mark::from_key(&key) else {
            continue;
        };
        if draw.chance(0.15) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let strength = ((0.3 + draw.unit() * 0.5) * 255.).round() as u8;
            look.detail.marks[mark as usize] = strength;
        }
    }
    for param in morphs(descriptor) {
        // Gentle: within a fifth of neutral either way.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let value = ((0.3 + draw.unit() * 0.4) * f32::from(PHYSIQUE_SCALE)).round() as u16;
        look.physique = look.physique.with(param, value).unwrap_or(look.physique);
    }
    look.cosmetic()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(bust: bool) -> Value {
        let mut controls = serde_json::json!({
            "gluteFullness": {"lower": "glute.flat", "upper": "glute.full"},
            "jawProjection": {"lower": "jaw.back", "upper": "jaw.forward"},
            "frame": {"lower": "frame.narrow", "upper": "frame.broad"},
        });
        if bust {
            controls["bustFullness"] =
                serde_json::json!({"lower": "bust.small", "upper": "bust.full"});
        }
        serde_json::json!({
            "physique": {"controls": controls},
            "face": {
                "features": [
                    {"id": "face", "label": "Face shape", "default": "face.base", "options": [
                        {"id": "face.base", "label": "Base"}, {"id": "face.broad", "label": "Broad jaw"},
                        {"id": "face.narrow", "label": "Narrow"}, {"id": "face.unknown", "label": "?"}]},
                    {"id": "eyes", "label": "Eyes", "default": "eyes.base", "options": [
                        {"id": "eyes.base", "label": "Base"}, {"id": "eyes.large", "label": "Large"}]},
                ],
                "controlOrder": ["noseTip"],
                "controls": {"noseTip": {"label": "Nose tip", "group": "nose",
                    "lower": "nose.tip.down", "upper": "nose.tip.up"}},
                "presets": [{"id": "face.preset.stern", "label": "Stern",
                    "controls": {"noseTip": 0.9}, "features": {"face": "face.broad"}}],
            },
            "ages": {"options": [{"id": "age.base", "label": "Adult"}, {"id": "age.old", "label": "Old"}]},
            "complexion": {"irises": {"options": [{"id": "iris.blue", "label": "Blue"}]}},
        })
    }

    #[test]
    fn the_offered_features_and_morphs_are_the_descriptors() {
        let rows = features(&descriptor(false));
        assert_eq!(rows.len(), 2, "nose and mouth are not declared");
        assert_eq!(rows[0].feature, FaceFeature::Face);
        assert_eq!(
            rows[0]
                .options
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            ["face.base", "face.broad", "face.narrow"],
            "an option the durable look lacks is left out"
        );
        assert_eq!(
            morphs(&descriptor(false)),
            [
                PhysiqueParam::GluteFullness,
                PhysiqueParam::JawWidth,
                PhysiqueParam::JawProjection
            ]
        );
        assert_eq!(morphs(&descriptor(true))[0], PhysiqueParam::BustFullness);
        assert!(morphs(&Value::Null).is_empty());
    }

    #[test]
    fn a_preset_sets_the_face_and_reset_restores_it() {
        let preset = &face::editor_options(&descriptor(false))["presets"][0];
        let mut look = Appearance::DEFAULT;
        look.hair = mmorpg_core::HairStyle::Bald;
        let shaped = with_preset(look, preset);
        assert_eq!(shaped.face.option(FaceFeature::Face), "face.broad");
        assert!(shaped.detail.control_value(FaceControl::NoseTip) > 0.85);
        assert_eq!(shaped.hair, mmorpg_core::HairStyle::Bald, "hair is kept");
        let reset = without_preset(shaped);
        assert_eq!(reset.face, Face::DEFAULT);
        assert_eq!(
            reset.detail.controls,
            mmorpg_core::FaceDetail::DEFAULT.controls
        );
    }

    #[test]
    fn a_random_look_is_deterministic_and_only_what_the_body_offers() {
        let descriptor = descriptor(false);
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..64 {
            let look = random_look(Figure::Female, &descriptor, seed);
            assert_eq!(look, random_look(Figure::Female, &descriptor, seed));
            assert_eq!(look, look.cosmetic(), "retired physique stays neutral");
            assert!(hair::HAIR[look.hair.code() as usize].offered(Figure::Female));
            assert_eq!(
                look.facial_hair,
                FacialHair::CleanShaven,
                "no beards on her body"
            );
            assert_eq!(
                look.face.option(FaceFeature::Nose),
                "nose.base",
                "undeclared"
            );
            assert!(matches!(look.detail.iris, Iris::Brown | Iris::Blue));
            assert!(matches!(look.detail.age, Age::Adult | Age::Old));
            assert_eq!(
                look.physique.get(PhysiqueParam::BustFullness),
                mmorpg_core::PHYSIQUE_NEUTRAL,
                "no bust target declared"
            );
            seen.insert(look.hair);
        }
        assert!(seen.len() > 3, "seeds vary the look: {seen:?}");
        let man = random_look(Figure::Male, &descriptor, 7);
        assert!(hair::HAIR[man.hair.code() as usize].offered(Figure::Male));
    }
}
