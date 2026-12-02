//! The player appearance resolver both clients draw (#1371, #1373): a player's body base (the sex
//! of its class choice) and its projected public look become the generic body to draw, the
//! hairstyle and facial hair that body shows, their tints, the face options and the cosmetic morph
//! weights. Renderer-neutral: the native client applies the result to its models, the browser
//! receives it through `mmorpg-wasm`'s unit frame as [`PlayerLook::key`].
//!
//! Equipment stays the source of what is worn (#1338): the garments come from the outfit and the
//! equipped drops, never from here, and a hood or helm among them hides the hair. A choice the
//! drawn body does not offer ([`super::hair`]'s fit catalogue) shows that body's default and stays
//! saved: the woman's body has no buzzed or parted hair, so those show her long hair, and no
//! beards, so she shows clean-shaven.

use std::collections::BTreeMap;

use mmorpg_core::{
    AppearanceView, Face, FaceControl, FaceDetail, FaceFeature, FacialHair, HairColour, HairStyle,
    Mark, PhysiqueParam, Sex,
};

use super::hair::{self, Fit};
use super::imported::Figure;

/// A player's resolved look.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PlayerLook {
    /// The generic body: the man's or the woman's.
    pub figure: Figure,
    /// The hairstyle the body shows; `None` is bald.
    pub hair: Option<HairStyle>,
    pub hair_colour: HairColour,
    pub face: Face,
    /// The cosmetic morphs in [`PhysiqueParam::COSMETIC`] order, `0..=255` for `[0, 1]`.
    pub morphs: [u8; 4],
    /// The stubble or beard the body shows (#1373); `None` is clean-shaven.
    pub facial_hair: Option<FacialHair>,
    /// The colour of the eyebrows, stubble and beard: their own or the hair's.
    pub facial_colour: HairColour,
    /// The skin tone (#1372), `0..=255` for `[0, 1]` of the body's tone stops.
    pub skin_tone: u8,
    /// The face's controls, iris, age and marks (#1372); the default for a player beyond the
    /// viewer's nearest (`mmorpg_core::MAX_FACE_DETAILS`).
    pub detail: FaceDetail,
}

impl PlayerLook {
    /// The look of a player of `sex` whose projected look is `look`; `None` (not yet received)
    /// draws the default look on that body.
    #[must_use]
    pub fn resolve(sex: Sex, look: Option<&AppearanceView>) -> Self {
        let look = look.copied().unwrap_or(AppearanceView::DEFAULT);
        let figure = match sex {
            Sex::Female => Figure::Female,
            Sex::Male => Figure::Male,
        };
        let hair = match look.hair {
            HairStyle::Bald => None,
            style if hair::hair_option(style).offered(figure) => Some(style),
            // A style the body lacks shows its default (the woman's long hair).
            _ => Some(hair::default_hair(figure)),
        };
        let facial_hair = Some(look.facial_hair).filter(|option| {
            *option != FacialHair::CleanShaven && hair::facial_hair_option(*option).offered(figure)
        });
        Self {
            figure,
            hair,
            hair_colour: look.hair_colour,
            face: look.face,
            morphs: look.morphs,
            facial_hair,
            facial_colour: look.facial_colour(),
            skin_tone: look.skin_tone,
            detail: look.detail,
        }
    }

    /// The skin tone in `[0, 1]`.
    #[must_use]
    pub fn skin_tone_value(&self) -> f32 {
        f32::from(self.skin_tone) / 255.
    }

