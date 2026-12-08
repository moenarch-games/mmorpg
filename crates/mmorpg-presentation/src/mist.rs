//! Authored ground mist (#1713): render-engine's height fog mist volumes (#279) and its sun glow,
//! which the light shafts march through the sun's shadows, placed per area in
//! `content/greyhaven/mist.json`. Renderer-neutral numbers; the native and WebGPU clients map
//! them onto `Viewport::set_height_fog`, the WebGL 2 browser onto three-lighting's
//! `Lighting.heightFog` (which draws the analytic glow without shafts). Presentation only.
//!
//! There is no zone-wide fog layer: Greyhaven's ground lies at many heights, so a layer low
//! enough for the ruins' hollow would flood every lower valley. Mist is only where an area
//! places it, and like the authored ambient life ([`crate::ambient_life`]) an area's mist is
//! drawn only while the camera is within its reach, so elsewhere the frame pays nothing for it.
//! Its colour is the distance fog's at the hour, the Outpost grade's included
//! ([`lighting::Fog::at`]).

use crate::lighting;
use std::sync::OnceLock;

/// At most this many volumes draw (render-engine's `MAX_MIST_VOLUMES`, three-lighting's too).
pub const MAX_VOLUMES: usize = 8;

/// Where a [`Volume`] is, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// An axis-aligned box whose density falls off by `falloff` (1/m) above its floor and fades
    /// in over `edge` metres inside each face: valley and lake mist.
    Box {
        min: [f32; 3],
        max: [f32; 3],
        falloff: f32,
        edge: f32,
    },
    /// A sphere, thickest at its centre and thinning to nothing at its surface: a patch of
    /// forest-floor mist.
    Sphere { centre: [f32; 3], radius: f32 },
}

/// One patch of mist: a [`Shape`] filled with mist of extinction `density` (1/m) where it is
/// thickest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    pub shape: Shape,
    pub density: f32,
}

/// One area's authored mist.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub name: String,
    /// x, z in metres.
    pub centre: [f32; 2],
    /// Drawn in full within `reach[0]` metres of the centre, fading out by `reach[1]`.
    pub reach: [f32; 2],
    /// The sun glow's strength at noon and at golden hour.
    pub glow: [f32; 2],
    /// The sun glow's exponent at noon and at golden hour.
    pub glow_exponent: [f32; 2],
    /// How far (m) the light shafts march along each view ray.
    pub shaft_distance: f32,
    pub volumes: Vec<Volume>,
}

/// One frame's mist, as render-engine's `HeightFog` takes it without a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightFog {
    /// sRGB, like [`lighting::Fog::color`]: blended into the exposed colour as it is.
    pub color: [f32; 3],
    /// Linear colour of the glow towards the sun, its strength in alpha.
    pub glow: [f32; 4],
    pub glow_exponent: f32,
    pub shaft_distance: f32,
    /// At most [`MAX_VOLUMES`], their densities scaled by the area's presence.
    pub volumes: Vec<Volume>,
}

/// The mist's colour by full daylight, sRGB: a pale, cool green-grey lifted over the woodland
/// fog's, so mist in sunlight reads as mist rather than as grey haze.
const DAY_MIST: [f32; 3] = [0.80, 0.85, 0.82];
/// How far towards [`DAY_MIST`] the fog's colour is lifted by full daylight.
const DAY_LIFT: f32 = 0.35;

impl Area {
    /// How much of this area's mist draws with the camera at `x`, `z` (metres): 1 within
    /// `reach[0]`, smoothly 0 by `reach[1]`.
    #[must_use]
    pub fn presence(&self, x: f64, z: f64) -> f32 {
        let distance = (x - f64::from(self.centre[0])).hypot(z - f64::from(self.centre[1])) as f32;
        let t = ((self.reach[1] - distance) / (self.reach[1] - self.reach[0])).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    /// The mist at `presence` ([`Area::presence`]) under a sun `elevation` in degrees, in the
    /// distance fog's sRGB `fog_color` at that hour ([`lighting::Fog::at`]).
    #[must_use]
    pub fn fog(&self, presence: f32, fog_color: [f32; 3], elevation: f32) -> HeightFog {
        let mut fog = self.sky(fog_color, elevation);
        fog.volumes = self.scaled(presence).collect();
        fog
    }

    /// The colour, glow and shaft distance of [`Area::fog`], without volumes.
    fn sky(&self, fog_color: [f32; 3], elevation: f32) -> HeightFog {
        let up = lighting::sun_up(elevation);
        let golden = lighting::golden_hour(elevation);
        let lift = DAY_LIFT * up * (1. - golden * 0.6);
        let [r, g, b] = lighting::sun_glow_color(elevation);
        let strength = self.glow[0] + (self.glow[1] - self.glow[0]) * golden;
        HeightFog {
            color: std::array::from_fn(|i| fog_color[i] + (DAY_MIST[i] - fog_color[i]) * lift),
            glow: [r, g, b, up * strength],
            glow_exponent: self.glow_exponent[0]
                + (self.glow_exponent[1] - self.glow_exponent[0]) * golden,
            shaft_distance: self.shaft_distance,
            volumes: Vec::new(),
        }
    }

    fn scaled(&self, presence: f32) -> impl Iterator<Item = Volume> + '_ {
        self.volumes.iter().map(move |volume| Volume {
            density: volume.density * presence,
            ..*volume
        })
    }
}

