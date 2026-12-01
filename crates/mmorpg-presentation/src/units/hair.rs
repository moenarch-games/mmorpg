//! Which hair, facial hair and colours each player body offers (#1373): the one fit catalogue the
//! shared resolver ([`super::appearance::PlayerLook`]), both clients' renderers and the appearance
//! editors read. A row names a stable option of [`mmorpg_core::Appearance`], its label, and per
//! body the kit piece fitted to that body's head, if any; adding a fitted piece is a row edit,
//! never a branch in a renderer.
//!
//! The pieces come from the fetched kits, never copied here: the hair and beard kit (#677,
//! asset-tooling #525), fitted to the man's head and its painted stubble in his body's head skins;
//! the woman's body's own long hair and buns; and the textured hair kit (asset-tooling #557), whose
//! seven styles are each fitted to both heads. The expanded hair kit (asset-tooling #856: female
//! fits of the straight styles, more styles and facial hair) would add fits to these rows.

use mmorpg_core::{FacialHair, HairColour, HairStyle};

use super::imported::Figure;

/// A kit a fitted piece comes from, with the directory `scripts/fetch-bundles.sh` fetches it to
/// under `characters/`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HairKit {
    /// The hair and beard kit (#677): each piece one entry, in the tintable `hair-1` variant
    /// (beards in `default`), fitted to the man's head.
    HairKit,
    /// The body's own hair entries (the woman's long hair and buns), in `hair-1`.
    Body,
    /// The textured hair kit (asset-tooling #557): each style one entry with a `male` and a
    /// `female` variant, positioned by the kit's own fit socket of that head.
    Textured,
}

impl HairKit {
    /// The kit's directory under `characters/`; the body's own hair lives in the body's.
    #[must_use]
    pub const fn directory(self) -> Option<&'static str> {
        match self {
            Self::HairKit => Some("hair.kit"),
            Self::Body => None,
            Self::Textured => Some(TEXTURED_HAIR_KIT),
        }
    }
}

/// The textured hair kit's directory under `characters/` (asset-tooling #557).
pub const TEXTURED_HAIR_KIT: &str = "textured-hair.kit";
/// The textured hair kit's descriptor attachment.
pub const TEXTURED_HAIR_KIT_DESCRIPTOR: &str = "textured-hair-descriptor";

/// One body's fit of a piece: its kit and the entry variant drawn on that body.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Fit {
    pub kit: HairKit,
    pub variant: &'static str,
}

const HAIR_KIT: Option<Fit> = Some(Fit {
    kit: HairKit::HairKit,
    variant: "hair-1",
});
const BODY: Option<Fit> = Some(Fit {
    kit: HairKit::Body,
    variant: "hair-1",
});
const TEXTURED_MALE: Option<Fit> = Some(Fit {
    kit: HairKit::Textured,
    variant: "male",
});
const TEXTURED_FEMALE: Option<Fit> = Some(Fit {
    kit: HairKit::Textured,
    variant: "female",
});

/// A hairstyle row: its kit entry (none for bald), label and per-body fit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HairOption {
    pub style: HairStyle,
    pub entry: Option<&'static str>,
    pub label: &'static str,
    pub male: Option<Fit>,
    pub female: Option<Fit>,
}

impl HairOption {
    /// `figure`'s fit of the style; bald fits every body with nothing.
    #[must_use]
    pub const fn fit(&self, figure: Figure) -> Option<Fit> {
        match figure {
            Figure::Male => self.male,
            Figure::Female => self.female,
        }
    }

    /// Whether `figure` can show the style.
    #[must_use]
    pub const fn offered(&self, figure: Figure) -> bool {
        self.entry.is_none() || self.fit(figure).is_some()
    }
}

const fn hair(
    style: HairStyle,
    entry: &'static str,
    label: &'static str,
    male: Option<Fit>,
    female: Option<Fit>,
) -> HairOption {
    HairOption {
        style,
        entry: Some(entry),
        label,
        male,
        female,
    }
}

