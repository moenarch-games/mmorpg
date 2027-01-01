//! Greyhaven's water surfaces drawn with the renderer's own water material (#1342,
//! render-engine `WaterMaterial`): the opaque bed, banks and stones show through by depth,
//! deeper water darkens and reflects, and ripples move with the current. Both clients lower a
//! [`Water`] preset to that material unchanged; presentation only, the authoritative water
//! volumes and currents are core's.

/// A water surface's material (render-engine `WaterMaterial` / three-lighting
/// `WaterParameters`). Colours are linear RGB.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Water {
    /// Beer–Lambert absorption per metre of water the light crosses.
    pub absorption: [f32; 3],
    /// The water body's diffuse albedo: the tint deep water tends to.
    pub scattering: [f32; 3],
    /// The current in metres per second: along the mesh's UVs (authored in metres, u
    /// downstream) when [`Water::along_uv`], else in world x/z.
    pub flow: [f32; 2],
    #[serde(skip)]
    pub along_uv: bool,
    /// Wavelength of the larger ripples in metres.
    pub ripple_scale: f32,
    /// Ripple slope; 0 is a mirror.
    pub ripple_strength: f32,
    /// How fast the two ripple scales drift apart on top of the current (m/s): wind.
    pub ripple_drift: f32,
    pub perceptual_roughness: f32,
    /// How far ripples bend the view of the bed; 0 off.
    pub refraction: f32,
    /// Depth in metres assumed where nothing is drawn behind the surface.
    pub fallback_depth: f32,
    /// Slope of the small directional waves riding the current (render-engine#229); 0 off.
    pub waves: f32,
    /// The longest wavelet's wavelength in metres.
    pub wave_length: f32,
    /// How much of the surface foam may cover along shores and around stones; 0 off.
    pub foam: f32,
    /// The water depth in metres under which foam forms.
    pub foam_depth: f32,
    /// How far in metres from where the water meets the bed foam reaches.
    pub foam_width: f32,
    /// Contrast of the sun's caustics on the visible bed; 0 off.
    pub caustics: f32,
    /// The caustic network's cell size in metres.
    pub caustic_scale: f32,
    /// The surface's mesh carries per-vertex inputs ([`stream_inputs`], render-engine#229):
    /// the local current as a factor of [`Water::flow`] and the foam it allows.
    #[serde(skip)]
    pub vertex_inputs: bool,
}

/// A stream surface vertex's inputs (#1530, render-engine#229 `vertex_inputs`) from the drawn
/// geography under it: `across` 0 on the centre line to 1 at the bank, `depth` the metres of
/// water over the drawn bed at its station's centre, `mouth` 0 where the stream meets a lake to
/// 1 a few metres up it. Returns the local current as a factor of the stream's own (riffles
/// over shallow gravel, slower pools, slack water along the banks and into a lake) and the foam
/// allowed (along the banks, and mid-stream only over riffles). Presentation only: the
/// authoritative current is core's, one speed per channel.
#[must_use]
pub fn stream_inputs(across: f64, depth: f64, mouth: f64) -> [f64; 2] {
    // 0 over a deep pool (0.6 m or more) to 1 over a shallow riffle (0.15 m or less).
    let riffle = ((0.6 - depth) / 0.45).clamp(0., 1.);
    let across = across.clamp(0., 1.);
    let mouth = mouth.clamp(0., 1.);
    let current = (0.7 + 0.65 * riffle) * (1. - 0.6 * across * across) * (0.35 + 0.65 * mouth);
    let foam = (0.3 + 0.5 * riffle) + (1. - (0.3 + 0.5 * riffle)) * across;
    [current, foam]
}

/// A body of water the camera can look through from inside (#1530, render-engine#230): one of
/// the content's authoritative water volumes, the box the renderer's underwater optics fill
/// (its top the flat surface) and the preset its surface is drawn with, so the view from
/// inside matches the view from above. Presentation only: swimming, breath and currents stay
/// core's.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    volume: mmorpg_core::WaterVolume,
    /// The box's corners in metres; `max[1]` is the surface.
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub water: Water,
}

impl Body {
    /// How many breathable air pockets the body holds.
    #[must_use]
    pub fn air_pockets(&self) -> usize {
        self.volume.air_pockets.len()
    }
}

/// How far below its surface a body's box reaches, in metres: past every Greyhaven bed, which
/// the opaque scene draws and which hides what lies beyond it.
const BODY_DEPTH_METRES: f32 = 40.;
/// A camera this far above a body's surface, over its footprint, still gets its volume: the
/// waterline sweeps across the frame as a swimming camera crosses the surface.
const ABOVE_SURFACE_UNITS: i32 = 300;

