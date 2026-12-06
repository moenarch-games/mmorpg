//! The `posture-settle` work bounds (#1605, `.performance/contract.json`): a body that keeps its
//! height casts nothing, one held low under a ceiling casts once a tick to see whether it may
//! stand.
#[path = "support/posture_settle.rs"]
mod posture_settle;

use posture_settle::{SCALE_POINTS, measure};

#[test]
fn only_bodies_held_low_cast_once_a_tick() {
    for (units, ticks) in SCALE_POINTS {
        let run = measure(units, ticks).unwrap();
        assert_eq!(
            run.held, units,
            "{units}/{ticks}: every slab holds its body low"
        );
        assert_eq!(run.tick_casts, units as u64, "{units}/{ticks}: {run:?}");
    }
}
