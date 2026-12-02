//! A character's cosmetic appearance (#1371): one bounded descriptor of stable option codes, held
//! in the durable record and the canonical player, edited only through its owner's session and
//! projected to the players who see it.
//!
//! [`Appearance`] gathers every saved cosmetic choice: the physique morphs (#633, #1370), the
//! hairstyle and hair colour (#376), one option per face feature (#411), the facial hair with its
//! own colour (#1373), and the skin tone and [`FaceDetail`] (#1372): continuous face controls,
//! iris, age and complexion marks, each a published capability of both generic bodies
//! (asset-tooling #854, #855). The body base is the
//! sex chosen with the class ([`crate::ClassChoice`]); it is fixed at creation and not part of an
//! edit. Every option is a small stable code whose [`key`](HairStyle::key) is the id the browser
//! saves used, so old saves migrate by name. Code 0 is always the default, so a zeroed or missing
//! descriptor is the default look.
//!
//! Appearance is cosmetic only (Atlas 5.1.i1370): no value changes health, damage, collision,
//! reach, movement or timing. Which options a body offers is presentation's business (the female
//! body has no buzzed or parted hair and no beards): an option the drawn body lacks shows that body's default
//! while the choice itself is kept, so neither an older catalogue nor a body change erases it.

use crate::Physique;

/// A hairstyle: the kit hair the presentation draws, or none. Codes 0–3 are #1371's; the rest
/// (#1373) append, so every saved code keeps its meaning. Which body each style fits is
/// presentation's catalogue (`mmorpg_presentation::units::appearance::HAIR`).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HairStyle {
    #[default]
    Parted,
    Buzzed,
    Long,
    Bald,
    /// The woman's body's own buns.
    Buns,
    /// The hair kit's styles (#677) beyond #376's three.
    Receding,
    Swept,
    Balding,
    Tied,
    /// The textured hair kit's styles (asset-tooling #557), fitted to both bodies.
    ShortCoils,
    RoundedAfro,
    Cornrows,
    BoxBraids,
    BoxBraidsTied,
    LooseCurls,
    CurlyBun,
}

impl HairStyle {
    /// Every style in code order.
    pub const ALL: [Self; 16] = [
        Self::Parted,
        Self::Buzzed,
        Self::Long,
        Self::Bald,
        Self::Buns,
        Self::Receding,
        Self::Swept,
        Self::Balding,
        Self::Tied,
        Self::ShortCoils,
        Self::RoundedAfro,
        Self::Cornrows,
        Self::BoxBraids,
        Self::BoxBraidsTied,
        Self::LooseCurls,
        Self::CurlyBun,
    ];

    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        if (code as usize) < Self::ALL.len() {
            Some(Self::ALL[code as usize])
        } else {
            None
        }
    }

    /// The stable id the browser saves use (#376); the kit entry is `hair.<key>` except for
    /// parted (`hair.simple-parted`).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Parted => "parted",
            Self::Buzzed => "buzzed",
            Self::Long => "long",
            Self::Bald => "bald",
            Self::Buns => "buns",
            Self::Receding => "receding",
            Self::Swept => "swept",
            Self::Balding => "balding",
            Self::Tied => "tied",
            Self::ShortCoils => "short-coils",
            Self::RoundedAfro => "rounded-afro",
            Self::Cornrows => "cornrows",
            Self::BoxBraids => "box-braids",
            Self::BoxBraidsTied => "box-braids-tied",
            Self::LooseCurls => "loose-curls",
            Self::CurlyBun => "curly-bun",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.key() == key)
    }
}

/// A hair colour: one of the kits' hair tints; the eyebrows and facial hair follow it unless
/// [`Appearance::facial_hair_colour`] names their own. Grey (#1373) appends.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HairColour {
    #[default]
    Brown,
    Black,
    Blond,
    Grey,
}

