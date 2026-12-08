//! Greyhaven's scene lighting (#526, #529, #600, #1059): the sun path, exposure by sun elevation,
//! moonlight, the sunlit ground's bounce, aerial perspective and, for a frame drawn without the
//! atmosphere, an analytic sky. Both clients light alike from here; each keeps only its renderer
//! binding (render-engine natively, its three.js port in the browser), which places the sun and
//! moon from [`NOON_ELEVATION_DEGREES`] and [`MOON_LAG_HOURS`] and turns [`SceneLight`] into its
//! scene. Presentation only: nothing here feeds gameplay.

use crate::{
    colour::{mix, rgb},
    quality::Host,
};

/// Greyhaven's sun path: 60° above the southern horizon at noon ...
pub const NOON_ELEVATION_DEGREES: f32 = 60.0;
/// ... and the moon opposite, 12 hours behind.
pub const MOON_LAG_HOURS: f32 = 12.0;
/// Moonlight in lux: brighter than a real full moon (0.25 lx) so night stays playable.
pub const MOON_LUX: f32 = 2.0;
/// Cool, slightly blue moonlight, linear RGB.
pub const MOON_COLOR: [f32; 3] = [0.75, 0.85, 1.0];
/// EV100 by sun elevation in degrees, interpolated linearly: render-engine's `sky_day_cycle`
/// oracle curve with a half-stop darker noon for Greyhaven's earth/stone palette, and a
/// brighter-than-physical night for play.
pub const EXPOSURE: [(f32, f32); 5] = [
    (-12.0, 2.0),
    (-4.0, 6.0),
    (2.0, 11.0),
    (15.0, 13.8),
    (60.0, 15.0),
];
/// Below this sun elevation (degrees) the sun casts no shadows; its light has faded out.
pub const SHADOWLESS_BELOW: f32 = -3.0;
/// Daylight bounce from the sunlit ground, cd/m², and its warm grass-and-earth colour (#874): the
/// atmosphere's environment light is the sky alone, so a sun shadow on the meadow kept only that
/// cold sky light and read as an ink-black slab. A uniform fill lifts shadows to about a quarter
/// of the sunlit ground while barely brightening it.
pub const BOUNCE_NITS: f32 = 6000.0;
/// The bounce's colour, linear RGB.
pub const BOUNCE_COLOR: [f32; 3] = [1.0, 0.96, 0.86];
/// How far Greyhaven's air hides the scene (#526): atmospheric fog whose contrast falls to
/// [`FOG_CONTRAST_THRESHOLD`] here, about 5 % haze at 100 m and 26 % at 600 m, so the distant
/// ranges stay shaded silhouettes.
pub const FOG_VISIBILITY_METRES: f32 = 6000.0;
/// Bevy's revised Koschmieder contrast threshold.
pub const FOG_CONTRAST_THRESHOLD: f32 = 0.05;
/// Per-channel weights of the fog's extinction and inscattering: red fades and blue gathers
/// first, so distant ranges turn blue but keep their shading.
pub const FOG_EXTINCTION: [f32; 3] = [1.1, 1.0, 0.9];
/// See [`FOG_EXTINCTION`].
pub const FOG_INSCATTERING: [f32; 3] = [0.9, 1.0, 1.1];

/// Emissive presentation colours are scaled to this luminance in cd/m²: flames, lamp glass and
/// lit windows glow in their own colour at night; by day the sun outshines them.
pub const EMISSIVE_NITS: f32 = 80.0;

/// The sun's cascaded shadows for the gameplay camera, 4 to 30 m from the player: where they
/// start and end, the first cascade's far bound (the others spaced exponentially to the end), the
/// blend between cascades and the biases. Each client draws [`sun_cascades`] of them over the
/// same range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunShadowRange {
    /// View distance where shadows start, metres.
    pub min_distance: f64,
    /// Far bound of the first cascade, metres.
    pub first_cascade_far_bound: f64,
    /// View distance where shadows end, metres.
    pub max_distance: f64,
    /// Share of each cascade's far bound blended into the next one.
    pub overlap_proportion: f64,
    /// World-space offset towards the light.
    pub depth_bias: f64,
    /// Offset along the surface normal, in shadow texels.
    pub normal_bias: f64,
}