/// The mist with the camera at `x`, `z` (metres), under a sun `elevation` in degrees and in the
/// distance fog's sRGB `fog_color`: every present area's volumes (at most [`MAX_VOLUMES`], the
/// most present area's first) at their presence, in the most present area's glow. `None` away
/// from every area.
#[must_use]
pub fn fog_at(
    areas: &[Area],
    x: f64,
    z: f64,
    fog_color: [f32; 3],
    elevation: f32,
) -> Option<HeightFog> {
    let mut present: Vec<(&Area, f32)> = areas
        .iter()
        .map(|area| (area, area.presence(x, z)))
        .filter(|(_, presence)| *presence > 0.)
        .collect();
    present.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (first, _) = present.first()?;
    let mut fog = first.sky(fog_color, elevation);
    fog.volumes = present
        .iter()
        .flat_map(|(area, presence)| area.scaled(*presence))
        .take(MAX_VOLUMES)
        .collect();
    Some(fog)
}

/// The areas authored in a scene's `mist.json` (`{"areas": [...]}`, metres).
///
/// # Errors
///
/// For malformed JSON, an unknown shape, an empty or inverted reach or more than
/// [`MAX_VOLUMES`] volumes in an area.
pub fn authored_areas(json: &str) -> Result<Vec<Area>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        #[allow(dead_code)]
        note: Option<String>,
        areas: Vec<Authored>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct Authored {
        name: String,
        centre: [f32; 2],
        reach: [f32; 2],
        glow: [f32; 2],
        glow_exponent: [f32; 2],
        shaft_distance: f32,
        volumes: Vec<AuthoredVolume>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields, tag = "shape", rename_all = "camelCase")]
    enum AuthoredVolume {
        Box {
            min: [f32; 3],
            max: [f32; 3],
            falloff: f32,
            edge: f32,
            density: f32,
        },
        Sphere {
            centre: [f32; 3],
            radius: f32,
            density: f32,
        },
    }
    let file: File = serde_json::from_str(json).map_err(|error| format!("mist: {error}"))?;
    file.areas
        .into_iter()
        .map(|area| {
            if !(area.reach[0] >= 0. && area.reach[1] > area.reach[0]) {
                return Err(format!("mist {:?}: reach must grow", area.name));
            }
            if area.volumes.len() > MAX_VOLUMES {
                return Err(format!(
                    "mist {:?}: at most {MAX_VOLUMES} volumes",
                    area.name
                ));
            }
            Ok(Area {
                name: area.name,
                centre: area.centre,
                reach: area.reach,
                glow: area.glow,
                glow_exponent: area.glow_exponent,
                shaft_distance: area.shaft_distance,
                volumes: area
                    .volumes
                    .into_iter()
                    .map(|volume| match volume {
                        AuthoredVolume::Box {
                            min,
                            max,
                            falloff,
                            edge,
                            density,
                        } => Volume {
                            shape: Shape::Box {
                                min,
                                max,
                                falloff,
                                edge,
                            },
                            density,
                        },
                        AuthoredVolume::Sphere {
                            centre,
                            radius,
                            density,
                        } => Volume {
                            shape: Shape::Sphere { centre, radius },
                            density,
                        },
                    })
                    .collect(),
            })
        })
        .collect()
}

/// Greyhaven's authored mist (`content/greyhaven/mist.json`), parsed once.
#[must_use]
pub fn greyhaven() -> &'static [Area] {
    static AREAS: OnceLock<Vec<Area>> = OnceLock::new();
    AREAS.get_or_init(|| {
        authored_areas(include_str!("../../../content/greyhaven/mist.json"))
            .expect("content/greyhaven/mist.json is valid")
    })
}

