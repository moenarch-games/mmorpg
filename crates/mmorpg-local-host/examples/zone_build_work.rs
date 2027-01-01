//! Deterministic work sample of the browser's local zone built in steps (#1919), printed as the
//! `operations` part of `coding-tooling/work-evidence/v1` for `.performance/contract.json`
//! (`scripts/operation-work.py` merges it with the others). Nothing here is timed.
//!
//! The page prepares the hosted content's collision in idle slices (`CollisionPrewarm`, 4,000
//! triangles a call), then joins its world fresh or from a checkpoint, building it 1,000 authored
//! colliders a call (`LocalWorldBuild`). Counted: the prewarm's calls and the shapes it prepared,
//! the build's calls before its finish and the shapes the build prepared itself.

use mmorpg_core::CollisionPrewarm;
use mmorpg_core::physics::shape_preparations;
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use mmorpg_local_host::host::{LocalWorldBuild, hosted_content};

/// The page's calls (`web/src/world/wasm-runtime.ts`, `web/src/world/local-world.ts`).
const PREWARM_TRIANGLES_PER_CALL: usize = 4_000;
const BUILD_COLLIDERS_PER_CALL: usize = 1_000;

/// Steps `build` to its finish; returns the calls it took and the shapes it prepared.
fn built(mut build: LocalWorldBuild) -> (usize, u64) {
    let before = shape_preparations();
    let mut calls = 1;
    while !build
        .step(BUILD_COLLIDERS_PER_CALL)
        .expect("the local world builds")
    {
        calls += 1;
    }
    build.finish().expect("the local world finishes");
    (calls, shape_preparations() - before)
}

fn main() {
    mmorpg_greyhaven::install();
    let content = hosted_content();
    let before = shape_preparations();
    let mut prewarm = CollisionPrewarm::default();
    let mut prewarm_calls = 1;
    while !prewarm
        .step(&content, PREWARM_TRIANGLES_PER_CALL)
        .expect("the hosted content prepares")
    {
        prewarm_calls += 1;
    }
    let prewarm_shapes = shape_preparations() - before;
    let fresh = LocalWorldBuild::fresh(TerrainZone::default(), 7).expect("a fresh local world");
    let (fresh_calls, fresh_shapes) = built(fresh);
    let checkpoint = LocalWorldBuild::fresh(TerrainZone::default(), 7)
        .and_then(LocalWorldBuild::finish)
        .and_then(|host| host.world_checkpoint())
        .expect("a world checkpoint");
    let restored = LocalWorldBuild::from_checkpoint(&checkpoint).expect("a checkpoint build");
    let (restored_calls, restored_shapes) = built(restored);
    // The `join` dimension: 1 fresh, 2 from a saved checkpoint (the contract's scale points are positive).
    let sample = |join: u8, calls: usize, shapes: u64| {
        format!(
            "{{\"dimensions\":{{\"join\":{join}}},\"metrics\":{{\"prewarm_calls\":{prewarm_calls},\"prewarm_shape_preparations\":{prewarm_shapes},\"build_calls\":{calls},\"join_shape_preparations\":{shapes}}}}}"
        )
    };
    println!(
        "{{\"operations\":[{{\"id\":\"local-zone-build\",\"samples\":[{},{}]}}]}}",
        sample(1, fresh_calls, fresh_shapes),
        sample(2, restored_calls, restored_shapes)
    );
}