/// Greyhaven's sun shadows on both clients.
pub const SUN_SHADOWS: SunShadowRange = SunShadowRange {
    min_distance: 0.2,
    first_cascade_far_bound: 12.0,
    max_distance: 160.0,
    overlap_proportion: 0.2,
    depth_bias: 0.02,
    normal_bias: 1.8,
};

/// How many sun cascades a client draws over [`SUN_SHADOWS`]' range: four natively, three in the
/// browser, where three.js redraws the scene once per cascade, one draw call per mesh, and a
/// fourth cascade cost about a fifth of the frame rate in Greyhaven (#600) and, with static
/// scenery batched (#615), still about a tenth (45 instead of 50 fps in Chrome on an RTX 3060 Ti).
#[must_use]
pub const fn sun_cascades(host: Host) -> usize {
    match host {
        Host::Native => 4,
        Host::Browser => 3,
    }
}

/// How often each sun cascade, nearest first, is redrawn (#1083, #1335): the near one every
/// frame, the far ones every other frame each. A kept cascade holds its map and matrices (no
/// swimming) and is redrawn early when the view leaves it. A client takes the first
/// [`sun_cascades`] of them.
pub const CASCADE_UPDATE_INTERVALS: [u32; 4] = [1, 2, 2, 2];

/// The update intervals of `host`'s cascades ([`CASCADE_UPDATE_INTERVALS`]).
#[must_use]
pub fn cascade_update_intervals(host: Host) -> &'static [u32] {
    &CASCADE_UPDATE_INTERVALS[..sun_cascades(host)]
}

/// A caster whose bounds are under this many texels of a cascade casts nothing there: under the
/// shadow filter it would leave a faint smudge of a few texels.
pub const MIN_CASTER_TEXELS: f32 = 2.0;

/// The Outpost, western mill and Wolfrun approach share one light grade (#1299).
/// Blend back to the wider Vale over the outskirts. Use the character's position
/// so orbiting the camera cannot change the grade.
#[must_use]
pub fn outpost_weight(x: f64, z: f64) -> f32 {
    let distance = (x + 22.).hypot(z - 18.);
    let t = ((135. - distance) / 65.).clamp(0., 1.);
    (t * t * (3. - 2. * t)) as f32
}

/// Aerial perspective at a cosmetic hour. Colour is sRGB and displayed without exposure.
#[derive(Clone, Debug, PartialEq)]
pub struct Fog {
    pub color: [f32; 3],
    pub visibility: f32,
}

impl Fog {
    #[must_use]
    pub fn at(hour: f32, outpost: f32) -> Self {
        let elevation = (f64::from(hour - 12.) / 24. * std::f64::consts::TAU).cos();
        let amount = ((elevation + 0.15) / 0.8).clamp(0., 1.);
        let daylight = amount * amount * (3. - 2. * amount);
        let dusk = (1. - elevation * elevation).powi(3);
        let horizon = mix(mix(0x38475e, 0xcfe0ea, daylight), 0xe4a176, dusk * 0.55);
        let vale = mix(horizon, 0x9faeb3, daylight);
        let woodland = mix(mix(0x2d4d57, 0x849f9c, daylight), 0x778784, dusk * 0.35);
        Self {
            color: rgb(mix(vale, woodland, f64::from(outpost))),
            visibility: blend(FOG_VISIBILITY_METRES, 1250., outpost),
        }
    }
}

fn blend(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn blend_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| blend(a[i], b[i], t))
}

