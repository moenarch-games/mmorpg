//! The load graph (#1810, ADR 0024): one plan of everything a client loads, prepares and warms
//! on the way into the world (files, decoded entries, uploads, materials, pipelines, scene
//! parts, areas and derived work), each node at its tier (`T0` picker to `T4` rest), and a
//! tracker of what each client's loaders did with it. Shared by the WebGL2, WebGPU and native
//! clients; observing only, it changes nothing about what loads when.

mod greyhaven;
mod plan;
mod tracker;

pub use greyhaven::{region_models, AreaArt, Client, ZoneArt, STREAM_RADIUS_UNITS};
pub use plan::{Closures, LoadPlan, Node, NodeKind, PartSpec, PlanBuilder, Tier};
pub use tracker::{
    Blocker, FirstFrame, LoadTracker, NodeState, Phase, Span, Summary, TierTotals, Track,
    TrackerWork, EVENT_CAPACITY, LIST_LIMIT,
};

/// The closures of a bundle's download index (`asset-downloads-v1`): each entry's glTF stem
/// (`<key>.<variant>`) with the site paths of its files and textures under `directory`.
#[must_use]
pub fn index_closures(directory: &str, index: &serde_json::Value) -> Closures {
    index["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let key = entry["key"].as_str()?;
            let variant = entry["variant"].as_str().unwrap_or("default");
            let files = ["files", "textures"]
                .iter()
                .flat_map(|list| entry[*list].as_array().into_iter().flatten())
                .filter_map(serde_json::Value::as_str)
                .map(|name| format!("{directory}/{name}"))
                .collect();
            Some((format!("{key}.{variant}"), files))
        })
        .collect()
}