impl HairColour {
    /// Every colour in code order.
    pub const ALL: [Self; 4] = [Self::Brown, Self::Black, Self::Blond, Self::Grey];

    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Brown),
            1 => Some(Self::Black),
            2 => Some(Self::Blond),
            3 => Some(Self::Grey),
            _ => None,
        }
    }

    /// The stable id the browser saves used (#376).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Brown => "brown",
            Self::Black => "black",
            Self::Blond => "blond",
            Self::Grey => "grey",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|colour| colour.key() == key)
    }

    /// The code of an optional colour (#1373): 0 for none (follow the hair), else the colour's
    /// code plus one.
    #[must_use]
    pub const fn optional_code(colour: Option<Self>) -> u8 {
        match colour {
            None => 0,
            Some(colour) => colour.code() + 1,
        }
    }

    /// The optional colour of `code` ([`Self::optional_code`]); `None` for an unknown code.
    #[must_use]
    pub const fn from_optional_code(code: u8) -> Option<Option<Self>> {
        if code == 0 {
            Some(None)
        } else {
            match Self::from_code(code - 1) {
                Some(colour) => Some(Some(colour)),
                None => None,
            }
        }
    }
}

/// Facial hair (#1373): explicit clean-shaven, the body's painted stubble or one hair kit beard
/// (#677). Bodies without facial hair (the woman's) show clean-shaven and keep the choice.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FacialHair {
    #[default]
    CleanShaven,
    Stubble,
    ShortBeard,
    FullBeard,
    LongBeard,
    Goatee,
    Moustache,
    Walrus,
}

impl FacialHair {
    /// Every option in code order.
    pub const ALL: [Self; 8] = [
        Self::CleanShaven,
        Self::Stubble,
        Self::ShortBeard,
        Self::FullBeard,
        Self::LongBeard,
        Self::Goatee,
        Self::Moustache,
        Self::Walrus,
    ];

    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        if (code as usize) < Self::ALL.len() {
            Some(Self::ALL[code as usize])
        } else {
            None
        }
    }

    /// The stable id saves use.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::CleanShaven => "clean-shaven",
            Self::Stubble => "stubble",
            Self::ShortBeard => "short-beard",
            Self::FullBeard => "full-beard",
            Self::LongBeard => "long-beard",
            Self::Goatee => "goatee",
            Self::Moustache => "moustache",
            Self::Walrus => "walrus",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|option| option.key() == key)
    }
}

/// Number of face features.
pub const FACE_FEATURES: usize = 4;

/// One face feature (#411): the bundles' `humanoid-appearance.face` features, each with the
/// options both generic bodies offer.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FaceFeature {
    Face,
    Eyes,
    Nose,
    Mouth,
}

impl FaceFeature {
    /// Every feature in code order.
    pub const ALL: [Self; FACE_FEATURES] = [Self::Face, Self::Eyes, Self::Nose, Self::Mouth];

    /// The bundles' feature id.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Face => "face",
            Self::Eyes => "eyes",
            Self::Nose => "nose",
            Self::Mouth => "mouth",
        }
    }

    /// The bundles' option ids in code order; code 0 is the feature's default.
    #[must_use]
    pub const fn options(self) -> &'static [&'static str] {
        match self {
            Self::Face => &["face.base", "face.broad", "face.narrow"],
            Self::Eyes => &["eyes.base", "eyes.large", "eyes.narrow"],
            Self::Nose => &["nose.base", "nose.broad", "nose.long"],
            Self::Mouth => &["mouth.base", "mouth.full", "mouth.thin"],
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.key() == key)
    }

    /// The code of the option id `option`, if this feature offers it.
    #[must_use]
    pub fn option_code(self, option: &str) -> Option<u8> {
        self.options()
            .iter()
            .position(|candidate| *candidate == option)
            .and_then(|code| u8::try_from(code).ok())
    }
}

/// One option code per [`FaceFeature`], each below that feature's option count.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Face([u8; FACE_FEATURES]);

impl Face {
    /// Every feature at its default.
    pub const DEFAULT: Self = Self([0; FACE_FEATURES]);

    /// From option codes in feature order; each must name an option of its feature.
    pub fn from_codes(codes: [u8; FACE_FEATURES]) -> Result<Self, InvalidAppearance> {
        let valid = FaceFeature::ALL
            .into_iter()
            .zip(codes)
            .all(|(feature, code)| usize::from(code) < feature.options().len());
        if valid {
            Ok(Self(codes))
        } else {
            Err(InvalidAppearance)
        }
    }

    #[must_use]
    pub const fn codes(self) -> [u8; FACE_FEATURES] {
        self.0
    }

    #[must_use]
    pub const fn code(self, feature: FaceFeature) -> u8 {
        self.0[feature as usize]
    }

