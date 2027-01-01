//! Art-direction looks (#1722, #1727): whole-frame presets over what the renderer already has
//! (tone mapping, the grade at three hours, sun, sky and bounce light, distance fog and its sun
//! glow, the authored ground mist, bloom, ambient occlusion's reach, and colour shifts of the
//! nature library's leaves, wood and rock and of the ground), each a file in
//! `content/greyhaven/looks/`, over Greyhaven's hour curves (`lighting`, `grading`, `mist`).
//! Greyhaven's own look is [`Look::greyhaven`] (`greyhaven.json`, `docs/ART_DIRECTION.md`), which
//! every client draws; the others are review only, drawn when a review switch names one, never
//! the player's settings. Renderer-neutral numbers, presentation only.

use crate::foliage::Backlight;
use crate::grading::{self, Grade, Hours};
use crate::lighting::{Fog, SceneLight};
use crate::mist::HeightFog;
use mmorpg_greyhaven::terrain_zone::TerrainZone;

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
    /// Stops brighter than the exposure curve.
    pub exposure: f32,
    /// The grade by day, at golden hour and at night; the base hours (`grading::GREYHAVEN`)
    /// without one.
    pub grade: Option<Hours>,
    /// How much of the Wolfrun ruins' canopy grade applies (1: all of it).
    pub forest_interior: f32,
    pub light: Light,
    pub fog: Haze,
    pub mist: Haze,
    /// The emissive bloom without one.
    pub bloom: Option<Bloom>,
    pub occlusion: Occlusion,
    /// Leaves, grass and flower cards of the nature library.
    pub foliage: Material,
    /// The nature library's trunks, roots and rocks.
    pub wood_and_rock: Material,
    /// The terrain's layers.
    pub ground: Material,
    /// The planet's ground under the sky, below the horizon (#2102, render-engine's and
    /// three-lighting's `groundAlbedo`, linear): past the far plane the sky shows it as the haze
    /// over it; their default (0.3 grey) without one.
    pub sky_ground: Option<[f32; 3]>,
    /// Moss on kit stone (#1745, `crate::surface_detail`): its linear albedo in place of the
    /// kit descriptor's; the descriptor's without one.
    pub moss: Option<[f32; 3]>,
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
            sky_ground: None,
            moss: None,
        }
    }
}

/// The review looks in `content/greyhaven/looks/`, by name (#1722; the two blends between
/// painterly and grounded, #1727). [`Look::named`] also takes `greyhaven` and `base`.
pub const NAMES: [&str; 5] = [
    "painterly",
    "grounded",
    "storybook",
    "blend-painterly",
    "blend-grounded",
];

static GREYHAVEN: std::sync::LazyLock<Look> = std::sync::LazyLock::new(|| {
    Look::from_json(include_str!(
        "../../../content/greyhaven/looks/greyhaven.json"
    ))
    .expect("Greyhaven's look parses")
});

