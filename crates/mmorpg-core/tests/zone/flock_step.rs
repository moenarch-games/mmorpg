//! The `flock-step` work bounds (#1019, `.performance/contract.json`): the flock step visits each
//! content stray once, tests at most five ways for each one a player drives (one on open ground)
//! and visits each prowler of a running watch once, so its work follows the strays and never the
//! idle population.
#[path = "../support/flock_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn flock_work_follows_the_strays_and_not_the_idle_population() {
    mmorpg_greyhaven::install();
    for &(strays, idle) in &SCALE_POINTS {
        let run = measure(strays, idle).unwrap();
        assert_eq!(run.driven, strays, "{strays}/{idle}: {run:?}");
        assert_eq!(run.strays_visited, strays, "{strays}/{idle}: {run:?}");
        // Open ground: the first way tried is clear for every driven stray.
        assert_eq!(run.stray_ways_tested, strays, "{strays}/{idle}: {run:?}");
        assert_eq!(run.prowlers_visited, 2, "{strays}/{idle}: {run:?}");
    }
}