    /// The chosen option id of `feature`.
    #[must_use]
    pub fn option(self, feature: FaceFeature) -> &'static str {
        // In range by construction.
        feature.options()[usize::from(self.code(feature))]
    }
}

/// Number of continuous face controls (#1372).
pub const FACE_CONTROLS: usize = 25;

/// One continuous face control (#1372): the generic bodies' `humanoid-appearance.face.controls`
/// (asset-tooling #854, #855), each a pair of lower and upper morph targets on the head, eyes and
/// brows. The jaw's width and projection are the physique's cosmetic morphs (#1370) and keep their
/// codes there; these append after them in the look.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FaceControl {
    FaceWidth,
    FaceLength,
    Cheekbones,
    CheekFullness,
    JawAngle,
    ChinHeight,
    ChinWidth,
    ChinProjection,
    BrowHeight,
    BrowRidge,
    BrowTilt,
    BrowThickness,
    EyeSize,
    EyeSpacing,
    EyeTilt,
    EyeDepth,
    EyeLids,
    NoseBridge,
    NoseWidth,
    NoseLength,
    NoseTip,
    MouthWidth,
    UpperLip,
    LowerLip,
    MouthCorners,
}

impl FaceControl {
    /// Every control in code order, the descriptors' `controlOrder` without the jaw's two.
    pub const ALL: [Self; FACE_CONTROLS] = [
        Self::FaceWidth,
        Self::FaceLength,
        Self::Cheekbones,
        Self::CheekFullness,
        Self::JawAngle,
        Self::ChinHeight,
        Self::ChinWidth,
        Self::ChinProjection,
        Self::BrowHeight,
        Self::BrowRidge,
        Self::BrowTilt,
        Self::BrowThickness,
        Self::EyeSize,
        Self::EyeSpacing,
        Self::EyeTilt,
        Self::EyeDepth,
        Self::EyeLids,
        Self::NoseBridge,
        Self::NoseWidth,
        Self::NoseLength,
        Self::NoseTip,
        Self::MouthWidth,
        Self::UpperLip,
        Self::LowerLip,
        Self::MouthCorners,
    ];

    /// The bundles' control id, the key saves use.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::FaceWidth => "faceWidth",
            Self::FaceLength => "faceLength",
            Self::Cheekbones => "cheekbones",
            Self::CheekFullness => "cheekFullness",
            Self::JawAngle => "jawAngle",
            Self::ChinHeight => "chinHeight",
            Self::ChinWidth => "chinWidth",
            Self::ChinProjection => "chinProjection",
            Self::BrowHeight => "browHeight",
            Self::BrowRidge => "browRidge",
            Self::BrowTilt => "browTilt",
            Self::BrowThickness => "browThickness",
            Self::EyeSize => "eyeSize",
            Self::EyeSpacing => "eyeSpacing",
            Self::EyeTilt => "eyeTilt",
            Self::EyeDepth => "eyeDepth",
            Self::EyeLids => "eyeLids",
            Self::NoseBridge => "noseBridge",
            Self::NoseWidth => "noseWidth",
            Self::NoseLength => "noseLength",
            Self::NoseTip => "noseTip",
            Self::MouthWidth => "mouthWidth",
            Self::UpperLip => "upperLip",
            Self::LowerLip => "lowerLip",
            Self::MouthCorners => "mouthCorners",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|control| control.key() == key)
    }
}

/// An iris colour (#1372): one of the bodies' `complexion.irises`; brown is the eye's own.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Iris {
    #[default]
    Brown,
    Dark,
    Hazel,
    Amber,
    Green,
    Blue,
    Grey,
}

impl Iris {
    /// Every iris in code order.
    pub const ALL: [Self; 7] = [
        Self::Brown,
        Self::Dark,
        Self::Hazel,
        Self::Amber,
        Self::Green,
        Self::Blue,
        Self::Grey,
    ];

    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        if (code as usize) < Self::ALL.len() {
            Some(Self::ALL[code as usize])
        } else {
            None
        }
    }

    /// The stable id saves use; the bundles' option is `iris.<key>`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Brown => "brown",
            Self::Dark => "dark",
            Self::Hazel => "hazel",
            Self::Amber => "amber",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Grey => "grey",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|iris| iris.key() == key)
    }
}