/// Greyhaven's mist with the camera at `x`, `z` ([`fog_at`]).
#[must_use]
pub fn greyhaven_fog(x: f64, z: f64, fog_color: [f32; 3], elevation: f32) -> Option<HeightFog> {
    fog_at(greyhaven(), x, z, fog_color, elevation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mist_draws_round_its_areas_and_nowhere_else() {
        let ruins = [-95., 47.5];
        let fog = lighting::Fog::at(17.6, 1.).color;
        let near = greyhaven_fog(ruins[0], ruins[1], fog, 12.).expect("mist at the ruins");
        assert!(!near.volumes.is_empty() && near.volumes.len() <= MAX_VOLUMES);
        // Every volume sits in the ruins' woods or over Stillwater, below the canopy's top.
        for volume in &near.volumes {
            let ([x0, y0, z0], [x1, y1, z1]) = match volume.shape {
                Shape::Box { min, max, .. } => (min, max),
                Shape::Sphere { centre, radius } => {
                    (centre.map(|v| v - radius), centre.map(|v| v + radius))
                }
            };
            assert!(
                x0 > -130. && x1 < -55. && z0 > -80. && z1 < 70.,
                "{volume:?}"
            );
            assert!(y0 < 11. && y1 > 10. && y1 < 35., "{volume:?}");
            // A sphere is sunk, leaving a knee-high cap above the ruins' ground (about 10.8 m).
            if let Shape::Sphere { .. } = volume.shape {
                assert!(y1 < 13., "{volume:?}");
            }
        }
        // The Outpost's hub draws its own (#1737): inside the palisade's reach and low, a sunk
        // sphere only a cap above the brook's banks (the ground about 0 m).
        let outpost = greyhaven_fog(5., 31., fog, 12.).expect("mist at the Outpost");
        assert!(!outpost.volumes.is_empty() && outpost.volumes.len() <= 3);
        for volume in &outpost.volumes {
            let ([x0, y0, z0], [x1, y1, z1]) = match volume.shape {
                Shape::Box { min, max, .. } => (min, max),
                Shape::Sphere { centre, radius } => {
                    (centre.map(|v| v - radius), centre.map(|v| v + radius))
                }
            };
            assert!(x0 > -40. && x1 < 40. && z0 > -15. && z1 < 55., "{volume:?}");
            assert!(y0 < 0. && y1 > 0. && y1 < 20., "{volume:?}");
            if let Shape::Sphere { .. } = volume.shape {
                assert!(y1 < 2., "{volume:?}");
            }
        }
        // The eastern vale draws none.
        assert_eq!(greyhaven_fog(600., 0., fog, 12.), None);
    }

    #[test]
    fn the_mist_fades_out_over_its_reach() {
        let area = &greyhaven()[0];
        let [x, z] = area.centre.map(f64::from);
        assert_eq!(area.presence(x, z), 1.);
        let between = area.presence(x + f64::from(area.reach[0] + area.reach[1]) / 2., z);
        assert!(between > 0. && between < 1.);
        assert_eq!(area.presence(x + f64::from(area.reach[1]) + 1., z), 0.);
        let full = area.fog(1., [0.5; 3], 20.);
        let half = area.fog(0.5, [0.5; 3], 20.);
        assert_eq!(half.volumes[0].density * 2., full.volumes[0].density);
    }

    #[test]
    fn the_glow_is_strongest_at_golden_hour_and_gone_at_night() {
        let area = &greyhaven()[0];
        let noon = area.fog(1., [0.5; 3], 60.);
        let golden = area.fog(1., [0.5; 3], 5.);
        let night = area.fog(1., [0.5; 3], -20.);
        assert!(golden.glow[3] > noon.glow[3] && noon.glow[3] > 0.);
        assert_eq!(night.glow[3], 0.);
        // Stronger than the distance fog's own glow (#1698).
        assert!(golden.glow[3] > lighting::sun_glow(5.).0[3]);
        // By day the mist is lifted towards a pale grey-green; at night it keeps the fog's.
        assert!(noon.color[1] > 0.5);
        assert_eq!(night.color, [0.5; 3]);
    }

    #[test]
    fn malformed_mist_is_refused() {
        let area = |reach: &str, volumes: &str| {
            format!(
                r#"{{"areas": [{{"name": "a", "centre": [0, 0], "reach": {reach}, "glow": [0, 1], "glowExponent": [1, 2], "shaftDistance": 60, "volumes": [{volumes}]}}]}}"#
            )
        };
        let sphere = r#"{"shape": "sphere", "centre": [0, 0, 0], "radius": 1, "density": 0.1}"#;
        assert!(authored_areas(&area("[10, 20]", sphere)).is_ok());
        assert!(authored_areas(&area("[20, 10]", sphere)).is_err());
        assert!(authored_areas(&area("[10, 20]", &[sphere; 9].join(","))).is_err());
        assert!(
            authored_areas(&area(
                "[10, 20]",
                r#"{"shape": "cone", "centre": [0, 0, 0], "radius": 1, "density": 0.1}"#
            ))
            .is_err()
        );
    }
}
