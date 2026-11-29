//! The `smoke-step` work bounds (#949, `.performance/contract.json`): the smoke step visits each
//! standing cloud once and the creature decisions look up each engaged creature's threat table
//! against them once, so the work follows the clouds and never the sleeping creatures.
#[path = "../support/smoke_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn smoke_work_follows_the_clouds_and_not_the_sleepers() {
    for (clouds, idle) in SCALE_POINTS {
        let run = measure(clouds, idle).unwrap();
        assert_eq!(run.engaged, clouds, "{clouds}/{idle}: {run:?}");
        assert_eq!(run.smoke_clouds_visited, clouds, "{clouds}/{idle}: {run:?}");
        assert_eq!(
            run.smoke_entries_checked, clouds,
            "{clouds}/{idle}: {run:?}"
        );
    }
}
