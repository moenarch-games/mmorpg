//! The `grounded-reads` work bounds (#1148, #1869, `.performance/contract.json`): a steady tick
//! answers every grounded read from the moves' own support tests, and a tick whose platform rose
//! after the moves casts once per unit beside the platform, however many stand elsewhere.
#[path = "support/grounded_reads.rs"]
mod grounded_reads;

use grounded_reads::{BESIDE, SCALE_POINTS, measure};

#[test]
fn steady_ticks_cast_nothing_and_a_platform_casts_only_for_the_units_beside_it() {
    for (units, ticks) in SCALE_POINTS {
        let run = measure(units, ticks).unwrap();
        assert_eq!(run.steady_tick_casts, 0, "{units}/{ticks}: {run:?}");
        assert_eq!(run.steady_platform_casts, 0, "{units}/{ticks}: {run:?}");
        // The units out of the platform's reach keep their answers and are never asked
        // whether they ride it (#1869).
        assert_eq!(
            run.geometry_change_casts, BESIDE as u64,
            "{units}/{ticks}: {run:?}"
        );
        assert_eq!(
            run.platform_support_casts, BESIDE,
            "{units}/{ticks}: {run:?}"
        );
        assert_eq!(
            run.grounded,
            units + BESIDE,
            "{units}/{ticks}: every unit stands"
        );
        // Every read but the change tick's casts came from the cache.
        let reads = (units + BESIDE) as u64 * (ticks as u64 + 2);
        assert_eq!(
            run.cached_reads + run.geometry_change_casts,
            reads,
            "{units}/{ticks}: {run:?}"
        );
    }
}
