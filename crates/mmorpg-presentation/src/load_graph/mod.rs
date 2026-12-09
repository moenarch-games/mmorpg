//! The load graph (#1810, ADR 0024): one plan of everything a client loads, prepares and warms
//! on the way into the world (files, decoded entries, uploads, materials, pipelines, scene
//! parts, areas and derived work), each node at its tier (`T0` picker to `T4` rest), and a
//! tracker of what each client's loaders did with it. Shared by the WebGL2, WebGPU and native
//! clients; observing only, it changes nothing about what loads when.

mod greyhaven;
mod plan;
mod tracker;

pub use greyhaven::{AreaArt, Client, STREAM_RADIUS_UNITS, ZoneArt, region_models};
pub use plan::{Closures, LoadPlan, Node, NodeKind, PartSpec, PlanBuilder, Tier};
pub use tracker::{
    Blocker, EVENT_CAPACITY, FirstFrame, LIST_LIMIT, LoadTracker, NodeState, Phase, Span, Summary,
    TierTotals, Track, TrackerWork,
};

/// The closures of a bundle's download index (`asset-downloads-v1`): each entry's glTF stem
/// (`<key>.<variant>`) with the site paths of its files, textures and clip library under
/// `directory`, and the release's base (`<release>.base`: the index itself and its clip
/// families), which a figure reads before any entry.
#[must_use]
pub fn index_closures(directory: &str, index: &serde_json::Value) -> Closures {
    let path = |name: &str| format!("{directory}/{name}");
    let mut closures: Closures = index["entries"]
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
                .chain(entry["clips"].as_str())
                .map(path)
                .collect();
            Some((format!("{key}.{variant}"), files))
        })
        .collect();
    let release = directory.rsplit('/').next().unwrap_or(directory);
    let base = std::iter::once(format!("{}.index.json", release.replace('.', "-")))
        .chain(
            index["clips"]["families"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|family| family["file"].as_str().map(str::to_owned)),
        )
        .map(|name| path(&name))
        .collect();
    closures.insert(format!("{release}.base"), base);
    closures
}