/// Every hairstyle in code order ([`HairStyle::ALL`]).
pub const HAIR: [HairOption; 16] = [
    hair(
        HairStyle::Parted,
        "hair.simple-parted",
        "Parted",
        HAIR_KIT,
        None,
    ),
    hair(HairStyle::Buzzed, "hair.buzzed", "Buzzed", HAIR_KIT, None),
    hair(HairStyle::Long, "hair.long", "Long", HAIR_KIT, BODY),
    HairOption {
        style: HairStyle::Bald,
        entry: None,
        label: "Bald",
        male: None,
        female: None,
    },
    hair(HairStyle::Buns, "hair.buns", "Buns", None, BODY),
    hair(
        HairStyle::Receding,
        "hair.receding",
        "Receding",
        HAIR_KIT,
        None,
    ),
    hair(HairStyle::Swept, "hair.swept", "Swept", HAIR_KIT, None),
    hair(
        HairStyle::Balding,
        "hair.balding",
        "Balding",
        HAIR_KIT,
        None,
    ),
    hair(HairStyle::Tied, "hair.tied", "Tied back", HAIR_KIT, None),
    hair(
        HairStyle::ShortCoils,
        "hair.short-coils",
        "Short coils",
        TEXTURED_MALE,
        TEXTURED_FEMALE,
    ),
    hair(
        HairStyle::RoundedAfro,
        "hair.rounded-afro",
        "Rounded afro",
        TEXTURED_MALE,
        TEXTURED_FEMALE,
    ),
    hair(
        HairStyle::Cornrows,
        "hair.cornrows",
        "Cornrows",
        TEXTURED_MALE,
        TEXTURED_FEMALE,
    ),
    hair(
        HairStyle::BoxBraids,
        "hair.box-braids",
        "Box braids",
        TEXTURED_MALE,
        TEXTURED_FEMALE,
    ),
    hair(
        HairStyle::BoxBraidsTied,
        "hair.box-braids-tied",
        "Tied box braids",
        TEXTURED_MALE,
        TEXTURED_FEMALE,
    ),
    hair(
        HairStyle::LooseCurls,
        "hair.loose-curls",
        "Loose curls",
        TEXTURED_MALE,
        TEXTURED_FEMALE,
    ),
    hair(
        HairStyle::CurlyBun,
        "hair.curly-bun",
        "Curly bun",
        TEXTURED_MALE,
        TEXTURED_FEMALE,
    ),
];

/// The row of `style`.
#[must_use]
pub const fn hair_option(style: HairStyle) -> &'static HairOption {
    &HAIR[style.code() as usize]
}

/// The style a body shows for a choice it lacks: the man's parted hair, the woman's long hair.
#[must_use]
pub const fn default_hair(figure: Figure) -> HairStyle {
    match figure {
        Figure::Male => HairStyle::Parted,
        Figure::Female => HairStyle::Long,
    }
}

/// What a facial hair option draws.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FacialPiece {
    /// Nothing: clean-shaven.
    None,
    /// The body's painted stubble: its `headSkins` texture in its colour's stubble shade.
    Stubble,
    /// A hair kit beard entry on the `head.armor` socket, in the kit's `default` variant.
    Beard(&'static str),
}

/// A facial hair row: what it draws, its label and the bodies it fits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FacialHairOption {
    pub option: FacialHair,
    pub piece: FacialPiece,
    pub label: &'static str,
    pub male: bool,
    pub female: bool,
}

impl FacialHairOption {
    /// Whether `figure` can show the option; clean-shaven fits every body.
    #[must_use]
    pub const fn offered(&self, figure: Figure) -> bool {
        match figure {
            Figure::Male => self.male,
            Figure::Female => self.female,
        }
    }
}

