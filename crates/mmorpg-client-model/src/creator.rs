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
    /// Head and shoulders (#1528), where a hairstyle's length and a beard read.
    Portrait,
}

impl Framing {
    /// How far the stage camera has moved from the whole figure (0) toward the face close-up
    /// (1); both clients ease between these amounts when the framing changes.
    #[must_use]
    pub const fn close_up(self) -> f32 {
        match self {
            Self::FullBody => 0.0,
            Self::Portrait => 0.7,
            Self::Face => 1.0,
        }
    }

    /// Whether the preview shows the head bare (#1374, #1528): the face close-up always does,
    /// and the portrait does until the player picks a head style there (`headwear_picked`), so
    /// the hair being chosen is never hidden under the class hood. The chosen headwear is kept
    /// either way.
    #[must_use]
    pub const fn bare_head(self, headwear_picked: bool) -> bool {
        match self {
            Self::FullBody => false,
            Self::Face => true,
            Self::Portrait => !headwear_picked,
        }
    }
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
            Self::Body => Framing::FullBody,
            Self::Hair => Framing::Portrait,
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

/// One step of creating a new character (#1528), in screen order: the class, then the body and
/// its cosmetic shape, the face, the hair, and last the name with a review of the look and the
/// class's actual starter equipment. Every step but the class and the name is optional: its
/// choices start from the class's default look, and **Skip to name** goes straight to the last
/// step. Any step can be revisited without losing the draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, strum::VariantArray)]
#[serde(rename_all = "kebab-case")]
pub enum CreationStep {
    Class,
    Body,
    Face,
    Hair,
    Review,
}

impl CreationStep {
    /// Every step in screen order.
    pub const ALL: [Self; 5] = [
        Self::Class,
        Self::Body,
        Self::Face,
        Self::Hair,
        Self::Review,
    ];

    /// The stable id both clients key their steps by.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Body => "body",
            Self::Face => "face",
            Self::Hair => "hair",
            Self::Review => "review",
        }
    }

    /// The short name in the step rail.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Class => "Class",
            Self::Body => "Body",
            Self::Face => "Face",
            Self::Hair => "Hair",
            Self::Review => "Name",
        }
    }

    /// The step's heading.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Class => "Choose your class",
            Self::Body => "Choose your body",
            Self::Face => "Shape the face",
            Self::Hair => "Hair & facial hair",
            Self::Review => "Begin your story",
        }
    }

    /// One line under the heading saying what the step decides.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Class => "Your calling sets your abilities and starter gear",
            Self::Body => "Same stature for everyone; shape is cosmetic only",
            Self::Face => "A close-up of the head; drag to turn it",
            Self::Hair => "Hidden under hood and helm; beards stay",
            Self::Review => "Name your hero and check the look",
        }
    }

    /// The creator groups the step edits, in order; the first opens with the step.
    #[must_use]
    pub const fn groups(self) -> &'static [CreatorGroup] {
        match self {
            Self::Class | Self::Review => &[],
            Self::Body => &[CreatorGroup::Body],
            Self::Face => &[
                CreatorGroup::Face,
                CreatorGroup::Eyes,
                CreatorGroup::NoseMouth,
                CreatorGroup::Skin,
            ],
            Self::Hair => &[CreatorGroup::Hair],
        }
    }

    /// The framing the preview takes when the step opens: its first group's, else the whole
    /// figure (the class and its gear, the finished character).
    #[must_use]
    pub const fn framing(self) -> Framing {
        match self.groups().first() {
            Some(group) => group.framing(),
            None => Framing::FullBody,
        }
    }

    /// Whether the step may be skipped: everything between the class and the name.
    #[must_use]
    pub const fn optional(self) -> bool {
        matches!(self, Self::Body | Self::Face | Self::Hair)
    }

    /// The step's position, from 0.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The step at `index`, clamped to the steps there are.
    #[must_use]
    pub const fn at(index: usize) -> Self {
        let last = Self::ALL.len() - 1;
        Self::ALL[if index > last { last } else { index }]
    }

    /// The next step, staying on the last.
    #[must_use]
    pub const fn next(self) -> Self {
        Self::at(self.index() + 1)
    }

    /// The previous step, staying on the first.
    #[must_use]
    pub const fn previous(self) -> Self {
        Self::at(self.index().saturating_sub(1))
    }

    /// The step a creator group is edited in.
    #[must_use]
    pub const fn of_group(group: CreatorGroup) -> Self {
        match group {
            CreatorGroup::Body => Self::Body,
            CreatorGroup::Face
            | CreatorGroup::Eyes
            | CreatorGroup::NoseMouth
            | CreatorGroup::Skin => Self::Face,
            CreatorGroup::Hair => Self::Hair,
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
    let steps: Vec<_> = CreationStep::ALL
        .into_iter()
        .map(|step| {
            serde_json::json!({
                "id": step.id(),
                "label": step.label(),
                "title": step.title(),
                "hint": step.hint(),
                "groups": step.groups().iter().map(|group| group.id()).collect::<Vec<_>>(),
                "framing": step.framing(),
                "optional": step.optional(),
            })
        })
        .collect();
    let framings: serde_json::Map<_, _> = [Framing::FullBody, Framing::Portrait, Framing::Face]
        .into_iter()
        .map(|framing| {
            (
                serde_json::to_value(framing)
                    .ok()
                    .and_then(|id| id.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                framing.close_up().into(),
            )
        })
        .collect();
    serde_json::json!({
        "groups": groups,
        "steps": steps,
        "framings": framings,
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
    fn creation_steps_cover_every_group_once_in_screen_order() {
        assert_eq!(CreationStep::ALL.as_slice(), CreationStep::VARIANTS);
        let grouped: Vec<_> = CreationStep::ALL
            .iter()
            .flat_map(|step| step.groups().iter().copied())
            .collect();
        assert_eq!(
            grouped,
            CreatorGroup::ALL,
            "each group in one step, in order"
        );
        for group in CreatorGroup::ALL {
            assert!(CreationStep::of_group(group).groups().contains(&group));
        }
        assert_eq!(CreationStep::Face.framing(), Framing::Face);
        assert_eq!(CreationStep::Review.framing(), Framing::FullBody);
        assert!(!CreationStep::Class.optional() && !CreationStep::Review.optional());
        assert_eq!(CreationStep::Class.previous(), CreationStep::Class);
        assert_eq!(CreationStep::Review.next(), CreationStep::Review);
        assert_eq!(CreationStep::at(9), CreationStep::Review);
        let layout = layout();
        assert_eq!(layout["steps"][2]["groups"][3], "skin");
        assert_eq!(layout["steps"][4]["title"], "Begin your story");
        assert_eq!(layout["framings"]["portrait"], 0.7_f32);
        assert_eq!(CreatorGroup::Hair.framing(), Framing::Portrait);
        assert!(Framing::Portrait.bare_head(false) && !Framing::Portrait.bare_head(true));
        assert!(Framing::Face.bare_head(true) && !Framing::FullBody.bare_head(false));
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
