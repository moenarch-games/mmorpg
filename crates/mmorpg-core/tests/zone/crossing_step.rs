//! The `crossing-step` work bounds (#1019, `.performance/contract.json`): the crossing step visits
//! each content crossing once and each raider of a crossing under way once, so its
//! work follows the crossings and never the idle population.
#[path = "../support/crossing_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn crossing_work_follows_the_crossings_and_not_the_idle_population() {
    mmorpg_greyhaven::install();
    for &(crossings, idle) in &SCALE_POINTS {
        let run = measure(crossings, idle).unwrap();
        assert_eq!(run.rolling, crossings, "{crossings}/{idle}: {run:?}");
        assert_eq!(
            run.crossings_visited, crossings,
            "{crossings}/{idle}: {run:?}"
        );
        // Three raiders a crossing, each visited once.
        assert_eq!(
            run.raiders_visited,
            3 * crossings,
            "{crossings}/{idle}: {run:?}"
        );
    }
}