/// Without the atmosphere the sun is filtered by an analytic Earth atmosphere: Bevy's Rayleigh,
/// Mie and ozone optical depths at the zenith, over the Kasten–Young air mass.
const ZENITH_OPTICAL_DEPTH: [f32; 3] = [0.0663, 0.1468, 0.2762];
/// Without the atmosphere, the sky's ambient light in cd/m² by sun elevation in degrees, tuned
/// against the native frames ...
const SKY_AMBIENT: [(f32, f32); 7] = [
    (-12.0, 0.35),
    (-4.0, 3.0),
    (0.0, 900.0),
    (3.0, 2000.0),
    (8.0, 3500.0),
    (15.0, 6000.0),
    (60.0, 11000.0),
];
/// ... in this colour by day ...
const SKY_COLOR: [f32; 3] = [0.8, 0.88, 1.0];
/// ... turning to this one round sunrise and sunset.
const TWILIGHT_COLOR: [f32; 3] = [0.86, 0.84, 0.88];

fn interpolate(table: &[(f32, f32)], x: f32) -> f32 {
    let first = table[0];
    if x <= first.0 {
        return first.1;
    }
    for pair in table.windows(2) {
        let [(x0, y0), (x1, y1)] = [pair[0], pair[1]];
        if x <= x1 {
            return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
        }
    }
    table[table.len() - 1].1
}

/// EV100 for a sun `elevation` in degrees, from [`EXPOSURE`].
#[must_use]
pub fn ev100(elevation: f32) -> f32 {
    interpolate(&EXPOSURE, elevation)
}

/// The sun's elevation in degrees from the up component of the unit direction towards it.
#[must_use]
pub fn sun_elevation(to_sun_up: f32) -> f32 {
    to_sun_up.clamp(-1.0, 1.0).asin().to_degrees()
}

/// The atmospheric fog's per-metre extinction and inscattering coefficients for a `visibility`
/// in metres (Koschmieder at [`FOG_CONTRAST_THRESHOLD`], weighted by [`FOG_EXTINCTION`] and
/// [`FOG_INSCATTERING`]).
#[must_use]
pub fn fog_coefficients(visibility: f32) -> ([f32; 3], [f32; 3]) {
    let density = -FOG_CONTRAST_THRESHOLD.ln() / visibility;
    (
        FOG_EXTINCTION.map(|weight| weight * density),
        FOG_INSCATTERING.map(|weight| weight * density),
    )
}

/// The share of the raw sunlight reaching the ground at a sun `elevation` in degrees, per linear
/// RGB channel, through the analytic atmosphere; zero below the horizon, fading out over the
/// last half degree as the disc sets.
#[must_use]
pub fn sunlight(elevation: f32) -> [f32; 3] {
    if elevation <= -0.5 {
        return [0.0; 3];
    }
    let e = elevation.max(0.0);
    let air_mass = 1.0 / (e.to_radians().sin() + 0.50572 * (e + 6.07995).powf(-1.6364));
    let setting = ((elevation + 0.5) / 0.5).min(1.0);
    ZENITH_OPTICAL_DEPTH.map(|depth| setting * (-depth * air_mass).exp())
}

/// One frame's lighting by the sun's height, the viewer's cave adaptation and whether the
/// atmosphere draws the sky: everything a client's renderer binding sets besides the sun's and
/// moon's directions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneLight {
    /// The sun's elevation in degrees.
    pub elevation: f32,
    /// The camera's exposure: [`ev100`] by the sun, darkened towards a cave's in the interior.
    pub ev100: f32,
    /// How much outdoor light (sun, moon, bounce) reaches the viewer: 1 outdoors, a
    /// thousandth deep in a cave.
    pub transmission: f32,
    /// The sky's environment light relative to the atmosphere's own: less diffuse fill by day,
    /// so the relief and cast shadows keep their contrast.
    pub environment_intensity: f32,
    /// The [`BOUNCE_COLOR`] fill's brightness in cd/m², by daylight.
    pub bounce_nits: f32,
    /// Direct sun colour and lux before atmospheric attenuation.
    pub sun_color: [f32; 3],
    pub sun_lux: f32,
    /// Moon colour and lux before atmospheric attenuation.
    pub moon_color: [f32; 3],
    pub moon_lux: f32,
    /// Linear RGB of the low diffuse fill.
    pub bounce_color: [f32; 3],
    /// Whether the sun casts shadows (above [`SHADOWLESS_BELOW`]).
    pub sun_shadows: bool,
    /// Without the atmosphere: the analytic sunlight's lux per linear RGB channel ...
    pub sunlight: [f32; 3],
    /// ... and the sky's ambient light colour ...
    pub ambient_color: [f32; 3],
    /// ... and brightness in cd/m².
    pub ambient_nits: f32,
    /// The fog's sun inscattering (#1698, render-engine's and three-lighting's
    /// `directional_light_color`): this linear colour times its alpha, times the exposed sun,
    /// is added to the fog where the view looks towards the sun ([`sun_glow`]).
    pub sun_glow: [f32; 4],
    /// How tightly that glow gathers round the sun (`directional_light_exponent`).
    pub sun_glow_exponent: f32,
}