/// A face's apparent age (#1372): one of the bodies' `ages`, its morphs and painted skin or
/// wrinkles. Cosmetic only, like every look value.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Age {
    #[default]
    Adult,
    Young,
    MiddleAged,
    Old,
    Weathered,
}

impl Age {
    /// Every age in code order.
    pub const ALL: [Self; 5] = [
        Self::Adult,
        Self::Young,
        Self::MiddleAged,
        Self::Old,
        Self::Weathered,
    ];

    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        if (code as usize) < Self::ALL.len() {
            Some(Self::ALL[code as usize])
        } else {
            None
        }
    }

    /// The stable id saves use.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Adult => "adult",
            Self::Young => "young",
            Self::MiddleAged => "middle",
            Self::Old => "old",
            Self::Weathered => "weathered",
        }
    }

    /// The bundles' age option id.
    #[must_use]
    pub const fn option(self) -> &'static str {
        match self {
            Self::Adult => "age.base",
            Self::Young => "age.young",
            Self::MiddleAged => "age.middle",
            Self::Old => "age.old",
            Self::Weathered => "age.weathered",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|age| age.key() == key)
    }
}

/// Number of complexion marks.
pub const MARKS: usize = 6;

/// A complexion mark (#1372): one of the bodies' `complexion.overlays`, painted over the head's
/// skin at a chosen strength.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Mark {
    Freckles,
    Wrinkles,
    CheekScar,
    BrowScar,
    LipScar,
    NoseScar,
}

impl Mark {
    /// Every mark in code order.
    pub const ALL: [Self; MARKS] = [
        Self::Freckles,
        Self::Wrinkles,
        Self::CheekScar,
        Self::BrowScar,
        Self::LipScar,
        Self::NoseScar,
    ];

    /// The stable id saves use.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Freckles => "freckles",
            Self::Wrinkles => "wrinkles",
            Self::CheekScar => "scar-cheek",
            Self::BrowScar => "scar-brow",
            Self::LipScar => "scar-lip",
            Self::NoseScar => "scar-nose",
        }
    }

    /// The bundles' overlay option id.
    #[must_use]
    pub const fn overlay(self) -> &'static str {
        match self {
            Self::Freckles => "overlay.freckles",
            Self::Wrinkles => "overlay.wrinkles",
            Self::CheekScar => "overlay.scar.cheek",
            Self::BrowScar => "overlay.scar.brow",
            Self::LipScar => "overlay.scar.lip",
            Self::NoseScar => "overlay.scar.nose",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mark| mark.key() == key)
    }
}

/// A face's fine detail (#1372): the continuous controls, iris, age and marks. Every value is a
/// byte: a control's `0..=255` spans `[0, 1]` with [`FaceDetail::NEUTRAL`] exactly 0.5 (as the
/// projected morphs), a mark's `0..=255` its strength with 0 none.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FaceDetail {
    /// In [`FaceControl::ALL`] order.
    pub controls: [u8; FACE_CONTROLS],
    pub iris: Iris,
    pub age: Age,
    /// In [`Mark::ALL`] order.
    pub marks: [u8; MARKS],
}

impl Default for FaceDetail {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl FaceDetail {
    /// A neutral control: exactly 0.5.
    pub const NEUTRAL: u8 = 128;

    /// Every control neutral, brown eyes, adult, unmarked: the authored face.
    pub const DEFAULT: Self = Self {
        controls: [Self::NEUTRAL; FACE_CONTROLS],
        iris: Iris::Brown,
        age: Age::Adult,
        marks: [0; MARKS],
    };

    /// The control's byte.
    #[must_use]
    pub const fn control(&self, control: FaceControl) -> u8 {
        self.controls[control as usize]
    }

    /// The control's value in `[0, 1]`, [`Self::NEUTRAL`] exactly 0.5.
    #[must_use]
    pub fn control_value(&self, control: FaceControl) -> f32 {
        byte_value(self.control(control))
    }

