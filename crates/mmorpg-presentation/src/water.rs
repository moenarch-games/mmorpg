//! Greyhaven's water surfaces drawn with the renderer's own water material (#1342,
//! render-engine `WaterMaterial`): the opaque bed, banks and stones show through by depth,
//! deeper water darkens and reflects, and ripples move with the current. Both clients lower a
//! [`Water`] preset to that material unchanged; presentation only, the authoritative water
//! volumes and currents are core's.

/// A water surface's material (render-engine `WaterMaterial` / three-lighting
/// `WaterParameters`). Colours are linear RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    /// Beer–Lambert absorption per metre of water the light crosses.
    pub absorption: [f32; 3],
    /// The water body's diffuse albedo: the tint deep water tends to.
    pub scattering: [f32; 3],
    /// The current in metres per second: along the mesh's UVs (authored in metres, u
    /// downstream) when [`Water::along_uv`], else in world x/z.
    pub flow: [f32; 2],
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
};
