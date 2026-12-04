//! The `cradle-reads` work bounds (#1526, `.performance/contract.json`): a standing body is
//! never asked, a falling one costs one cast and a cradled one two.
#[path = "support/cradle_reads.rs"]
mod cradle_reads;

use cradle_reads::{SCALE_POINTS, measure};

#[test]
fn falling_bodies_cast_once_and_cradled_ones_twice() {
    for (units, ticks) in SCALE_POINTS {
        let run = measure(units, ticks).unwrap();
        let units_u64 = units as u64;
        assert_eq!(
            run.cradled, units,
            "{units}/{ticks}: every V holds its body"
        );
        assert_eq!(run.tick_reads, 2 * units_u64, "{units}/{ticks}: {run:?}");
        assert_eq!(run.tick_casts, 3 * units_u64, "{units}/{ticks}: {run:?}");
    }
}