    /// The mark's strength in `[0, 1]`.
    #[must_use]
    pub fn mark(&self, mark: Mark) -> f32 {
        f32::from(self.marks[mark as usize]) / 255.
    }
}

/// A continuous byte as `[0, 1]` with 128 exactly 0.5 (as [`AppearanceView::morph`]).
#[must_use]
pub fn byte_value(byte: u8) -> f32 {
    let signed = ((f32::from(byte) - 128.) / 127.).clamp(-1., 1.);
    0.5 + signed / 2.
}

/// The byte of a continuous value in `[0, 1]` ([`byte_value`] inverted, 0.5 exactly 128); out
/// of range values clamp.
#[must_use]
pub fn value_byte(value: f32) -> u8 {
    let value = if value.is_finite() { value } else { 0.5 };
    let byte = (128. + (value.clamp(0., 1.) - 0.5) * 254.).round();
    // In 1..=255 by the clamp.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = byte as u8;
    byte
}

/// The default skin tone (#1372): 0.2 of the bodies' `complexion.skinTone` stops, their light
/// tone, which leaves the painted skin as authored.
pub const DEFAULT_SKIN_TONE: u8 = 51;

/// A refused appearance: an option code the catalogue does not define.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidAppearance;

impl std::fmt::Display for InvalidAppearance {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("appearance option is unknown")
    }
}

impl std::error::Error for InvalidAppearance {}

/// Every cosmetic choice of one character (#1371): bounded, versioned with the record schema,
/// with no gameplay effect.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Appearance {
    /// The cosmetic morphs; retired values are held neutral ([`Physique::cosmetic`]).
    pub physique: Physique,
    pub hair: HairStyle,
    pub hair_colour: HairColour,
    pub face: Face,
    /// Clean-shaven, stubble or a beard (#1373).
    pub facial_hair: FacialHair,
    /// The eyebrows', stubble's and beard's own colour (#1373); `None` follows the hair.
    pub facial_hair_colour: Option<HairColour>,
    /// The skin tone (#1372): `0..=255` spans the bodies' tone stops, fair to deep.
    pub skin_tone: u8,
    /// The face's controls, iris, age and marks (#1372).
    pub detail: FaceDetail,
}

impl Default for Appearance {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Appearance {
    /// The default look: neutral morphs, brown parted hair, every face feature at its base,
    /// clean-shaven with brows in the hair colour, the authored skin and face.
    pub const DEFAULT: Self = Self {
        physique: Physique::NEUTRAL,
        hair: HairStyle::Parted,
        hair_colour: HairColour::Brown,
        face: Face::DEFAULT,
        facial_hair: FacialHair::CleanShaven,
        facial_hair_colour: None,
        skin_tone: DEFAULT_SKIN_TONE,
        detail: FaceDetail::DEFAULT,
    };

    /// `self` with the retired physique values neutral (#1370): what an edit or admission keeps.
    #[must_use]
    pub fn cosmetic(mut self) -> Self {
        self.physique = self.physique.cosmetic();
        self
    }

    /// `self` with `physique`'s cosmetic morphs; the rest of the look is kept.
    #[must_use]
    pub fn with_physique(mut self, physique: Physique) -> Self {
        self.physique = physique.cosmetic();
        self
    }
}

/// The public view of an [`Appearance`] other players receive (#1371): the look's codes and the
/// cosmetic morphs to a byte (1/255, finer than any renderer resolves), nothing else. The face
/// detail (#1372) travels to a viewer for its nearest players only
/// ([`crate::MAX_FACE_DETAILS`]); the others' views carry [`FaceDetail::DEFAULT`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct AppearanceView {
    pub hair: HairStyle,
    pub hair_colour: HairColour,
    pub face: Face,
    /// The cosmetic morphs in [`crate::PhysiqueParam::COSMETIC`] order, `0..=255` for `[0, 1]`.
    pub morphs: [u8; 4],
    pub facial_hair: FacialHair,
    pub facial_hair_colour: Option<HairColour>,
    pub skin_tone: u8,
    pub detail: FaceDetail,
}

impl Default for AppearanceView {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl AppearanceView {
    /// The default look's view.
    pub const DEFAULT: Self = Self {
        hair: HairStyle::Parted,
        hair_colour: HairColour::Brown,
        face: Face::DEFAULT,
        morphs: [Self::NEUTRAL_MORPH; 4],
        facial_hair: FacialHair::CleanShaven,
        facial_hair_colour: None,
        skin_tone: DEFAULT_SKIN_TONE,
        detail: FaceDetail::DEFAULT,
    };

    /// The skin tone in `[0, 1]`.
    #[must_use]
    pub fn skin_tone_value(&self) -> f32 {
        f32::from(self.skin_tone) / 255.
    }

