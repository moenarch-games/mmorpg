//! The page's entry to `mmorpg_client::graphics::browser` (#1291): Greyhaven's frame-time views
//! through render-engine on WebGPU. Evidence for a decision, not a client.
#![cfg(target_arch = "wasm32")]

use mmorpg_client::graphics::browser::{GreyhavenProfile, ViewTiming};
use serde_json::json;
use wasm_bindgen::prelude::*;

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

/// Greyhaven, its renderer and an offscreen target of the given size.
#[wasm_bindgen]
pub struct Spike {
    profile: GreyhavenProfile,
}

#[wasm_bindgen]
impl Spike {
    /// Builds the zone, the scenery and the renderer; the first frames of a view upload it.
    pub async fn start(width: u32, height: u32) -> Result<Spike, JsValue> {
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&JsValue::from_str(&info.to_string()));
        }));
        let profile = GreyhavenProfile::new([width, height])
            .await
            .map_err(js_error)?;
        Ok(Spike { profile })
    }

    pub fn adapter(&self) -> String {
        self.profile.adapter()
    }

    pub fn views(&self) -> Vec<String> {
        self.profile
            .views()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// Times `frames` frames of `view`; resolves to JSON (milliseconds).
    pub async fn time(&mut self, view: String, frames: usize) -> Result<String, JsValue> {
        let t: ViewTiming = self.profile.time(&view, frames).await.map_err(js_error)?;
        Ok(json!({
            "view": t.view,
            "frames": t.frames,
            "firstMs": t.first_ms,
            "buildMs": { "p50": t.build_ms[0], "p95": t.build_ms[1] },
            "renderMs": { "p50": t.render_ms[0], "p95": t.render_ms[1] },
            "stagesMs": { "collect": t.stages_ms[0], "prepare": t.stages_ms[1], "encode": t.stages_ms[2], "submit": t.stages_ms[3] },
            "wallMs": t.wall_ms,
            "instances": t.instances,
            "draws": t.draws,
            "shadowDraws": t.shadow_draws,
            "triangles": t.triangles,
            "shadowTriangles": t.shadow_triangles,
        })
        .to_string())
    }

    /// One frame of `view` as RGBA8 pixels (sRGB), rows top to bottom, of the size given to
    /// [`Spike::start`].
    pub async fn capture(&mut self, view: String) -> Result<Vec<u8>, JsValue> {
        let (_, pixels) = self.profile.capture(&view).await.map_err(js_error)?;
        Ok(pixels)
    }
}
