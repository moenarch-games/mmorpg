//! The `fine-ground-reads` work bounds (#1625, `.performance/contract.json`): a body's ground
//! reads test each patch at most twice and read at most one 2 × 2-cell block of fine samples.
#[path = "support/fine_ground_reads.rs"]
mod fine_ground_reads;

use fine_ground_reads::{SCALE_POINTS, measure};

#[test]
fn ground_reads_test_each_patch_at_most_twice_and_read_one_small_fine_block() {
    for patches in SCALE_POINTS {
        let run = measure(patches);
        assert!(run.reads > 1_000, "{patches}: {run:?}");
        assert!(run.largest_patch_tests <= 2 * patches, "{patches}: {run:?}");
        // Two cells a side at 1 m: 9 × 9 fine samples at most.
        assert_eq!(run.largest_fine_samples, 81, "{patches}: {run:?}");
    }
}