/// The fog's warm haze towards the sun at a sun `elevation` in degrees (#1698): faint and wide
/// at noon, strongest, warmest and tightest at golden hour, gone once the sun has set. Returns
/// the colour with its strength in alpha, and the exponent.
#[must_use]
pub fn sun_glow(elevation: f32) -> ([f32; 4], f32) {
    let golden = golden_hour(elevation);
    let color = sun_glow_color(elevation);
    (
        [
            color[0],
            color[1],
            color[2],
            sun_up(elevation) * blend(SUN_GLOW_STRENGTH[0], SUN_GLOW_STRENGTH[1], golden),
        ],
        blend(SUN_GLOW_EXPONENT[0], SUN_GLOW_EXPONENT[1], golden),
    )
}

/// The sun glow's linear colour at a sun `elevation` in degrees: pale at noon, amber at golden
/// hour ([`sun_glow`], and the ground mist's, [`crate::mist`]).
#[must_use]
pub fn sun_glow_color(elevation: f32) -> [f32; 3] {
    blend_rgb(SUN_GLOW_NOON, SUN_GLOW_GOLDEN, golden_hour(elevation))
}

/// How far the sun is up at `elevation` degrees for its glow: 0 once it has set, 1 a degree
/// above the horizon.
#[must_use]
pub fn sun_up(elevation: f32) -> f32 {
    smoothstep(-2.0, 1.0, elevation)
}