const fn beard(option: FacialHair, entry: &'static str, label: &'static str) -> FacialHairOption {
    FacialHairOption {
        option,
        piece: FacialPiece::Beard(entry),
        label,
        male: true,
        female: false,
    }
}

/// Every facial hair option in code order ([`FacialHair::ALL`]).
pub const FACIAL_HAIR: [FacialHairOption; 8] = [
    FacialHairOption {
        option: FacialHair::CleanShaven,
        piece: FacialPiece::None,
        label: "Clean-shaven",
        male: true,
        female: true,
    },
    FacialHairOption {
        option: FacialHair::Stubble,
        piece: FacialPiece::Stubble,
        label: "Stubble",
        male: true,
        female: false,
    },
    beard(FacialHair::ShortBeard, "beard.short", "Short beard"),
    beard(FacialHair::FullBeard, "beard.full", "Full beard"),
    beard(FacialHair::LongBeard, "beard.long", "Long beard"),
    beard(FacialHair::Goatee, "beard.goatee", "Goatee"),
    beard(FacialHair::Moustache, "beard.moustache", "Moustache"),
    beard(FacialHair::Walrus, "beard.walrus", "Walrus moustache"),
];

/// The row of `option`.
#[must_use]
pub const fn facial_hair_option(option: FacialHair) -> &'static FacialHairOption {
    &FACIAL_HAIR[option.code() as usize]
}

/// A hair colour row: the kits' tint id, a label and a display swatch (sRGB hex) for editors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColourOption {
    pub colour: HairColour,
    pub tint: &'static str,
    pub label: &'static str,
    pub swatch: &'static str,
}

/// Every hair colour in code order ([`HairColour::ALL`]); each kit and body declares these tints.
pub const COLOURS: [ColourOption; 4] = [
    ColourOption {
        colour: HairColour::Brown,
        tint: "tint.brown",
        label: "Brown",
        swatch: "#6b4426",
    },
    ColourOption {
        colour: HairColour::Black,
        tint: "tint.black",
        label: "Black",
        swatch: "#1f1c1a",
    },
    ColourOption {
        colour: HairColour::Blond,
        tint: "tint.blond",
        label: "Blond",
        swatch: "#c9a55e",
    },
    ColourOption {
        colour: HairColour::Grey,
        tint: "tint.grey",
        label: "Grey",
        swatch: "#c9c7c2",
    },
];

/// The row of `colour`.
#[must_use]
pub const fn colour_option(colour: HairColour) -> &'static ColourOption {
    &COLOURS[colour.code() as usize]
}

/// The editor capability metadata of `figure` (#1373, for the browser editor now and the native
/// one of #1374): the hair, facial hair and colours that body offers, each `{id, label}` by the
/// option's stable key, colours with their swatch. `facialHairColours` begins with `hair`, which
/// follows the hair colour.
#[must_use]
pub fn editor_options(figure: Figure) -> serde_json::Value {
    let hair: Vec<_> = HAIR
        .iter()
        .filter(|row| row.offered(figure))
        .map(|row| serde_json::json!({"id": row.style.key(), "label": row.label}))
        .collect();
    let facial: Vec<_> = FACIAL_HAIR
        .iter()
        .filter(|row| row.offered(figure))
        .map(|row| serde_json::json!({"id": row.option.key(), "label": row.label}))
        .collect();
    let colours: Vec<_> = COLOURS
        .iter()
        .map(|row| {
            serde_json::json!({"id": row.colour.key(), "label": row.label, "swatch": row.swatch})
        })
        .collect();
    let mut facial_colours = vec![serde_json::json!({"id": "hair", "label": "As hair"})];
    facial_colours.extend(colours.iter().cloned());
    serde_json::json!({
        "figure": figure.body(),
        "hair": hair,
        "defaultHair": default_hair(figure).key(),
        "hairColours": colours,
        "facialHair": facial,
        "facialHairColours": facial_colours,
    })
}

