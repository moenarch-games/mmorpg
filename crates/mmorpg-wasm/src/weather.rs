//! The presented zone's weather (#1306, `mmorpg_presentation::weather`) for the WebGL 2 page:
//! the page keeps one frame's weather as [`weather_at`]'s numbers, lights the scene with them
//! ([`crate::shared_presentation::scene_light`]) and runs [`WeatherFall`]'s emitters on
//! three-lighting's CPU port of render-engine's. The native and WebGPU world read the same
//! timetable, so everyone in the zone stands in the same rain.

use mmorpg_presentation::{
    foliage,
    weather::{Climate, Fall, Kit, Order, Scene, Weather, dome_mesh},
};
use serde_json::json;
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

fn climate() -> Option<&'static Climate> {
    Climate::of_zone(crate::scenery::presented_zone())
}

/// The weather of [`weather_at`]'s numbers.
pub(crate) fn unpacked(packed: &[f32]) -> Weather {
    climate().map_or(Weather::CLEAR, |climate| climate.unpacked(packed))
}

/// The weather at zone `tick` and the lightning at `seconds` on the presentation clock, as the
/// numbers the other calls take; none under a clear sky. A `review` name (`rain.heavy`,
/// `clear`) replaces the zone's own weather; an unknown one does not.
#[wasm_bindgen(js_name = weatherAt)]
#[must_use]
#[allow(clippy::needless_pass_by_value)] // `wasm-bindgen` passes an optional string by value.
pub fn weather_at(tick: u64, seconds: f64, animate: bool, review: Option<String>) -> Vec<f32> {
    let Some(climate) = climate() else {
        return Vec::new();
    };
    review
        .and_then(|name| climate.named(&name))
        .unwrap_or_else(|| climate.at(tick, animate))
        .lit_at(seconds, animate)
        .packed()
}

/// The closed sky's unit dome round the camera: three numbers a corner.
#[wasm_bindgen(js_name = weatherDomeCorners)]
#[must_use]
pub fn dome_corners() -> Vec<f32> {
    dome_mesh().0.into_flattened()
}

/// The triangles over [`dome_corners`].
#[wasm_bindgen(js_name = weatherDomeTriangles)]
#[must_use]
pub fn dome_triangles() -> Vec<u32> {
    dome_mesh().1
}

/// What falls round one camera, from the weather kit's descriptor.
#[wasm_bindgen]
pub struct WeatherFall {
    kit: Kit,
    fall: Fall,
}

#[wasm_bindgen]
impl WeatherFall {
    /// # Errors
    ///
    /// For a descriptor this build does not know.
    #[wasm_bindgen(constructor)]
    pub fn new(descriptor: &str) -> Result<Self, JsError> {
        Ok(Self {
            kit: Kit::from_json(descriptor).map_err(|error| JsError::new(&error))?,
            fall: Fall::default(),
        })
    }

    /// One frame of `weather` ([`weather_at`]) at zone-clock `hour` for a camera at `eye` that
    /// looks at `target` (metres), `interior` (0 to 1) indoors: what the page does with its
    /// emitters, as JSON `[{"kind": "set", "layer", "emitter"}, {"kind": "place", "layer",
    /// "model"}, {"kind": "burst", "layer", "count", "model"}, {"kind": "remove", "layer"}]`, the
    /// emitter as `emitter_json` describes it. `undefined` when there is nothing to do.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        weather: &[f32],
        hour: f32,
        eye: &[f32],
        target: &[f32],
        interior: f32,
        seconds: f64,
    ) -> Option<String> {
        let weather = unpacked(weather);
        if weather.is_clear() && self.fall.is_idle() {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        let ground =
            |x: f32, z: f32| crate::static_scene::surface_y(f64::from(x), f64::from(z)) as f32;
        let orders = self.fall.frame(
            &self.kit,
            &weather,
            &Scene {
                eye: eye.try_into().ok()?,
                target: target.try_into().ok()?,
                interior,
                wind: weather.wind(foliage::wind_at(hour)),
                seconds,
                ground: &ground,
            },
        );
        if orders.is_empty() {
            return None;
        }
        let orders: Vec<_> = orders
            .iter()
            .map(|order| match order {
                Order::Set { layer, emitter } => {
                    json!({ "kind": "set", "layer": layer, "emitter": crate::emitter_json(emitter) })
                }
                Order::Place { layer, model } => {
                    json!({ "kind": "place", "layer": layer, "model": model })
                }
                Order::Burst {
                    layer,
                    count,
                    model,
                } => json!({ "kind": "burst", "layer": layer, "count": count, "model": model }),
                Order::Remove { layer } => json!({ "kind": "remove", "layer": layer }),
            })
            .collect();
        serde_json::to_string(&orders).ok()
    }

    /// Forgets every emitter: the page removed them itself.
    pub fn clear(&mut self) {
        self.fall.clear();
    }
}
