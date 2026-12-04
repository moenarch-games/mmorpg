//! The character creator's shared screen model (#1374): how both clients group the durable
//! look's options, which camera framing each group previews with, and the editing session that
//! keeps a change reversible until the player leaves the editor.
//!
//! The options themselves are not decided here: which hairstyles, face controls, irises, ages,
//! marks, presets and body morphs a body offers is its published capability metadata
//! (`mmorpg_presentation::units::{hair, face}::editor_options`), and the look is the one durable
//! [`Appearance`] the zone validates and stores. This model only says where each option sits, so
//! the browser's Appearance section and the native editor present the same six groups in the
//! same order with the same framing. Nothing here is gameplay: appearance is cosmetic only
//! (Atlas 5.1.i1370), with one stature and no size or stat control.
use mmorpg_core::{Appearance, FaceFeature};
use serde::Serialize;

/// One group of the creator, in screen order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, strum::VariantArray)]
#[serde(rename_all = "kebab-case")]
pub enum CreatorGroup {
    /// The body base (fixed at creation, one stature) and its retained cosmetic morphs.
    Body,
    /// The authored starting presets, face shape, face and cheek, jaw and chin controls.
    Face,
    /// The eye shape, iris, brow and eye controls.
    Eyes,
    /// The nose and mouth shapes and their controls.
    NoseMouth,
    /// The skin tone, age and complexion marks.
    Skin,
    /// Hairstyle, hair colour, facial hair and its colour, and the viewer's headwear.
    Hair,
}

/// How the preview camera frames a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Framing {
    /// The whole figure on the turntable.
    FullBody,
    /// A close-up of the head, where eyes, nose and mouth read.
    Face,
}

impl CreatorGroup {
    /// Every group in screen order.
    pub const ALL: [Self; 6] = [
        Self::Body,
        Self::Face,
        Self::Eyes,
        Self::NoseMouth,
        Self::Skin,
        Self::Hair,
    ];

    /// The stable id both clients key their controls by.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Body => "body",
            Self::Face => "face",
            Self::Eyes => "eyes",
            Self::NoseMouth => "nose-mouth",
            Self::Skin => "skin",
            Self::Hair => "hair",
        }
    }

    /// The group's heading.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Body => "Body",
            Self::Face => "Face",
            Self::Eyes => "Eyes & brows",
            Self::NoseMouth => "Nose & mouth",
            Self::Skin => "Skin & complexion",
            Self::Hair => "Hair & facial hair",
        }
    }

    /// One line under the heading saying what the group changes.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Body => "Same stature for everyone; shape is cosmetic only",
            Self::Face => "Start from a preset, then shape the face",
            Self::Eyes => "Eye shape, colour and brows",
            Self::NoseMouth => "Nose, lips and mouth",
            Self::Skin => "Skin tone, age and marks",
            Self::Hair => "Hidden under hood and helm; beards stay",
        }
    }

    /// The framing the preview takes while the group is open.
    #[must_use]
    pub const fn framing(self) -> Framing {
        match self {
            Self::Body | Self::Hair => Framing::FullBody,
            Self::Face | Self::Eyes | Self::NoseMouth | Self::Skin => Framing::Face,
        }
    }

    /// The group of a discrete face feature's select.
    #[must_use]
    pub const fn of_feature(feature: FaceFeature) -> Self {
        match feature {
            FaceFeature::Face => Self::Face,
            FaceFeature::Eyes => Self::Eyes,
            FaceFeature::Nose | FaceFeature::Mouth => Self::NoseMouth,
        }
    }

    /// The group of a face control by the `group` its body descriptor declares for it
    /// (`face.controls.<id>.group`: face, jaw, brows, eyes, nose, mouth). An undeclared or new
    /// descriptor group sits with the face.
    #[must_use]
    pub fn of_control(group: &str) -> Self {
        match group {
            "brows" | "eyes" => Self::Eyes,
            "nose" | "mouth" | "lips" => Self::NoseMouth,
            _ => Self::Face,
        }
    }
}

/// An option of the durable look (or the viewer's headwear) outside the face features and
/// controls, each in one group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, strum::VariantArray)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    /// The retained cosmetic fullness morphs: bust and glute.
    BodyShape,
    /// The jaw width and projection morphs, kept with the physique but shaped with the face.
    Jaw,
    /// The body's authored face presets and Reset.
    FacePresets,
    Iris,
    SkinTone,
    Age,
    Marks,
    Hair,
    HairColour,
    FacialHair,
    FacialHairColour,
    /// The viewer's headwear: a preference of this client, not part of the durable look.
    Headwear,
}

impl Part {
    /// The part a cosmetic physique morph belongs to.
    #[must_use]
    pub const fn of_physique(param: mmorpg_core::PhysiqueParam) -> Self {
        match param {
            mmorpg_core::PhysiqueParam::JawWidth | mmorpg_core::PhysiqueParam::JawProjection => {
                Self::Jaw
            }
            _ => Self::BodyShape,
        }
    }

    #[must_use]
    pub const fn group(self) -> CreatorGroup {
        match self {
            Self::BodyShape => CreatorGroup::Body,
            Self::FacePresets | Self::Jaw => CreatorGroup::Face,
            Self::Iris => CreatorGroup::Eyes,
            Self::SkinTone | Self::Age | Self::Marks => CreatorGroup::Skin,
            Self::Hair
            | Self::HairColour
            | Self::FacialHair
            | Self::FacialHairColour
            | Self::Headwear => CreatorGroup::Hair,
        }
    }
}