    /// The colour the eyebrows, stubble and beard take: their own or the hair's.
    #[must_use]
    pub fn facial_colour(&self) -> HairColour {
        self.facial_hair_colour.unwrap_or(self.hair_colour)
    }

    /// A neutral morph to a byte: 0.5 rounds up.
    pub const NEUTRAL_MORPH: u8 = 128;

    /// The normalized value of the cosmetic morph `index` (in [`crate::PhysiqueParam::COSMETIC`]
    /// order): [`Self::NEUTRAL_MORPH`] is exactly 0.5, 0 and 255 the ends.
    #[must_use]
    pub fn morph(&self, index: usize) -> f32 {
        let signed = ((f32::from(self.morphs[index]) - f32::from(Self::NEUTRAL_MORPH)) / 127.)
            .clamp(-1., 1.);
        0.5 + signed / 2.
    }
}

impl Appearance {
    /// The public view others receive.
    #[must_use]
    pub fn view(&self) -> AppearanceView {
        let scale = u32::from(crate::PHYSIQUE_SCALE);
        let morphs = crate::PhysiqueParam::COSMETIC.map(|param| {
            let value = u32::from(self.physique.get(param));
            // At most 255 by the physique's bound.
            u8::try_from((value * 255 + scale / 2) / scale).unwrap_or(u8::MAX)
        });
        AppearanceView {
            hair: self.hair,
            hair_colour: self.hair_colour,
            face: self.face,
            morphs,
            facial_hair: self.facial_hair,
            facial_hair_colour: self.facial_hair_colour,
            skin_tone: self.skin_tone,
            detail: self.detail,
        }
    }
}

impl crate::ZoneSimulation {
    /// The owner's appearance edit (#1371): replaces `player_id`'s look with `appearance`,
    /// retired physique values held neutral. Purely cosmetic: health, damage, collision, reach
    /// and timing are unchanged.
    pub fn customize_appearance(
        &mut self,
        player_id: crate::PlayerId,
        appearance: Appearance,
    ) -> Result<(), crate::ZoneError> {
        let player = self
            .players
            .get_mut(&player_id)
            .ok_or_else(|| crate::ZoneError::new("unknown player"))?;
        player.appearance = appearance.cosmetic();
        Ok(())
    }