/// How golden the hour is at a sun `elevation` in degrees: 1 low in the sky, 0 from 30°.
#[must_use]
pub fn golden_hour(elevation: f32) -> f32 {
    1.0 - smoothstep(4.0, 30.0, elevation)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The sun glow's colour at noon and at golden hour, linear RGB ...
const SUN_GLOW_NOON: [f32; 3] = [1.0, 0.92, 0.78];
const SUN_GLOW_GOLDEN: [f32; 3] = [1.0, 0.62, 0.3];
/// ... its strength ...
const SUN_GLOW_STRENGTH: [f32; 2] = [0.06, 0.25];
/// ... and exponent.
const SUN_GLOW_EXPONENT: [f32; 2] = [6.0, 12.0];

impl SceneLight {
    /// The lighting with the sun in direction `to_sun_up` (the up component of the unit
    /// direction towards it), the viewer `interior` (0 outdoors, 1 in a cave) and the
    /// atmosphere drawing the `sky` (the world) or not (the character-selection stage, whose
    /// studio fill stays). `raw_sunlight` is the renderer's sunlight above the atmosphere, lux.
    /// `outpost` is the share of the Outpost grade at the viewer (zero for other scenes).
    #[must_use]
    pub fn new(to_sun_up: f32, interior: f32, sky: bool, raw_sunlight: f32, outpost: f32) -> Self {
        let elevation = sun_elevation(to_sun_up);
        let interior = interior.clamp(0.0, 1.0);
        let outpost = outpost * (1. - interior);
        let night = (-elevation / 10.).clamp(0., 1.);
        let exposure = ev100(elevation) - 0.3 * outpost * night;
        let transmission = 10_f32.powf(-3.0 * interior);
        // Keep the night/cave fill while allowing daylight relief and cast shadows to read.
        let daylight = (elevation / 15.0).clamp(0.0, 1.0);
        let sky_fill = if sky {
            0.9 - 0.25 * daylight + 0.25 * outpost * daylight
        } else {
            0.9
        };
        let environment_intensity =
            (sky_fill + (1.0 - sky_fill) * interior) * 10_f32.powf(-interior);
        let twilight = (1.0 - elevation.abs() / 8.0).max(0.0);
        // Render-engine compares directional radiance exactly when reusing the sky's
        // filtered environment. Its atmosphere already attenuates and reddens the
        // moving sun. Keep only the regional grade here, in steps across the fade,
        // so an advancing clock or a small movement does not refilter every frame.
        let sky_grade = (outpost * 16.).round() / 16.;
        let sun_color = blend_rgb([1.; 3], [0.83, 0.94, 1.], sky_grade);
        let sun_lux = raw_sunlight * blend(1., 0.65, sky_grade);
        let sun_transmission = sunlight(elevation);
        let (mut sun_glow, sun_glow_exponent) = sun_glow(elevation);
        // No sun haze inside a cave.
        sun_glow[3] *= 1. - interior;
        Self {
            sun_glow,
            sun_glow_exponent,
            elevation,
            ev100: exposure + (exposure.min(7.5) - exposure) * interior,
            transmission,
            environment_intensity,
            bounce_nits: (blend(BOUNCE_NITS, 4800., outpost) * daylight + 0.32 * outpost * night)
                * transmission,
            sun_color,
            sun_lux,
            moon_color: blend_rgb(MOON_COLOR, [0.60, 0.91, 1.], sky_grade),
            moon_lux: blend(MOON_LUX, 2.8, sky_grade),
            bounce_color: blend_rgb(BOUNCE_COLOR, [0.75, 0.96, 0.98], outpost),
            sun_shadows: elevation > SHADOWLESS_BELOW,
            sunlight: std::array::from_fn(|i| sun_transmission[i] * sun_color[i] * sun_lux),
            ambient_color: blend_rgb(
                blend_rgb(SKY_COLOR, TWILIGHT_COLOR, twilight),
                [0.72, 0.91, 0.96],
                outpost,
            ),
            ambient_nits: (interpolate(&SKY_AMBIENT, elevation) + 0.32 * outpost * night)
                * transmission
                * environment_intensity,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fog's sun haze is warmest and strongest at golden hour, faint at noon, gone at night
    /// and in a cave (#1698).
    #[test]
    fn the_sun_glow_follows_the_day() {
        let (noon, noon_exponent) = sun_glow(60.);
        let (golden, golden_exponent) = sun_glow(5.);
        assert!(golden[3] > 2. * noon[3] && noon[3] > 0.);
        assert!(golden[2] < noon[2], "golden hour's haze is warmer");
        assert!(golden_exponent > noon_exponent);
        assert_eq!(sun_glow(-5.).0[3], 0.);
        assert_eq!(SceneLight::new(0.1, 1., true, 1., 0.).sun_glow[3], 0.);
        assert!(SceneLight::new(0.1, 0., true, 1., 0.).sun_glow[3] > 0.);
    }

    /// The browser draws the first three of the native client's four cascades, at their cadence.
    #[test]
    fn each_client_takes_its_cascades_at_the_shared_cadence() {
        assert_eq!(cascade_update_intervals(Host::Native), [1, 2, 2, 2]);
        assert_eq!(cascade_update_intervals(Host::Browser), [1, 2, 2]);
    }

    /// The range is kept in `f64`, so the browser reads the decimals as written; narrowed for the
    /// native renderer they are the `f32` values it used before (#1573).
    #[test]
    #[allow(clippy::float_cmp)]
    fn the_sun_shadow_range_narrows_to_the_native_values() {
        let s = SUN_SHADOWS;
        assert_eq!(
            [
                s.min_distance,
                s.first_cascade_far_bound,
                s.max_distance,
                s.overlap_proportion,
                s.depth_bias,
                s.normal_bias
            ]
            .map(|value| value as f32),
            [0.2_f32, 12.0, 160.0, 0.2, 0.02, 1.8]
        );
    }

    #[test]
    fn exposure_keeps_daylight_contrast_and_brightens_night() {
        assert_eq!(ev100(60.0), 15.0);
        assert_eq!(ev100(90.0), 15.0);
        assert_eq!(ev100(15.0), 13.8);
        assert_eq!(ev100(2.0), 11.0);
        assert_eq!(ev100(-40.0), 2.0);
        assert!(ev100(-8.0) > 2.0 && ev100(-8.0) < 6.0);
    }

    #[test]
    fn a_cave_darkens_the_outdoor_light_and_opens_the_exposure() {
        let noon = 60f32.to_radians().sin();
        let outdoors = SceneLight::new(noon, 0.0, true, 1.0, 0.);
        let cave = SceneLight::new(noon, 1.0, true, 1.0, 0.);
        assert_eq!(outdoors.ev100, 15.0);
        assert_eq!(cave.ev100, 7.5);
        assert!((cave.transmission - 1e-3).abs() < 1e-6);
        assert!(outdoors.sun_shadows);
        assert!((outdoors.bounce_nits - BOUNCE_NITS).abs() < 1e-2);
        assert!(!SceneLight::new(-0.2, 0.0, true, 1.0, 0.).sun_shadows);
    }

    #[test]
    fn the_analytic_sun_reddens_low_and_sets() {
        let noon = sunlight(60.0);
        let low = sunlight(2.0);
        assert!(noon[0] > noon[2] && low[0] / low[2] > noon[0] / noon[2]);
        assert_eq!(sunlight(-1.0), [0.0; 3]);
        let (extinction, inscattering) = fog_coefficients(FOG_VISIBILITY_METRES);
        assert!(extinction[0] > extinction[2] && inscattering[2] > inscattering[0]);
    }

    #[test]
    fn outpost_light_reaches_the_wolfrun_approach_and_fades_into_the_vale() {
        let wolfrun = outpost_weight(-70., 17.);
        let outskirts = outpost_weight(-122., 18.);
        let far = outpost_weight(-160., 18.);
        assert_eq!(wolfrun, 1.);
        assert!(outskirts > 0. && outskirts < wolfrun);
        assert_eq!(far, 0.);
        assert!(Fog::at(12., wolfrun).visibility < Fog::at(12., far).visibility);
        let noon = 60_f32.to_radians().sin();
        let local = SceneLight::new(noon, 0., true, 1., wolfrun);
        let vale = SceneLight::new(noon, 0., true, 1., far);
        assert!(
            local.sun_lux < vale.sun_lux
                && local.environment_intensity > vale.environment_intensity
        );
        let midnight = SceneLight::new(-noon, 0., true, 1., wolfrun);
        assert!(midnight.bounce_nits > 0.);
        assert!(midnight.moon_color[1] > midnight.moon_color[0]);
    }

    #[test]
    fn sky_grade_keeps_directional_radiance_stable_through_the_day_and_between_fade_steps() {
        let radiance = |x, elevation: f32| {
            let light = SceneLight::new(
                elevation.to_radians().sin(),
                0.,
                true,
                127_500.,
                outpost_weight(x, 18.),
            );
            [
                light
                    .sun_color
                    .map(|c| c * light.sun_lux * light.transmission),
                light
                    .moon_color
                    .map(|c| c * light.moon_lux * light.transmission),
            ]
        };
        let grade = radiance(-112., 0.);
        for elevation in [-60., -4., 0., 2., 10., 60.] {
            assert_eq!(radiance(-112., elevation), grade);
            assert_eq!(radiance(-112.1, elevation), grade);
        }
        assert_ne!(radiance(-130., 0.), grade);
    }
}