/// One editing session of a look (#1374): the look the editor opened with and the look being
/// shown. Every change is the player's draft until they leave the editor; [`Self::revert`] puts
/// back the opened look, so trying presets, randomizing or dragging a slider is always
/// reversible. When a change is kept is each client's own saving rule (the browser keeps a stored
/// character's change at once, Atlas 6.4.i1331; a new character's look is kept by Create).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookSession {
    opened: Appearance,
    look: Appearance,
}

impl LookSession {
    /// A session over `look`, as saved.
    #[must_use]
    pub const fn new(look: Appearance) -> Self {
        Self { opened: look, look }
    }

    /// The look being shown.
    #[must_use]
    pub const fn look(&self) -> Appearance {
        self.look
    }

    /// The look the session opened with.
    #[must_use]
    pub const fn opened(&self) -> Appearance {
        self.opened
    }

    /// Shows `look`, held to its cosmetic values.
    pub fn set(&mut self, look: Appearance) {
        self.look = look.cosmetic();
    }

    /// Whether the shown look differs from the opened one.
    #[must_use]
    pub fn edited(&self) -> bool {
        self.look != self.opened
    }

    /// Puts back the opened look.
    pub fn revert(&mut self) {
        self.look = self.opened;
    }

    /// Makes the shown look the opened one (after it was kept).
    pub fn keep(&mut self) {
        self.opened = self.look;
    }
}

/// The creator layout both clients present: the groups in order with their headings, hints and
/// framing, and each part's group. The browser reads it through `mmorpg-wasm`'s `creatorModel`.
#[must_use]
pub fn layout() -> serde_json::Value {
    let groups: Vec<_> = CreatorGroup::ALL
        .into_iter()
        .map(|group| {
            serde_json::json!({
                "id": group.id(),
                "label": group.label(),
                "hint": group.hint(),
                "framing": group.framing(),
            })
        })
        .collect();
    let parts: serde_json::Map<_, _> = <Part as strum::VariantArray>::VARIANTS
        .iter()
        .map(|part| {
            (
                serde_json::to_value(part)
                    .ok()
                    .and_then(|id| id.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                part.group().id().into(),
            )
        })
        .collect();
    let features: serde_json::Map<_, _> = FaceFeature::ALL
        .into_iter()
        .map(|feature| {
            (
                feature.key().to_owned(),
                CreatorGroup::of_feature(feature).id().into(),
            )
        })
        .collect();
    let controls: serde_json::Map<_, _> = ["face", "jaw", "brows", "eyes", "nose", "mouth"]
        .into_iter()
        .map(|group| {
            (
                group.to_owned(),
                CreatorGroup::of_control(group).id().into(),
            )
        })
        .collect();
    serde_json::json!({
        "groups": groups,
        "parts": parts,
        "features": features,
        "controlGroups": controls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{HairStyle, PhysiqueParam};
    use strum::VariantArray;

    #[test]
    fn every_option_sits_in_one_of_six_groups_in_screen_order() {
        assert_eq!(CreatorGroup::ALL.as_slice(), CreatorGroup::VARIANTS);
        let layout = layout();
        let ids: Vec<_> = layout["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| group["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["body", "face", "eyes", "nose-mouth", "skin", "hair"]);
        assert_eq!(layout["parts"]["body-shape"], "body");
        assert_eq!(layout["parts"]["jaw"], "face");
        assert_eq!(layout["parts"]["iris"], "eyes");
        assert_eq!(layout["parts"]["headwear"], "hair");
        assert_eq!(layout["features"]["mouth"], "nose-mouth");
        assert_eq!(layout["controlGroups"]["brows"], "eyes");
        assert_eq!(layout["controlGroups"]["jaw"], "face");
        assert_eq!(layout["groups"][0]["framing"], "full-body");
        assert_eq!(layout["groups"][2]["framing"], "face");
        // Every group holds something.
        for group in CreatorGroup::ALL {
            let parts = Part::VARIANTS.iter().any(|part| part.group() == group);
            let features = FaceFeature::ALL
                .into_iter()
                .any(|feature| CreatorGroup::of_feature(feature) == group);
            assert!(parts || features, "{group:?} is empty");
        }
    }

    #[test]
    fn a_session_is_reversible_and_cosmetic() {
        let saved = Appearance::DEFAULT;
        let mut session = LookSession::new(saved);
        assert!(!session.edited());
        let mut look = saved;
        look.hair = HairStyle::Bald;
        // A retired physique value is held neutral; only the cosmetic morphs are kept.
        look.physique = look
            .physique
            .with(PhysiqueParam::Height, 9_000)
            .unwrap()
            .with(PhysiqueParam::GluteFullness, 7_000)
            .unwrap();
        session.set(look);
        assert!(session.edited());
        assert_eq!(session.look().hair, HairStyle::Bald);
        assert_eq!(
            session.look().physique.get(PhysiqueParam::Height),
            mmorpg_core::PHYSIQUE_NEUTRAL
        );
        assert_eq!(
            session.look().physique.get(PhysiqueParam::GluteFullness),
            7_000
        );
        session.revert();
        assert_eq!(session.look(), saved);
        session.set(look);
        session.keep();
        assert!(!session.edited());
        assert_eq!(session.opened().hair, HairStyle::Bald);
    }
}
