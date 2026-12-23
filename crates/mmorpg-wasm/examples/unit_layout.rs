//! Deterministic work samples of the browser's unit frame layout (#1057) and snapshot
//! interpolation (#1058) and of a projected fresh fight's bodies (#1945), printed as the
//! `unit-frame`, `client-interpolate` and `projected-fight-frame` operations of
//! `coding-tooling/work-evidence/v1` for `.performance/contract.json` (`scripts/operation-work.py`
//! merges them with `presentation_work`'s). Nothing here is timed.
#[path = "../tests/support/unit_layout.rs"]
mod unit_layout;

fn main() {
    let samples: Vec<_> = [8, 16, 32, 64]
        .into_iter()
        .map(|characters| {
            let run = unit_layout::crowd(characters, 64);
            format!(
                "{{\"dimensions\":{{\"characters\":{characters}}},\"metrics\":{{\"layout_entity_lookups\":{},\"layout_bytes\":{},\"warm_frame_allocations\":{}}}}}",
                run.layout_entity_lookups, run.layout_bytes, run.warm_frame_allocations,
            )
        })
        .collect();
    // The viewer and up to 63 others: a full projection at the largest point.
    let interpolated: Vec<_> = [8, 16, 32, 63]
        .into_iter()
        .map(|others| {
            let run = unit_layout::interpolation(others, 64);
            format!(
                "{{\"dimensions\":{{\"entities\":{}}},\"metrics\":{{\"samples_visited\":{},\"warm_frame_allocations\":{},\"step_tracks\":{}}}}}",
                run.units, run.samples_visited, run.warm_frame_allocations, run.step_tracks,
            )
        })
        .collect();
    let fights: Vec<_> = [1, 8, 32]
        .into_iter()
        .map(|fighters| {
            let run = unit_layout::projected_fight(fighters);
            format!(
                "{{\"dimensions\":{{\"fighters\":{fighters}}},\"metrics\":{{\"skeletons_rebuilt\":{},\"swept_lines\":{},\"warm_frame_allocations\":{}}}}}",
                run.skeletons, run.swept_lines, run.warm_frame_allocations,
            )
        })
        .collect();
    println!(
        "{{\"operations\":[{{\"id\":\"unit-frame\",\"samples\":[{}]}},{{\"id\":\"client-interpolate\",\"samples\":[{}]}},{{\"id\":\"projected-fight-frame\",\"samples\":[{}]}}]}}",
        samples.join(","),
        interpolated.join(","),
        fights.join(","),
    );
}