    /// `player_id`'s appearance.
    #[must_use]
    pub fn player_appearance(&self, player_id: crate::PlayerId) -> Option<Appearance> {
        self.players.get(&player_id).map(|player| player.appearance)
    }
}

impl crate::CharacterRecord {
    /// The same edit for a stored character that is not in a zone, such as one edited at
    /// character selection; the caller commits the record under the character's lease. It also
    /// migrates a legacy record (#1370): retired values neutral, health capped at the fixed
    /// maximum and never raised.
    pub fn customize_appearance(&mut self, appearance: Appearance) {
        self.appearance = appearance.cosmetic();
        self.health = self
            .health
            .min(crate::equipment::max_health(self.level, &self.equipment));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_keys_round_trip_and_zero_is_the_default() {
        for style in HairStyle::ALL {
            assert_eq!(HairStyle::from_code(style.code()), Some(style));
            assert_eq!(HairStyle::from_key(style.key()), Some(style));
        }
        for colour in HairColour::ALL {
            assert_eq!(HairColour::from_code(colour.code()), Some(colour));
            assert_eq!(HairColour::from_key(colour.key()), Some(colour));
        }
        assert_eq!(HairStyle::from_code(0), Some(HairStyle::default()));
        assert_eq!(HairColour::from_code(0), Some(HairColour::default()));
        assert_eq!(HairStyle::from_code(16), None);
        assert_eq!(HairColour::from_code(4), None);
        for option in FacialHair::ALL {
            assert_eq!(FacialHair::from_code(option.code()), Some(option));
            assert_eq!(FacialHair::from_key(option.key()), Some(option));
        }
        assert_eq!(FacialHair::from_code(0), Some(FacialHair::default()));
        assert_eq!(FacialHair::from_code(8), None);
        for colour in [None, Some(HairColour::Brown), Some(HairColour::Grey)] {
            let code = HairColour::optional_code(colour);
            assert_eq!(HairColour::from_optional_code(code), Some(colour));
        }
        assert_eq!(HairColour::from_optional_code(5), None);
        // #1371's codes keep their meaning.
        assert_eq!(
            [0, 1, 2, 3].map(|code| HairStyle::from_code(code).map(HairStyle::key)),
            [Some("parted"), Some("buzzed"), Some("long"), Some("bald")]
        );
        assert_eq!(Appearance::default(), Appearance::DEFAULT);
        for feature in FaceFeature::ALL {
            assert_eq!(FaceFeature::from_key(feature.key()), Some(feature));
            assert!(feature.options()[0].ends_with(".base"));
            for (code, option) in feature.options().iter().enumerate() {
                assert_eq!(feature.option_code(option), u8::try_from(code).ok());
            }
            assert_eq!(Face::DEFAULT.option(feature), feature.options()[0]);
        }
    }

    #[test]
    fn face_detail_codes_keys_and_bytes_round_trip() {
        for iris in Iris::ALL {
            assert_eq!(Iris::from_code(iris.code()), Some(iris));
            assert_eq!(Iris::from_key(iris.key()), Some(iris));
        }
        for age in Age::ALL {
            assert_eq!(Age::from_code(age.code()), Some(age));
            assert_eq!(Age::from_key(age.key()), Some(age));
            assert!(age.option().starts_with("age."));
        }
        for mark in Mark::ALL {
            assert_eq!(Mark::from_key(mark.key()), Some(mark));
        }
        for control in FaceControl::ALL {
            assert_eq!(FaceControl::from_key(control.key()), Some(control));
        }
        assert_eq!((Iris::from_code(7), Age::from_code(5)), (None, None));
        assert_eq!(FaceDetail::default(), FaceDetail::DEFAULT);
        assert_eq!(FaceDetail::DEFAULT.control_value(FaceControl::NoseTip), 0.5);
        assert_eq!(value_byte(0.5), FaceDetail::NEUTRAL);
        for byte in 1..=u8::MAX {
            assert_eq!(value_byte(byte_value(byte)), byte, "{byte}");
        }
        assert_eq!((byte_value(0), byte_value(255)), (0., 1.));
        assert_eq!(value_byte(f32::NAN), FaceDetail::NEUTRAL);
        assert!((f32::from(DEFAULT_SKIN_TONE) / 255. - 0.2).abs() < 1e-6);
    }

    #[test]
    fn faces_outside_the_catalogue_are_refused() {
        let face = Face::from_codes([2, 1, 0, 2]).unwrap();
        assert_eq!(face.option(FaceFeature::Face), "face.narrow");
        assert_eq!(face.option(FaceFeature::Eyes), "eyes.large");
        assert_eq!(face.option(FaceFeature::Mouth), "mouth.thin");
        assert_eq!(Face::from_codes([3, 0, 0, 0]), Err(InvalidAppearance));
        assert_eq!(Face::from_codes([0, 0, 0, u8::MAX]), Err(InvalidAppearance));
    }

    #[test]
    fn an_edit_keeps_only_the_cosmetic_morphs() {
        let extreme =
            Physique::from_fixed([crate::PHYSIQUE_SCALE; crate::PHYSIQUE_PARAMS]).unwrap();
        let look = Appearance {
            physique: extreme,
            hair: HairStyle::Long,
            hair_colour: HairColour::Blond,
            face: Face::from_codes([1, 1, 1, 1]).unwrap(),
            facial_hair: FacialHair::Walrus,
            facial_hair_colour: Some(HairColour::Grey),
            skin_tone: 200,
            detail: FaceDetail {
                iris: Iris::Green,
                age: Age::Old,
                ..FaceDetail::DEFAULT
            },
        };
        let kept = look.cosmetic();
        assert_eq!(kept.physique, extreme.cosmetic());
        assert_eq!(
            (kept.hair, kept.hair_colour, kept.face),
            (look.hair, look.hair_colour, look.face)
        );
        assert_eq!((kept.skin_tone, kept.detail), (look.skin_tone, look.detail));
        assert_eq!(look.view().detail.iris, Iris::Green);
        assert_eq!(
            Appearance::DEFAULT.with_physique(extreme).physique,
            extreme.cosmetic()
        );
        assert_eq!(Appearance::DEFAULT.view(), AppearanceView::DEFAULT);
        assert_eq!(look.view().morphs, [255; 4]);
        assert_eq!(look.view().morph(0), 1.);
    }
}
