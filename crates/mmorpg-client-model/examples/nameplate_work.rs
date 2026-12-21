//! Deterministic work of one frame's nameplate arrangement (#1651): a crowd of plates on a small
//! patch of screen, so every plate competes for room. Nothing is timed.

use mmorpg_client_model::nameplates::{Candidate, Emphasis, arrange};
use serde_json::json;

fn main() {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = [32_usize, 64, 128].map(|units| {
        // A tight crowd: plates every 30 px on a 6-wide grid, the nearest selected; beyond the
        // 24 loudest and nearest, more units add no work.
        let candidates: Vec<Candidate> = (0..units)
            .map(|index| Candidate {
                x: 600.0 + (index % 6) as f32 * 30.0,
                y: 400.0 + (index / 6) as f32 * 12.0,
                distance: 5.0 + index as f32 * 0.25,
                emphasis: if index == 0 {
                    Emphasis::Selected
                } else {
                    Emphasis::Notable
                },
                width: 96.0,
                height: 22.0,
            })
            .collect();
        let (placed, work) = arrange(&candidates, [1280.0, 720.0]);
        assert_eq!(placed.len(), work.placed);
        json!({
            "dimensions": {"units": units},
            "metrics": {
                "overlap_tests": work.overlap_tests,
                "plates_placed": work.placed
            }
        })
    });
    println!(
        "{}",
        json!({
            "operations": [{"id": "nameplate-arrange", "samples": samples}]
        })
    );
}