/// The preset a still body's surface is drawn with: the wetlands' peat pools, every other lake
/// clear.
#[must_use]
pub fn still(name: &str) -> Water {
    if mmorpg_greyhaven::greyhaven_vale::marsh::WATERS
        .iter()
        .any(|marsh| marsh.name == name)
    {
        POOL
    } else {
        LAKE
    }
}

/// The content's water volumes as bodies, in content order.
#[must_use]
pub fn bodies(waters: &[mmorpg_core::WaterVolume]) -> Vec<Body> {
    let m = |units: i32| units as f32 / mmorpg_core::UNITS_PER_METRE as f32;
    waters
        .iter()
        .map(|volume| {
            let (min, max, water) = match &volume.channel {
                Some(channel) => {
                    let along = |axis: usize| channel.points.iter().map(move |p| p[axis]);
                    let (x0, x1) = (along(0).min(), along(0).max());
                    let (z0, z1) = (along(1).min(), along(1).max());
                    let w = channel.half_width;
                    (
                        [x0.unwrap_or(0) - w, z0.unwrap_or(0) - w],
                        [x1.unwrap_or(0) + w, z1.unwrap_or(0) + w],
                        stream(m(channel.current)),
                    )
                }
                None => (
                    [
                        volume.centre[0] - volume.radii[0],
                        volume.centre[1] - volume.radii[1],
                    ],
                    [
                        volume.centre[0] + volume.radii[0],
                        volume.centre[1] + volume.radii[1],
                    ],
                    still(&volume.name),
                ),
            };
            let surface = m(volume.surface);
            Body {
                volume: volume.clone(),
                min: [m(min[0]), surface - BODY_DEPTH_METRES, m(min[1])],
                max: [m(max[0]), surface, m(max[1])],
                water,
            }
        })
        .collect()
}

/// The body the camera at `eye` (metres) is in or just above: the first whose footprint holds
/// it, as core's water modes take the first volume over a unit's feet; none with the eye in an
/// air pocket, which is breathable.
#[must_use]
pub fn body_at(bodies: &[Body], eye: [f32; 3]) -> Option<&Body> {
    body_at_counted(bodies, eye, &mut LookupWork::default())
}

/// [`body_at`]'s work, counted for `.performance/contract.json`'s `water-body-lookup`: it
/// runs once a frame, over every body and air pocket at most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookupWork {
    /// Air pockets the eye was tested against.
    pub pockets_tested: usize,
    /// Bodies whose footprint the eye was tested against.
    pub bodies_tested: usize,
}

/// [`body_at`], adding its work to `work`.
pub fn body_at_counted<'a>(
    bodies: &'a [Body],
    eye: [f32; 3],
    work: &mut LookupWork,
) -> Option<&'a Body> {
    let units = eye.map(|v| (v * mmorpg_core::UNITS_PER_METRE as f32).round() as i32);
    for pocket in bodies.iter().flat_map(|body| &body.volume.air_pockets) {
        work.pockets_tested += 1;
        if pocket.contains(units) {
            return None;
        }
    }
    bodies.iter().find(|body| {
        work.bodies_tested += 1;
        body.volume.contains(units[0], units[2])
            && units[1] <= body.volume.surface + ABOVE_SURFACE_UNITS
    })
}

/// Clear woodland streams (#1342): shallow gravel shows almost untinted, a faint green-amber
/// body only where the channel deepens; short, restrained ripples carried by the current.
#[must_use]
pub const fn stream(current_metres_per_second: f32) -> Water {
    Water {
        absorption: [0.62, 0.24, 0.3],
        scattering: [0.006, 0.011, 0.007],
        flow: [current_metres_per_second, 0.],
        along_uv: true,
        ripple_scale: 0.65,
        ripple_strength: 0.07,
        ripple_drift: 0.06,
        perceptual_roughness: 0.08,
        refraction: 0.025,
        fallback_depth: 0.6,
        // Water v2 (render-engine#229, #1530): small wavelets on the current, a broken line of
        // foam where the gravel shallows meet the banks and stones, and restrained caustics so
        // the gravel stays readable.
        waves: 0.03,
        wave_length: 0.25,
        foam: 0.45,
        foam_depth: 0.04,
        foam_width: 0.3,
        caustics: 0.18,
        caustic_scale: 0.3,
        // Local currents and foam masks from the drawn course (#1530): [`stream_inputs`].
        vertex_inputs: true,
    }
}

