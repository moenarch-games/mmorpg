//! The browser's load graph (#1810, ADR 0024): the shared plan and tracker
//! (`mmorpg_presentation::load_graph`) for the WebGL2 and WebGPU paths, and each area's art
//! pieces, which `RegionArt` loads by.

use mmorpg_presentation::load_graph::{
    AreaGround, Client, Closures, LoadTracker, NodeState, Phase, ZoneArt, region_models,
};
use wasm_bindgen::prelude::*;

use crate::scenery;

/// The presented zone's art by area, derived once per zone from its built scenery.
fn zone_art() -> &'static ZoneArt {
    static ART: scenery::PerZone<ZoneArt> = scenery::PerZone::new();
    ART.get(|_| {
        // The unit models by area as `regionModels` lists them.
        let regions = region_models(
            &mmorpg_greyhaven::greyhaven_vale::content(),
            mmorpg_greyhaven::greyhaven_vale::areas(),
        );
        let mut art = ZoneArt::new(regions, scenery::hosted_areas(), scenery::hosted_scenery());
        // Where each placed kit stands, as the page's kits place it (#1811): its tier.
        let kits: Vec<(String, Vec<[f32; 16]>)> = art
            .placed_kits()
            .iter()
            .filter_map(|kit| {
                let (_, placements) = crate::placed_kit(kit).ok()?;
                Some((
                    kit.clone(),
                    placements.iter().map(|placement| placement.model).collect(),
                ))
            })
            .collect();
        // Near the areas' rectangles on the page, not their larger traced outlines, which would
        // hold Enter World for kits far from where the area is played (#1972).
        let grounds: Vec<AreaGround> = scenery::area_exports(scenery::hosted_areas())
            .iter()
            .map(|area| AreaGround {
                id: area.id,
                min_xz: area.min_xz,
                max_xz: area.max_xz,
            })
            .collect();
        art.place_kits(
            &grounds,
            kits.iter()
                .map(|(kit, models)| (kit.as_str(), models.as_slice())),
        );
        art
    })
}

/// Each area's art pieces in load order, as JSON `{"pieces": {"<area>": [...]}, "all": [...],
/// "innArea": id}`:
/// the Ranger figure, the area's creature models and residents, then the inn, Outpost kit,
/// settlement props and ambient animals standing in it (#240). Builds the presented scenery
/// when it was not built yet.
#[wasm_bindgen(js_name = areaPieces)]
#[must_use]
pub fn area_pieces() -> String {
    let art = zone_art();
    let pieces: serde_json::Map<String, serde_json::Value> = art
        .areas
        .iter()
        .map(|area| (area.id.to_string(), serde_json::json!(area.pieces)))
        .collect();
    serde_json::json!({ "pieces": pieces, "all": art.all_pieces, "innArea": art.inn_area })
        .to_string()
}

/// One page's load graph: its plan for the selected character and spawn area, and what the
/// page's loaders reported. Observing only.
#[wasm_bindgen]
pub struct LoadGraph {
    client: Client,
    /// The zone's art once the scenery was built ([`LoadGraph::attach_zone`]); until then the
    /// plan lists the picker, derived work and the static world only.
    zone: Option<&'static ZoneArt>,
    viewer: Vec<String>,
    spawn: Option<u32>,
    closures: Closures,
    tracker: LoadTracker,
}

#[wasm_bindgen]
impl LoadGraph {
    /// A graph for `client` (`webgl2` or `webgpu`) with no selection yet.
    ///
    /// # Errors
    ///
    /// For an unknown client.
    #[wasm_bindgen(constructor)]
    pub fn new(client: &str) -> Result<LoadGraph, JsError> {
        let client = Client::of_name(client)
            .ok_or_else(|| JsError::new(&format!("unknown load graph client {client}")))?;
        let empty = ZoneArt::default();
        Ok(Self {
            client,
            zone: None,
            viewer: Vec::new(),
            spawn: None,
            closures: Closures::new(),
            tracker: LoadTracker::new(
                client.name(),
                empty.plan(client, &[], None, Closures::new()),
            ),
        })
    }

    fn replan(&mut self) {
        let empty = ZoneArt::default();
        let art = self.zone.unwrap_or(&empty);
        let plan = art.plan(self.client, &self.viewer, self.spawn, self.closures.clone());
        self.tracker.replan(plan);
    }

    /// Plans the presented zone's areas too, once its scenery was built.
    #[wasm_bindgen(js_name = attachZone)]
    pub fn attach_zone(&mut self) {
        self.zone = Some(zone_art());
        self.replan();
    }

    /// The selected character's figure and worn entries (`<key>.<variant>`) and its spawn
    /// area; replans when either changed.
    pub fn select(&mut self, viewer: Vec<String>, spawn: Option<u32>) {
        if viewer != self.viewer || spawn != self.spawn {
            self.viewer = viewer;
            self.spawn = spawn;
            self.replan();
        }
    }

    /// The closures of a bundle's download index (`index` as JSON) under the site directory
    /// `directory`; replans.
    ///
    /// # Errors
    ///
    /// When `index` is not JSON.
    #[wasm_bindgen(js_name = addClosures)]
    pub fn add_closures(&mut self, directory: &str, index: &str) -> Result<(), JsError> {
        let index: serde_json::Value =
            serde_json::from_str(index).map_err(|error| JsError::new(&error.to_string()))?;
        self.closures
            .extend(mmorpg_presentation::load_graph::index_closures(
                directory, &index,
            ));
        self.replan();
        Ok(())
    }

    /// Enters phase `phase` (`title`, `picker`, `creator`, `entering`, `world`) at `at_ms`.
    pub fn phase(&mut self, phase: &str, at_ms: f64) {
        if let Some(phase) = Phase::of_name(phase) {
            self.tracker.set_phase(phase, at_ms);
        }
    }

    /// Node `id` reached `state` at `at_ms` with `bytes` more fetched for it.
    pub fn report(&mut self, id: &str, state: &str, at_ms: f64, bytes: f64) {
        if let Some(state) = NodeState::of_name(state) {
            // Whole bytes, from a JavaScript number.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let bytes = bytes.max(0.) as u64;
            self.tracker.report(id, state, at_ms, bytes);
        }
    }

    /// The first world frame was drawn at `at_ms`.
    #[wasm_bindgen(js_name = firstWorldFrame)]
    pub fn first_world_frame(&mut self, at_ms: f64) {
        self.tracker.first_world_frame(at_ms);
    }

    /// The overlay's summary as JSON.
    #[must_use]
    pub fn summary(&mut self) -> String {
        serde_json::to_string(&self.tracker.summary()).unwrap_or_default()
    }

    /// The whole graph with every node and state change as JSON (`loadingReport().loadGraph`).
    #[wasm_bindgen(js_name = reportJson)]
    #[must_use]
    pub fn report_json(&mut self) -> String {
        self.tracker.report_json().to_string()
    }
}

/// The placed kits of area `spawn`'s surroundings, which Enter World waits for with the rest of
/// the entry tier (#1811, `ZoneArt::entry_kits`), and which the page requests for it (#1972).
#[wasm_bindgen(js_name = entryKits)]
#[must_use]
pub fn entry_kits(spawn: u32) -> Vec<String> {
    zone_art()
        .entry_kits(spawn)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// The clients' load budgets (#1811, `LOAD_BUDGETS`) as JSON.
#[wasm_bindgen(js_name = loadBudgets)]
#[must_use]
pub fn load_budgets() -> String {
    serde_json::to_string(&mmorpg_presentation::load_graph::LOAD_BUDGETS).unwrap_or_default()
}
