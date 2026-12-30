//! The `supply-step` work bounds (#1019, `.performance/contract.json`): the supply step visits each
//! content patrol once and each member of a run under way or at rest once, so its work follows
//! the patrols and never the idle population.
#[path = "../support/supply_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn supply_work_follows_the_patrols_and_not_the_idle_population() {
    mmorpg_greyhaven::install();
    for &(patrols, idle) in &SCALE_POINTS {
        let run = measure(patrols, idle).unwrap();
        assert_eq!(run.marching, patrols, "{patrols}/{idle}: {run:?}");
        assert_eq!(run.patrols_visited, patrols, "{patrols}/{idle}: {run:?}");
        // Three members a patrol, each visited once.
        assert_eq!(
            run.members_visited,
            3 * patrols,
            "{patrols}/{idle}: {run:?}"
        );
    }
}