    /// The kits' tint id of the hair colour (`tint.brown`).
    #[must_use]
    pub const fn tint(&self) -> &'static str {
        hair::colour_option(self.hair_colour).tint
    }

    /// The kits' tint id of the eyebrows', stubble's and beard's colour.
    #[must_use]
    pub const fn facial_tint(&self) -> &'static str {
        hair::colour_option(self.facial_colour).tint
    }

    /// The kit entry of the drawn style (`hair.simple-parted`); `None` when bald.
    #[must_use]
    pub const fn hair_entry(&self) -> Option<&'static str> {
        match self.hair {
            Some(style) => hair::hair_option(style).entry,
            None => None,
        }
    }

    /// The drawn style's kit entry and its fit on this body; `None` when bald.
    #[must_use]
    pub const fn hair_piece(&self) -> Option<(&'static str, Fit)> {
        let Some(style) = self.hair else {
            return None;
        };
        let row = hair::hair_option(style);
        match (row.entry, row.fit(self.figure)) {
            (Some(entry), Some(fit)) => Some((entry, fit)),
            _ => None,
        }
    }

    /// The hair kit beard entry this look wears (`beard.full`), if any.
    #[must_use]
    pub const fn beard_entry(&self) -> Option<&'static str> {
        match self.facial_hair {
            Some(option) => match hair::facial_hair_option(option).piece {
                hair::FacialPiece::Beard(entry) => Some(entry),
                hair::FacialPiece::None | hair::FacialPiece::Stubble => None,
            },
            None => None,
        }
    }

    /// Whether the head shows the painted stubble.
    #[must_use]
    pub fn stubble(&self) -> bool {
        self.facial_hair == Some(FacialHair::Stubble)
    }

    /// The chosen option id of each face feature, by feature id.
    #[must_use]
    pub fn face_options(&self) -> [(&'static str, &'static str); mmorpg_core::FACE_FEATURES] {
        FaceFeature::ALL.map(|feature| (feature.key(), self.face.option(feature)))
    }

    /// The cosmetic morphs by canonical key, normalized to `[0, 1]` with 0.5 neutral.
    #[must_use]
    pub fn physique(&self) -> [(&'static str, f32); 4] {
        let view = AppearanceView {
            morphs: self.morphs,
            ..AppearanceView::DEFAULT
        };
        let mut index = 0;
        PhysiqueParam::COSMETIC.map(|param| {
            let value = view.morph(index);
            index += 1;
            (param.key(), value)
        })
    }

    /// The look as one line for the browser's unit frame: `figure body;hair or -;tint;feature=
    /// option,…;morph key=normalized value,…;facial hair or -;facial tint;skin tone;iris;age;
    /// control=value,…;mark=strength,…` (#1372: the controls away from 0.5 and the marks above 0,
    /// each normalized; the iris and age by their stable keys), e.g.
    /// `humanoid.body.female;long;tint.blond;face=face.narrow,eyes=eyes.large,nose=nose.base,
    /// mouth=mouth.full;bustFullness=1,…;-;tint.blond;0.2;brown;adult;;`. Equal looks give equal
    /// lines.
    #[must_use]
    pub fn key(&self) -> String {
        let detail = &self.detail;
        let controls: Vec<String> = FaceControl::ALL
            .into_iter()
            .filter(|control| detail.control(*control) != FaceDetail::NEUTRAL)
            .map(|control| format!("{}={}", control.key(), detail.control_value(control)))
            .collect();
        let marks: Vec<String> = Mark::ALL
            .into_iter()
            .filter(|mark| detail.marks[*mark as usize] != 0)
            .map(|mark| format!("{}={}", mark.key(), detail.mark(mark)))
            .collect();
        format!(
            "{};{};{};{};{};{}",
            self.base_key(),
            self.skin_tone_value(),
            detail.iris.key(),
            detail.age.key(),
            controls.join(","),
            marks.join(",")
        )
    }

    /// The #1373 part of [`Self::key`]: body, hair, face options, morphs and facial hair.
    fn base_key(&self) -> String {
        let face: Vec<String> = self
            .face_options()
            .iter()
            .map(|(feature, option)| format!("{feature}={option}"))
            .collect();
        let morphs: Vec<String> = self
            .physique()
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        format!(
            "{};{};{};{};{};{};{}",
            self.figure.body(),
            self.hair.map_or("-", HairStyle::key),
            self.tint(),
            face.join(","),
            morphs.join(","),
            self.facial_hair.map_or("-", FacialHair::key),
            self.facial_tint()
        )
    }

    /// The body's morph-target weights for this look from its `humanoid-appearance` descriptor:
    /// each face feature's chosen option, then each cosmetic physique control's lower or upper
    /// target, and the jaw width composed onto the face keys (`face.broad`, `face.narrow`) as
    /// the browser does. Weights are in `[0, 1]`; a control the descriptor lacks adds nothing.
    #[must_use]
    pub fn morph_weights(&self, descriptor: &serde_json::Value) -> BTreeMap<String, f32> {
        let mut weights: BTreeMap<String, f32> = BTreeMap::new();
        let features = descriptor["face"]["features"].as_array();
        for (feature, option) in self.face_options() {
            let Some(feature) = features
                .into_iter()
                .flatten()
                .find(|candidate| candidate["id"] == feature)
            else {
                continue;
            };
            let options = feature["options"].as_array().into_iter().flatten();
            let chosen = options
                .clone()
                .find(|candidate| candidate["id"] == option)
                .or_else(|| {
                    options
                        .clone()
                        .find(|candidate| candidate["id"] == feature["default"])
                });
            for (target, weight) in chosen
                .and_then(|chosen| chosen["morphs"].as_object())
                .into_iter()
                .flatten()
            {
                #[allow(clippy::cast_possible_truncation)]
                let weight = weight.as_f64().unwrap_or(0.) as f32;
                if weight > 0. {
                    weights.insert(target.clone(), weight);
                }
            }
        }
        weights.extend(self.build_weights(descriptor));
        // The face controls and the age (#1372), on targets of their own.
        for (target, weight) in super::face::morph_weights(descriptor, &self.detail) {
            let entry = weights.entry(target).or_default();
            *entry = (*entry + weight).min(1.);
        }
        // The jaw width composes with the chosen face option, which set these keys already.
        let jaw = self
            .physique()
            .into_iter()
            .find(|(key, _)| *key == PhysiqueParam::JawWidth.key())
            .map_or(0., |(_, value)| signed(value));
        for (target, part) in [("face.broad", jaw.max(0.)), ("face.narrow", (-jaw).max(0.))] {
            if part > 0. {
                let weight = weights.entry(target.to_owned()).or_default();
                *weight = (*weight + part).min(1.);
            }
        }
        weights
    }

    /// The build part of [`Self::morph_weights`]: each cosmetic physique control the descriptor
    /// declares (bust and glute fullness, jaw projection) to its lower or upper target. The
    /// garments take these (#1338); the face options and jaw width are the body's own.
    #[must_use]
    pub fn build_weights(&self, descriptor: &serde_json::Value) -> BTreeMap<String, f32> {
        let controls = &descriptor["physique"]["controls"];
        let mut weights = BTreeMap::new();
        for (key, value) in self.physique() {
            if key == PhysiqueParam::JawWidth.key() {
                continue;
            }
            let value = signed(value);
            let control = &controls[key];
            let (Some(lower), Some(upper)) = (control["lower"].as_str(), control["upper"].as_str())
            else {
                continue;
            };
            for (target, part) in [(lower, (-value).max(0.)), (upper, value.max(0.))] {
                if part > 0. {
                    weights.insert(target.to_owned(), part);
                }
            }
        }
        weights
    }
}

