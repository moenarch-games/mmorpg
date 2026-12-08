//! Review-only art-direction looks (#1722): whole-frame presets over what the renderer already
//! has (tone mapping, the grade at three hours, sun, sky and bounce light, distance fog and its
//! sun glow, the authored ground mist, bloom, ambient occlusion's reach, and colour shifts of the
//! nature library's leaves, wood and rock and of the ground), each a file in
//! `content/greyhaven/looks/`. Never the player's settings and never the shipped look: a client
//! draws one only when a review switch names it, and without one draws Greyhaven as before.
//! Renderer-neutral numbers, presentation only.

use crate::grading::{self, Grade, Hours};

/// The display transform (render-engine's `Tonemapping`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tonemapping {
    /// Greyhaven's: soft, hue-stable highlights.
    #[default]
    TonyMcMapface,
    /// Natural highlight roll-off that desaturates the brightest light.
    Agx,
    /// Punchier contrast and saturation.
    AcesFitted,
}

/// Scales and tints of the scene's lights. A tint multiplies a linear colour.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Light {
    pub sun_tint: [f32; 3],
    pub sun: f32,
    /// The sky's environment light (the ambient light).
    pub sky: f32,
    /// The sunlit ground's bounce: a flat fill that colours the shadows.
    pub bounce: f32,
    pub bounce_tint: [f32; 3],
    pub moon: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            sun_tint: [1.; 3],
            sun: 1.,
            sky: 1.,
            bounce: 1.,
            bounce_tint: [1.; 3],
            moon: 1.,
        }
    }
}

/// The distance fog and its sun glow, or the ground mist's volumes and glow.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Haze {
    /// Multiplies the fog's (sRGB) colour.
    pub tint: [f32; 3],
    /// Distance fog: scales its visibility (smaller is thicker). Mist: scales its density.
    pub amount: f32,
    /// Scales the sun glow's strength.
    pub glow: f32,
    /// Scales the sun glow's exponent (smaller is a wider halo).
    pub glow_exponent: f32,
    /// Multiplies the sun glow's colour.
    pub glow_tint: [f32; 3],
}

impl Default for Haze {
    fn default() -> Self {
        Self {
            tint: [1.; 3],
            amount: 1.,
            glow: 1.,
            glow_exponent: 1.,
            glow_tint: [1.; 3],
        }
    }
}

/// Bloom's terms (render-engine's `Bloom`); drawn only where the graphics preset has bloom.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Bloom {
    pub intensity: f32,
    pub low_frequency_boost: f32,
    pub threshold: f32,
    pub threshold_softness: f32,
    /// Energy conserving (every pixel glows a little and the frame softens) or added (only
    /// light above the threshold glows).
    pub energy_conserving: bool,
}

/// Scales of the ambient occlusion's reach, at the preset's quality.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Occlusion {
    pub radius: f32,
    pub thickness: f32,
}

impl Default for Occlusion {
    fn default() -> Self {
        Self {
            radius: 1.,
            thickness: 1.,
        }
    }
}

/// A material class's colour shift: `tint` multiplies its linear base colour, `roughness`
/// replaces its roughness, `backlight` scales its leaves' light through (foliage only).
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    pub tint: [f32; 3],
    pub roughness: Option<f32>,
    pub backlight: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            tint: [1.; 3],
            roughness: None,
            backlight: 1.,
        }
    }
}

/// One look: every term identity unless its file says otherwise.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Look {
    pub note: String,
    pub tonemapping: Tonemapping,
    /// Stops brighter than Greyhaven's exposure curve.
    pub exposure: f32,
    /// The grade by day, at golden hour and at night; Greyhaven's without one.
    pub grade: Option<Hours>,
    /// How much of the Wolfrun ruins' canopy grade applies (1: Greyhaven's).
    pub forest_interior: f32,
    pub light: Light,
    pub fog: Haze,
    pub mist: Haze,
    /// Greyhaven's emissive bloom without one.
    pub bloom: Option<Bloom>,
    pub occlusion: Occlusion,
    /// Leaves, grass and flower cards of the nature library.
    pub foliage: Material,
    /// The nature library's trunks, roots and rocks.
    pub wood_and_rock: Material,
    /// The terrain's layers.
    pub ground: Material,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            note: String::new(),
            tonemapping: Tonemapping::default(),
            exposure: 0.,
            grade: None,
            forest_interior: 1.,
            light: Light::default(),
            fog: Haze::default(),
            mist: Haze::default(),
            bloom: None,
            occlusion: Occlusion::default(),
            foliage: Material::default(),
            wood_and_rock: Material::default(),
            ground: Material::default(),
        }
    }
}

/// The looks in `content/greyhaven/looks/`, by name.
/// `blend-painterly` and `blend-grounded` lie between painterly and grounded (#1727).
pub const NAMES: [&str; 5] = [
    "painterly",
    "grounded",
    "storybook",
    "blend-painterly",
    "blend-grounded",
];

impl Look {
    /// A look file.
    ///
    /// # Errors
    ///
    /// For malformed JSON or an unknown field.
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|error| format!("look: {error}"))
    }

    /// The look `name` of [`NAMES`] as it ships in the build; `None` for another name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        let json = match name {
            "painterly" => include_str!("../../../content/greyhaven/looks/painterly.json"),
            "grounded" => include_str!("../../../content/greyhaven/looks/grounded.json"),
            "storybook" => include_str!("../../../content/greyhaven/looks/storybook.json"),
            "blend-painterly" => {
                include_str!("../../../content/greyhaven/looks/blend-painterly.json")
            }
            "blend-grounded" => {
                include_str!("../../../content/greyhaven/looks/blend-grounded.json")
            }
            _ => return None,
        };
        Some(Self::from_json(json).expect("a shipped look parses"))
    }

    /// The grade at the sun's `elevation`, as [`grading::greyhaven`] blends it, over this look's
    /// hours and its share of the canopy grade.
    #[must_use]
    pub fn grade(&self, elevation: f32, forest: f32, interior: f32) -> Grade {
        grading::graded(
            self.grade.as_ref().unwrap_or(&grading::GREYHAVEN),
            elevation,
            forest * self.forest_interior,
            interior,
        )
    }
}

/// `colour` multiplied by `tint`, channel by channel.
#[must_use]
pub fn tinted(colour: [f32; 3], tint: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| colour[i] * tint[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_look_parses_and_differs_from_greyhaven() {
        for name in NAMES {
            let look = Look::named(name).unwrap();
            assert_ne!(look, Look::default(), "{name}");
            assert_ne!(
                look.grade(40., 0., 0.),
                grading::greyhaven(40., 0., 0.),
                "{name}"
            );
        }
        assert!(Look::named("greyhaven").is_none());
    }

    #[test]
    fn an_empty_look_is_greyhaven() {
        let look = Look::from_json("{}").unwrap();
        assert_eq!(look, Look::default());
        for elevation in [-20., 3., 60.] {
            assert_eq!(
                look.grade(elevation, 1., 0.),
                grading::greyhaven(elevation, 1., 0.)
            );
        }
        assert!(Look::from_json(r#"{"glare": 1}"#).is_err());
    }
}