/// Stillwater Lake and Greyhaven's other open lakes: clear margins over the shelf, a dark,
/// reflective body over the deep bed; no current, only a light wind ripple.
pub const LAKE: Water = Water {
    absorption: [0.48, 0.17, 0.14],
    scattering: [0.003, 0.009, 0.011],
    flow: [0.04, 0.025],
    along_uv: false,
    ripple_scale: 1.4,
    ripple_strength: 0.025,
    ripple_drift: 0.05,
    perceptual_roughness: 0.05,
    refraction: 0.02,
    fallback_depth: 4.,
    // Glassy (#1530): barely any waves, a thin broken waterline, faint caustics on the shelf.
    waves: 0.004,
    wave_length: 0.5,
    foam: 0.25,
    foam_depth: 0.025,
    foam_width: 0.2,
    caustics: 0.12,
    caustic_scale: 0.45,
    vertex_inputs: false,
};

/// The open sea of a zone's horizon (#2102): a cold, deep firth, darker and greener than the
/// lakes, with long wind ripples; seen only from afar, so no caustics.
pub const SEA: Water = Water {
    absorption: [0.42, 0.12, 0.1],
    scattering: [0.002, 0.007, 0.008],
    flow: [0.06, 0.03],
    along_uv: false,
    ripple_scale: 9.,
    ripple_strength: 0.045,
    ripple_drift: 0.12,
    perceptual_roughness: 0.08,
    refraction: 0.,
    fallback_depth: 30.,
    waves: 0.02,
    wave_length: 4.,
    foam: 0.3,
    foam_depth: 0.3,
    foam_width: 1.5,
    caustics: 0.,
    caustic_scale: 1.,
    vertex_inputs: false,
};

/// The wetlands' pools (#426): still, peat-stained water that browns quickly with depth.
pub const POOL: Water = Water {
    absorption: [0.75, 0.95, 1.3],
    scattering: [0.012, 0.01, 0.005],
    flow: [0.02, 0.015],
    along_uv: false,
    ripple_scale: 1.,
    ripple_strength: 0.02,
    ripple_drift: 0.03,
    perceptual_roughness: 0.07,
    refraction: 0.015,
    fallback_depth: 1.5,
    // Peat-dark and still: no waves, foam or caustics.
    waves: 0.,
    wave_length: 0.3,
    foam: 0.,
    foam_depth: 0.05,
    foam_width: 0.3,
    caustics: 0.,
    caustic_scale: 0.35,
    vertex_inputs: false,
};

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_greyhaven::greyhaven_vale;

    #[test]
    fn the_camera_takes_the_body_over_it_but_not_in_an_air_pocket() {
        let content = greyhaven_vale::content();
        let bodies = bodies(content.waters());
        assert_eq!(bodies.len(), content.waters().len());
        let lake = greyhaven_vale::stillwater_lake();
        let surface = lake.surface as f32 / 100.;
        let [x, z] = lake.centre.map(|v| v as f32 / 100.);
        let under = body_at(&bodies, [x, surface - 1.5, z]).expect("under Stillwater");
        assert_eq!(under.max[1], surface);
        assert_eq!(under.water, LAKE);
        assert!(
            body_at(&bodies, [x, surface + 10., z]).is_none(),
            "high above"
        );
        assert!(
            body_at(&bodies, [x + 40., surface - 1.5, z]).is_none(),
            "off its shore"
        );
        let pocket = greyhaven_vale::shrine::AIR_POCKET;
        let inside =
            std::array::from_fn(|axis| (pocket.min[axis] + pocket.max[axis]) as f32 / 200.);
        assert!(body_at(&bodies, inside).is_none(), "breathable");
        // Every channel is drawn as a stream that reads its vertex inputs.
        for (body, volume) in bodies.iter().zip(content.waters()) {
            assert_eq!(body.water.vertex_inputs, volume.channel.is_some());
        }
    }

    #[test]
    fn streams_run_fast_over_riffles_and_slack_at_their_banks_and_mouths() {
        let [riffle, riffle_foam] = stream_inputs(0., 0.1, 1.);
        let [pool, pool_foam] = stream_inputs(0., 1., 1.);
        let [bank, bank_foam] = stream_inputs(1., 0.1, 1.);
        let [mouth, _] = stream_inputs(0., 0.1, 0.);
        assert!(riffle > 1. && pool < 1. && bank < riffle && mouth < riffle);
        assert!(bank_foam == 1. && riffle_foam > pool_foam && pool_foam > 0.);
    }
}