/// The scale a player body's held and carried items take about their grips (#1370, #1371): both
/// player bodies stand at the one player stature, so the woman's body is lifted by one over her
/// `stature.ofMale`; her weapons, throwables and carried loads take `ofMale` back and keep the
/// man's world size. It is the body `humanoid-appearance` descriptor's `stature.ofMale` (the
/// browser's `playerStatureScale` inverted), 1 for the man or a descriptor without one. Headwear,
/// hair and garments follow the body and take none.
#[must_use]
pub fn held_item_scale(descriptor: &serde_json::Value) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    descriptor["stature"]["ofMale"]
        .as_f64()
        .filter(|of_male| of_male.is_finite() && *of_male > 0. && *of_male <= 2.)
        .map_or(1., |of_male| of_male as f32)
}

/// A normalized morph in `[-1, 1]`, 0 neutral.
fn signed(value: f32) -> f32 {
    ((value - 0.5) * 2.).clamp(-1., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(hair: HairStyle) -> AppearanceView {
        AppearanceView {
            hair,
            hair_colour: HairColour::Blond,
            face: Face::from_codes([2, 1, 0, 1]).unwrap(),
            morphs: [255, 128, 0, 128],
            ..AppearanceView::DEFAULT
        }
    }

    #[test]
    fn the_body_follows_the_sex_and_offers_only_its_own_hair() {
        let man = PlayerLook::resolve(Sex::Male, Some(&view(HairStyle::Buzzed)));
        assert_eq!(man.figure, Figure::Male);
        assert_eq!(man.hair, Some(HairStyle::Buzzed));
        let woman = PlayerLook::resolve(Sex::Female, Some(&view(HairStyle::Buzzed)));
        assert_eq!(woman.figure, Figure::Female);
        assert_eq!(woman.hair, Some(HairStyle::Long), "her body's default");
        let bald = PlayerLook::resolve(Sex::Female, Some(&view(HairStyle::Bald)));
        assert_eq!(bald.hair, None);
        let unknown = PlayerLook::resolve(Sex::Male, None);
        assert_eq!(unknown.hair, Some(HairStyle::Parted));
        assert_eq!(unknown.tint(), "tint.brown");
        assert_eq!(unknown.facial_hair, None);
        assert_eq!(
            woman.key(),
            "humanoid.body.female;long;tint.blond;face=face.narrow,eyes=eyes.large,nose=nose.base,\
             mouth=mouth.full;bustFullness=1,gluteFullness=0.5,jawWidth=0,jawProjection=0.5;-;\
             tint.blond;0.2;brown;adult;;"
        );
    }

    #[test]
    fn fitted_styles_and_facial_hair_follow_the_catalogue() {
        let coils = |sex| PlayerLook::resolve(sex, Some(&view(HairStyle::ShortCoils)));
        let man = coils(Sex::Male);
        let woman = coils(Sex::Female);
        assert_eq!(man.hair, Some(HairStyle::ShortCoils));
        assert_eq!(
            woman.hair,
            Some(HairStyle::ShortCoils),
            "fitted to her head too"
        );
        assert_eq!(man.hair_piece().map(|(_, fit)| fit.variant), Some("male"));
        assert_eq!(
            woman.hair_piece(),
            Some((
                "hair.short-coils",
                hair::Fit {
                    kit: hair::HairKit::Textured,
                    variant: "female"
                }
            ))
        );
        let buns = PlayerLook::resolve(Sex::Male, Some(&view(HairStyle::Buns)));
        assert_eq!(buns.hair, Some(HairStyle::Parted), "the man has no buns");
        let bearded = AppearanceView {
            facial_hair: FacialHair::FullBeard,
            facial_hair_colour: Some(HairColour::Grey),
            ..view(HairStyle::Receding)
        };
        let man = PlayerLook::resolve(Sex::Male, Some(&bearded));
        assert_eq!(man.facial_hair, Some(FacialHair::FullBeard));
        assert_eq!(man.beard_entry(), Some("beard.full"));
        assert_eq!((man.tint(), man.facial_tint()), ("tint.blond", "tint.grey"));
        assert!(man.key().contains(";full-beard;tint.grey;"));
        let woman = PlayerLook::resolve(Sex::Female, Some(&bearded));
        assert_eq!(woman.facial_hair, None, "her body has no beards");
        assert_eq!(woman.hair, Some(HairStyle::Long));
        let stubble = AppearanceView {
            facial_hair: FacialHair::Stubble,
            ..view(HairStyle::Bald)
        };
        let man = PlayerLook::resolve(Sex::Male, Some(&stubble));
        assert!(man.stubble());
        assert_eq!(man.beard_entry(), None);
        assert_eq!(man.facial_tint(), "tint.blond", "it follows the hair");
    }

    #[test]
    fn the_face_detail_resolves_into_the_key_and_the_morphs() {
        let mut detail = FaceDetail {
            iris: mmorpg_core::Iris::Blue,
            age: mmorpg_core::Age::Old,
            ..FaceDetail::DEFAULT
        };
        detail.controls[FaceControl::CheekFullness as usize] = 255;
        detail.marks[Mark::Freckles as usize] = 255;
        let look = PlayerLook::resolve(
            Sex::Male,
            Some(&AppearanceView {
                skin_tone: 255,
                detail,
                ..AppearanceView::DEFAULT
            }),
        );
        assert_eq!(look.detail, detail, "every body keeps the saved detail");
        assert!(
            look.key()
                .ends_with(";1;blue;old;cheekFullness=1;freckles=1"),
            "{}",
            look.key()
        );
        let descriptor = serde_json::json!({
            "face": {"controls": {"cheekFullness": {"lower": "cheeks.hollow", "upper": "cheeks.full"}}},
            "ages": {"options": [{"id": "age.old", "morphs": {"age.old": 1}}]},
        });
        let weights = look.morph_weights(&descriptor);
        assert_eq!(weights.get("cheeks.full"), Some(&1.));
        assert_eq!(weights.get("age.old"), Some(&1.));
        assert_ne!(look.key(), PlayerLook::resolve(Sex::Male, None).key());
    }

    #[test]
    fn held_items_take_the_bodys_stature_back() {
        let woman = serde_json::json!({"stature": {"ofMale": 0.93, "meters": 1.69}});
        assert!((held_item_scale(&woman) - 0.93).abs() < 1e-6);
        assert_eq!(
            held_item_scale(&serde_json::json!({"stature": {"ofMale": 1}})),
            1.
        );
        assert_eq!(held_item_scale(&serde_json::json!({})), 1.);
        assert_eq!(
            held_item_scale(&serde_json::json!({"stature": {"ofMale": 0}})),
            1.
        );
    }

    #[test]
    fn morph_weights_follow_the_descriptor() {
        let descriptor = serde_json::json!({
            "face": {"features": [
                {"id": "face", "default": "face.base", "options": [
                    {"id": "face.base", "morphs": {}},
                    {"id": "face.narrow", "morphs": {"face.narrow": 1}},
                ]},
                {"id": "eyes", "default": "eyes.base", "options": [
                    {"id": "eyes.base", "morphs": {}},
                    {"id": "eyes.large", "morphs": {"eyes.large": 1}},
                ]},
            ]},
            "physique": {"controls": {
                "bustFullness": {"lower": "bust.small", "upper": "bust.full"},
            }},
        });
        let look = PlayerLook::resolve(Sex::Female, Some(&view(HairStyle::Long)));
        let weights = look.morph_weights(&descriptor);
        assert_eq!(weights.get("face.narrow"), Some(&1.));
        assert_eq!(weights.get("eyes.large"), Some(&1.));
        assert_eq!(weights.get("bust.full"), Some(&1.));
        assert_eq!(weights.get("bust.small"), None);
        // Jaw width 0 narrows the face fully; it was narrow already.
        assert_eq!(weights.get("face.broad"), None);
        let neutral = PlayerLook::resolve(Sex::Female, None).morph_weights(&descriptor);
        assert!(
            neutral.is_empty(),
            "the default look is the average body: {neutral:?}"
        );
    }
}
