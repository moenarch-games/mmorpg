//! The named residents' and humanoid enemies' looks on the generic bodies (#1646): each
//! resident's authored hair, beard, face and skin as a [`PlayerLook`], so both clients dress
//! them through the player path, in their garment library outfits
//! ([`super::garments::items::resident_outfit`]). The guards, villagers and rank-and-file enemies
//! ([`Resident::varied`]) each wear their own fixed variation of it, drawn from their seed (the
//! NPC or creature id), so each stays the same man or woman in both clients and every session.
//! Their gear stays the outfit's. Presentation only.

use mmorpg_core::{
    Age, AppearanceView, Face, FaceFeature, FacialHair, HairColour, HairStyle, Mark, Sex,
};

use super::appearance::PlayerLook;
use super::hair;
use super::imported::{Figure, Resident};
use super::presets::Seeded;

/// A skin tone on the bodies' stops (`0..=255`, fair to deep): the light skin.
const LIGHT: u8 = mmorpg_core::DEFAULT_SKIN_TONE;
/// The dark skin of the residents' former `skin.dark`.
const DARK: u8 = 166;

/// One authored look: the fields of [`AppearanceView`] a resident sets.
struct Authored {
    hair: HairStyle,
    colour: HairColour,
    facial: FacialHair,
    /// Face, eyes, nose and mouth option codes ([`FaceFeature::options`]).
    face: [u8; 4],
    skin: u8,
    age: Age,
    /// A mark and its strength (`0..=255`), if any.
    mark: Option<(Mark, u8)>,
}

const fn authored(
    hair: HairStyle,
    colour: HairColour,
    facial: FacialHair,
    face: [u8; 4],
    skin: u8,
) -> Authored {
    Authored {
        hair,
        colour,
        facial,
        face,
        skin,
        age: Age::Adult,
        mark: None,
    }
}

/// Face option codes: `[face, eyes, nose, mouth]`, each `base` 0, then the feature's others in
/// [`FaceFeature::options`] order (`broad`/`large`/`broad`/`full` 1, `narrow`/`narrow`/`long`/
/// `thin` 2).
const BASE: u8 = 0;
const BROAD: u8 = 1;
const NARROW: u8 = 2;
const LARGE: u8 = 1;
const LONG: u8 = 2;
const FULL: u8 = 1;
const THIN: u8 = 2;

/// Each resident's authored look, kept from its former `humanoid-appearance` preset: the hair,
/// tint, beard (a beard and moustache pair is the full beard), face options and skin.
const fn authored_look(resident: Resident) -> Authored {
    use FacialHair::{FullBeard, Moustache, ShortBeard};
    use HairColour::{Black, Blond, Brown, Grey};
    use HairStyle::{Buns, Buzzed, Long, Parted};
    match resident {
        Resident::Villager => authored(Parted, Brown, ShortBeard, [NARROW, BASE, LONG, BASE], DARK),
        Resident::VillagerWoman => authored(
            Buns,
            Brown,
            FacialHair::CleanShaven,
            [BROAD, BASE, BROAD, BASE],
            LIGHT,
        ),
        Resident::Marshal => Authored {
            age: Age::MiddleAged,
            ..authored(Parted, Grey, FullBeard, [BROAD, NARROW, LONG, THIN], LIGHT)
        },
        Resident::Guard => authored(Buzzed, Black, ShortBeard, [BROAD, BASE, BROAD, BASE], DARK),
        Resident::Innkeeper => {
            authored(Buzzed, Brown, Moustache, [BROAD, LARGE, BROAD, FULL], LIGHT)
        }
        Resident::Farmer => authored(Parted, Blond, ShortBeard, [NARROW, BASE, LONG, BASE], DARK),
        Resident::Healer => Authored {
            age: Age::Old,
            ..authored(Buzzed, Grey, FullBeard, [NARROW, NARROW, LONG, THIN], LIGHT)
        },
        Resident::Tanner => authored(
            Buns,
            Brown,
            FacialHair::CleanShaven,
            [BROAD, BASE, BROAD, BASE],
            LIGHT,
        ),
        Resident::Marauder => authored(Long, Black, FullBeard, [NARROW, NARROW, LONG, THIN], DARK),
        Resident::RedbrandBandit => {
            authored(Buzzed, Brown, ShortBeard, [BASE, BASE, BROAD, THIN], LIGHT)
        }
        Resident::RedbrandCrossbowman => {
            authored(Buzzed, Black, Moustache, [NARROW, NARROW, LONG, BASE], DARK)
        }
        Resident::RedbrandBrute => {
            authored(Buzzed, Black, FullBeard, [BROAD, BASE, BROAD, FULL], DARK)
        }
        Resident::Garrick => authored(Long, Black, FullBeard, [BROAD, NARROW, BROAD, THIN], LIGHT),
        // Captain Thorn: cropped grey hair, a short beard, a scarred cheek.
        Resident::Thorn => Authored {
            age: Age::Weathered,
            mark: Some((Mark::CheekScar, 220)),
            ..authored(Buzzed, Grey, ShortBeard, [NARROW, BASE, LONG, THIN], LIGHT)
        },
        Resident::Deserter => authored(Long, Brown, FullBeard, [BROAD, NARROW, BROAD, THIN], LIGHT),
    }
}

/// The skin tones a varied resident is drawn from: the bodies' stops, fair to deep.
const TONES: [u8; 6] = [10, LIGHT, 100, 140, DARK, 215];

