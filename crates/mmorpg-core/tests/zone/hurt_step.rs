//! The `hurt-test` work bounds (#1539, `.performance/contract.json`): every attack's resolution
//! places only the bodies near enough for it to reach and tests their few volumes, so the work
//! follows the fights and never the sleeping creatures or the fights elsewhere.
#[path = "../support/hurt_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn hurt_work_follows_the_fights_and_not_the_sleepers() {
    for (pairs, idle) in SCALE_POINTS {
        let run = measure(pairs, idle).unwrap();
        assert!(run.landed >= pairs, "{pairs}/{idle}: blows land: {run:?}");
        // A strike or a bite places its one fight's bodies, whatever else the interest cell holds.
        assert!(
            run.hurt_bodies_placed <= 2 * pairs,
            "{pairs}/{idle}: {run:?}"
        );
        assert!(
            run.hurt_volume_tests <= 16 * pairs,
            "{pairs}/{idle}: {run:?}"
        );
        assert!(
            run.hurt_distance_evaluations <= 96 * pairs,
            "{pairs}/{idle}: {run:?}"
        );
        // Each struck wolf flinches (#1627); the sleepers never react.
        assert!(
            (1..=pairs).contains(&run.reactions_advanced),
            "{pairs}/{idle}: {run:?}"
        );
    }
}