impl Look {
    /// A look file.
    ///
    /// # Errors
    ///
    /// For malformed JSON or an unknown field.
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|error| format!("look: {error}"))
    }

    /// Greyhaven's look (#1727, `greyhaven.json`): half painterly, half grounded, as every
    /// client draws it by default.
    #[must_use]
    pub fn greyhaven() -> &'static Self {
        &GREYHAVEN
    }

    /// The look terrain zone `zone` is drawn in (#2102): its own `content/<zone>/looks/<zone>.json`, or
    /// Greyhaven's for a zone without one (and for every zone that is not a terrain zone).
    #[must_use]
    pub fn of_terrain_zone(zone: Option<TerrainZone>) -> &'static Self {
        static ISENDALE: std::sync::LazyLock<Look> = std::sync::LazyLock::new(|| {
            Look::from_json(include_str!(
                "../../../content/isendale/looks/isendale.json"
            ))
            .expect("Isendale's look parses")
        });
        match zone {
            Some(TerrainZone::Isendale) => &ISENDALE,
            Some(TerrainZone::Greyhaven) | None => &GREYHAVEN,
        }
    }

    /// The look logical zone `zone` is drawn in ([`Self::of_terrain_zone`]).
    #[must_use]
    pub fn of_zone(zone: mmorpg_core::ZoneId) -> &'static Self {
        Self::of_terrain_zone(
            TerrainZone::ALL
                .into_iter()
                .find(|terrain| terrain.id() == zone),
        )
    }

    /// The look a scenery is drawn in ([`Self::of_terrain_zone`]).
    #[must_use]
    pub fn of_scenery(scenery: &mmorpg_scenery::Scenery) -> &'static Self {
        Self::of_terrain_zone(scenery.terrain_zone())
    }

    /// The look `name` as it ships in the build: one of [`NAMES`], `greyhaven` (the default) or
    /// `base` (the hour curves alone, Greyhaven's look before #1727); `None` for another name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        let json = match name {
            "greyhaven" => return Some(GREYHAVEN.clone()),
            "base" => return Some(Self::default()),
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

    /// The grade at the sun's `elevation`, as [`grading::graded`] blends it, over this look's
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

    /// This look's light on one frame's `light`: its exposure, the sun, moon, sky and bounce
    /// scaled and tinted, and the distance fog's sun glow reshaped.
    pub fn light(&self, light: &mut SceneLight) {
        let terms = &self.light;
        light.ev100 -= self.exposure;
        light.sun_color = tinted(light.sun_color, terms.sun_tint);
        light.sun_lux *= terms.sun;
        light.moon_lux *= terms.moon;
        light.environment_intensity *= terms.sky;
        light.bounce_color = tinted(light.bounce_color, terms.bounce_tint);
        light.bounce_nits *= terms.bounce;
        light.sun_glow = glowed(light.sun_glow, &self.fog);
        light.sun_glow_exponent *= self.fog.glow_exponent;
    }

    /// This look's distance fog: tinted and thickened.
    pub fn fog(&self, fog: &mut Fog) {
        fog.color = tinted(fog.color, self.fog.tint);
        fog.visibility *= self.fog.amount;
    }

    /// This look's ground mist (made in its [`Look::fog`]'s colour): tinted, thickened and its
    /// glow reshaped.
    pub fn mist(&self, mist: &mut HeightFog) {
        let haze = &self.mist;
        mist.color = tinted(mist.color, haze.tint);
        mist.glow = glowed(mist.glow, haze);
        mist.glow_exponent *= haze.glow_exponent;
        for volume in &mut mist.volumes {
            volume.density *= haze.amount;
        }
    }

    /// A leaf's `light` through it, as this look's foliage lets it.
    #[must_use]
    pub fn backlight(&self, light: Backlight) -> Backlight {
        let scale = self.foliage.backlight;
        Backlight {
            diffuse_transmission: (light.diffuse_transmission * scale).min(1.),
            forward_scatter: light.forward_scatter * scale,
            ..light
        }
    }
}

/// A sun glow (linear colour, strength in alpha) through `haze`'s glow tint and strength.
fn glowed([r, g, b, a]: [f32; 4], haze: &Haze) -> [f32; 4] {
    let [tr, tg, tb] = haze.glow_tint;
    [r * tr, g * tg, b * tb, a * haze.glow]
}

/// `colour` multiplied by `tint`, channel by channel.
#[must_use]
pub fn tinted(colour: [f32; 3], tint: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| colour[i] * tint[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each terrain zone is drawn in its own look (#2102); every other zone in Greyhaven's.
    #[test]
    fn a_zone_is_drawn_in_its_own_look() {
        let isendale = Look::of_zone(TerrainZone::Isendale.id());
        assert_ne!(isendale, Look::greyhaven());
        assert!(std::ptr::eq(
            Look::of_zone(TerrainZone::Greyhaven.id()),
            Look::greyhaven()
        ));
        assert!(std::ptr::eq(
            Look::of_zone(mmorpg_core::sandbox::ZONE_ID),
            Look::greyhaven()
        ));
        // Cooler: its sun less amber than Greyhaven's.
        assert!(isendale.light.sun_tint[2] > Look::greyhaven().light.sun_tint[2]);
    }

    #[test]
    fn every_shipped_look_parses_and_differs_from_the_base() {
        for name in NAMES.iter().chain(&["greyhaven"]) {
            let look = Look::named(name).unwrap();
            assert_ne!(look, Look::default(), "{name}");
            assert_ne!(
                look.grade(40., 0., 0.),
                grading::graded(&grading::GREYHAVEN, 40., 0., 0.),
                "{name}"
            );
        }
        assert_eq!(Look::named("greyhaven").as_ref(), Some(Look::greyhaven()));
        assert!(Look::named("default").is_none());
    }

    #[test]
    fn the_base_look_is_the_hour_curves_alone() {
        let look = Look::from_json("{}").unwrap();
        assert_eq!(look, Look::default());
        assert_eq!(Look::named("base"), Some(Look::default()));
        for elevation in [-20., 3., 60.] {
            assert_eq!(
                look.grade(elevation, 1., 0.),
                grading::graded(&grading::GREYHAVEN, elevation, 1., 0.)
            );
        }
        let light = SceneLight::new(0.6, 0., true, 1., 0.);
        let mut lit = light;
        look.light(&mut lit);
        assert_eq!(lit, light);
        assert!(Look::from_json(r#"{"glare": 1}"#).is_err());
    }

    /// The WebGL 2 page draws Greyhaven's tone mapping only (`web/src/world/lighting.ts`).
    #[test]
    fn greyhavens_look_keeps_the_tone_mapping_every_backend_draws() {
        assert_eq!(Look::greyhaven().tonemapping, Tonemapping::TonyMcMapface);
    }
}