/// A face feature's option codes, the longest feature's ([`FaceFeature::options`]).
const OPTION_CODES: [u8; 3] = [0, 1, 2];

/// The beards a varied man is drawn from; one in five is clean-shaven.
const BEARDS: [FacialHair; 7] = [
    FacialHair::Stubble,
    FacialHair::ShortBeard,
    FacialHair::FullBeard,
    FacialHair::LongBeard,
    FacialHair::Goatee,
    FacialHair::Moustache,
    FacialHair::Walrus,
];

/// The look `resident` is drawn in, its own variation of it for a varied resident with the
/// seed `variety` (its NPC or creature id): the same seed always gives the same look.
#[must_use]
pub fn resident_look(resident: Resident, variety: Option<u32>) -> PlayerLook {
    let figure = resident.figure();
    let sex = match figure {
        Figure::Male => Sex::Male,
        Figure::Female => Sex::Female,
    };
    let own = authored_look(resident);
    let mut view = AppearanceView {
        hair: own.hair,
        hair_colour: own.colour,
        face: Face::from_codes(own.face).unwrap_or(Face::DEFAULT),
        facial_hair: own.facial,
        skin_tone: own.skin,
        ..AppearanceView::DEFAULT
    };
    view.detail.age = own.age;
    if let Some((mark, strength)) = own.mark {
        view.detail.marks[mark as usize] = strength;
    }
    if let Some(seed) = variety.filter(|_| resident.varied()) {
        vary(&mut view, figure, Seeded::keyed(resident.key(), seed));
    }
    PlayerLook::resolve(sex, Some(&view))
}

/// `view` with its hair, colours, beard, face, skin tone, jaw and age drawn by `random`; the
/// body's shape and the outfit stay. Allocation-free: the unit presenter draws it every frame.
fn vary(view: &mut AppearanceView, figure: Figure, mut random: Seeded) {
    let mut styles = [HairStyle::Parted; HairStyle::ALL.len()];
    let mut offered = 0;
    for style in HairStyle::ALL {
        if (style != HairStyle::Bald || figure == Figure::Male)
            && hair::hair_option(style).offered(figure)
        {
            styles[offered] = style;
            offered += 1;
        }
    }
    if let Some(&style) = random.pick(&styles[..offered]) {
        view.hair = style;
    }
    if let Some(&colour) = random.pick(&HairColour::ALL) {
        view.hair_colour = colour;
    }
    let shaven = random.next() < 0.2;
    let beard = random.pick(&BEARDS).copied();
    if figure == Figure::Male {
        view.facial_hair = if shaven {
            FacialHair::CleanShaven
        } else {
            beard.unwrap_or(FacialHair::ShortBeard)
        };
    }
    let mut codes = view.face.codes();
    for (code, feature) in codes.iter_mut().zip(FaceFeature::ALL) {
        if let Some(&pick) = random.pick(&OPTION_CODES[..feature.options().len()]) {
            *code = pick;
        }
    }
    view.face = Face::from_codes(codes).unwrap_or(view.face);
    if let Some(&tone) = random.pick(&TONES) {
        view.skin_tone = tone;
    }
    // The jaw's width and projection (the cosmetic morphs' last two) about neutral.
    for morph in &mut view.morphs[2..] {
        let offset = (random.next() - 0.5) * 120.;
        // Within 1..=255 by the clamp.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to a byte"
        )]
        let byte = (f64::from(AppearanceView::NEUTRAL_MORPH) + offset).clamp(1., 255.) as u8;
        *morph = byte;
    }
    if let Some(&age) = random.pick(&[Age::Adult, Age::Young, Age::MiddleAged, Age::Old]) {
        view.detail.age = age;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strum::VariantArray;

    #[test]
    fn residents_keep_their_authored_looks() {
        let garrick = resident_look(Resident::Garrick, None);
        assert_eq!(garrick.figure, Figure::Male);
        assert_eq!(garrick.hair, Some(HairStyle::Long));
        assert_eq!(garrick.hair_colour, HairColour::Black);
        assert_eq!(garrick.facial_hair, Some(FacialHair::FullBeard));
        let tanner = resident_look(Resident::Tanner, None);
        assert_eq!(tanner.figure, Figure::Female);
        assert_eq!(tanner.hair, Some(HairStyle::Buns));
        assert_eq!(tanner.facial_hair, None);
        assert!(resident_look(Resident::Thorn, None).detail.marks[Mark::CheekScar as usize] > 0);
        // A named resident keeps his look whatever the seed.
        assert_eq!(
            resident_look(Resident::Marshal, Some(7)),
            resident_look(Resident::Marshal, None)
        );
    }

    #[test]
    fn a_varied_resident_is_his_own_man_for_good() {
        assert!(
            FaceFeature::ALL
                .iter()
                .all(|feature| feature.options().len() <= OPTION_CODES.len())
        );
        let guards: Vec<PlayerLook> = (0..8)
            .map(|seed| resident_look(Resident::Guard, Some(seed)))
            .collect();
        assert_eq!(guards[3], resident_look(Resident::Guard, Some(3)));
        assert!(guards.windows(2).any(|pair| pair[0] != pair[1]));
        for resident in Resident::VARIANTS {
            for seed in 0..16 {
                let look = resident_look(*resident, Some(seed));
                assert_eq!(look.figure, resident.figure());
                if look.figure == Figure::Female {
                    assert_eq!(look.facial_hair, None, "{resident:?} {seed}");
                    assert!(look.hair.is_some(), "{resident:?} {seed}");
                }
            }
        }
    }
}
