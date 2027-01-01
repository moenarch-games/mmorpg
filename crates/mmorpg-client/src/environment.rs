//! Cosmetic Greyhaven lighting inputs: the hour the sun and moon follow, distance fog and the
//! content's point lights. The renderer (render-engine) turns them into its physical scene.
//! No simulation clock is read here; the hour comes from `mmorpg_presentation::clock` and the
//! curves from `mmorpg_presentation::lighting`.

use mmorpg_presentation::{lighting::Fog, weather::Weather};

#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    /// Hours since midnight on the zone's clock; render-engine's `DayCycle` places the sun
    /// and moon from it.
    pub hour: f32,
    /// A world has an atmospheric backdrop. The character stage clears to black.
    pub sky: bool,
    /// Projected-viewer cave adaptation (0 outdoors, 1 in the chamber).
    pub interior: f32,
    /// Blend of Greyhaven's local Outpost grade at the projected viewer.
    pub(crate) outpost: f32,
    /// How far the projected viewer stands inside a forest interior (the Wolfrun ruins), for
    /// its warmer, darker grade (`mmorpg_presentation::grading`, #1705).
    pub forest: f32,
    pub fog: Fog,
    /// The zone's weather (#1306), which the renderer lays over the hour's light, fog and wind;
    /// clear on a stage and in a zone without any.
    pub weather: Weather,
    /// Greyhaven's authored ground mist draws round the camera (#1713,
    /// `mmorpg_presentation::mist`); other scenes have none.
    pub(crate) mist: bool,
    /// The scenery's lights (campfires, lantern posts) at this frame's flicker.
    pub point_lights: Vec<PointLight>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointLight {
    /// Metres.
    pub position: [f32; 3],
    /// sRGB colour.
    pub color: [f32; 3],
    pub lumens: f32,
    pub range: f32,
}

impl Lighting {
    /// Lighting at `hour` without point lights.
    #[must_use]
    pub fn at(hour: f32) -> Self {
        Self::for_outpost(hour, 0.)
    }

    pub(crate) fn for_outpost(hour: f32, outpost: f32) -> Self {
        Self {
            hour,
            sky: true,
            interior: 0.,
            outpost,
            forest: 0.,
            fog: Fog::at(hour, outpost),
            weather: Weather::CLEAR,
            mist: false,
            point_lights: Vec::new(),
        }
    }

    pub(crate) fn set_hour(&mut self, hour: f32) {
        self.hour = hour;
        self.fog = Fog::at(hour, self.outpost);
    }
}