/// The kit fit socket of a textured hair piece on `figure` (asset-tooling #557): the kit's
/// `fits.<variant>.socket` translation and rotation, so the piece's `Head` lands on the figure's
/// whatever height the kit's head was fitted at. None when the descriptor lacks it.
#[must_use]
pub fn kit_fit_socket(
    descriptor: &serde_json::Value,
    variant: &str,
) -> Option<([f32; 3], [f32; 4])> {
    let socket = &descriptor["fits"][variant]["socket"];
    #[allow(clippy::cast_possible_truncation)]
    let number = |value: &serde_json::Value| value.as_f64().map(|value| value as f32);
    let translation = socket["translation"].as_array()?;
    let rotation = socket["rotation"].as_array()?;
    if translation.len() != 3 || rotation.len() != 4 {
        return None;
    }
    Some((
        [
            number(&translation[0])?,
            number(&translation[1])?,
            number(&translation[2])?,
        ],
        [
            number(&rotation[0])?,
            number(&rotation[1])?,
            number(&rotation[2])?,
            number(&rotation[3])?,
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_in_code_order_and_every_body_has_its_default() {
        for (code, row) in HAIR.iter().enumerate() {
            assert_eq!(usize::from(row.style.code()), code);
            if let Some(entry) = row.entry {
                assert!(entry.starts_with("hair."), "{entry}");
            }
        }
        for (code, row) in FACIAL_HAIR.iter().enumerate() {
            assert_eq!(usize::from(row.option.code()), code);
        }
        for (code, row) in COLOURS.iter().enumerate() {
            assert_eq!(usize::from(row.colour.code()), code);
        }
        for figure in [Figure::Male, Figure::Female] {
            assert!(hair_option(default_hair(figure)).fit(figure).is_some());
            assert!(facial_hair_option(FacialHair::CleanShaven).offered(figure));
            assert!(hair_option(HairStyle::Bald).offered(figure));
        }
        // Every textured style fits both heads; the woman has no beards.
        let both = HAIR
            .iter()
            .filter(|row| row.male.is_some() && row.female.is_some())
            .count();
        assert_eq!(both, 8, "long hair and the seven textured styles");
        assert!(FACIAL_HAIR.iter().skip(1).all(|row| !row.female));
    }

    #[test]
    fn editor_options_list_each_bodys_own() {
        let man = editor_options(Figure::Male);
        let woman = editor_options(Figure::Female);
        let ids = |value: &serde_json::Value, list: &str| -> Vec<String> {
            value[list]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["id"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(ids(&man, "hair").len(), 15, "all but buns");
        assert_eq!(
            ids(&woman, "hair").len(),
            10,
            "long, buns, bald and seven textured"
        );
        assert!(ids(&woman, "hair").contains(&"short-coils".to_owned()));
        assert!(!ids(&woman, "hair").contains(&"parted".to_owned()));
        assert_eq!(ids(&man, "facialHair").len(), 8);
        assert_eq!(ids(&woman, "facialHair"), ["clean-shaven"]);
        assert_eq!(
            ids(&man, "hairColours"),
            ["brown", "black", "blond", "grey"]
        );
        assert_eq!(ids(&man, "facialHairColours")[0], "hair");
        assert_eq!(woman["defaultHair"], "long");
    }

    #[test]
    fn the_kit_fit_socket_is_read_from_the_descriptor() {
        let descriptor = serde_json::json!({"fits": {"female": {"socket": {
            "translation": [0, -1.5491, 0.0389], "rotation": [-0.009042, 0, 0, 0.999959]
        }}}});
        let (translation, rotation) = kit_fit_socket(&descriptor, "female").unwrap();
        assert!((translation[1] + 1.5491).abs() < 1e-6);
        assert!((rotation[3] - 0.999_959).abs() < 1e-6);
        assert_eq!(kit_fit_socket(&descriptor, "male"), None);
    }
}
