//! The `fine-ground-reads` workload (#1625, `.performance/contract.json`): a terrain with fine
//! patches near water, and one body's ground reads (its height and its low read over its
//! footprint) at every half metre of it.
// The example reads `sample`, the test `measure`.
#![allow(dead_code)]
use sim_foundation::{Terrain, TerrainPatch};

/// The contract's scale points: fine patches in the terrain.
pub const SCALE_POINTS: [usize; 3] = [1, 16, 64];

/// A body's footprint reach in units: the largest half width plus one, as the zone reads it.
const REACH: i32 = 31;

/// The work of the most expensive read.
#[derive(Debug, Default)]
pub struct Run {
    pub reads: usize,
    pub largest_patch_tests: usize,
    pub largest_fine_samples: usize,
}

/// `patches` fine patches of 3 × 3 cells at 1 m, two cells apart, each with a channel cut
/// through it, on a flat 4 m grid just large enough to hold them.
pub fn terrain(patches: usize) -> Terrain {
    let across = (1..).find(|side| side * side >= patches).unwrap_or(1);
    let cells = 5 * across + 2;
    let samples = cells + 1;
    let sub = 4;
    let size = 3 * sub + 1;
    let offsets: Vec<i32> = (0..size)
        .flat_map(|j| {
            (0..size).map(move |i| match (j, i) {
                (1..=11, 5..=7) => -60,
                (1..=11, 4 | 8) => -30,
                _ => 0,
            })
        })
        .collect();
    Terrain {
        origin: [0, 0],
        step: 400,
        columns: u16::try_from(samples).unwrap(),
        rows: u16::try_from(samples).unwrap(),
        heights: vec![100; samples * samples],
        patches: (0..patches)
            .map(|index| TerrainPatch {
                cell: [index % across, index / across].map(|at| u16::try_from(2 + 5 * at).unwrap()),
                cells: [3, 3],
                subdivision: 4,
                offsets: offsets.clone(),
            })
            .collect(),
    }
}

/// Reads the ground at every half metre of a terrain with `patches` patches.
pub fn measure(patches: usize) -> Run {
    let terrain = terrain(patches);
    terrain.validate().expect("the workload's terrain is valid");
    let extent = (i32::from(terrain.columns) - 1) * terrain.step;
    let mut run = Run::default();
    for z in (0..=extent).step_by(50) {
        for x in (0..=extent).step_by(50) {
            let work = terrain.read_work(x, z, REACH);
            run.reads += 1;
            run.largest_patch_tests = run.largest_patch_tests.max(work.patch_tests);
            run.largest_fine_samples = run.largest_fine_samples.max(work.fine_samples);
        }
    }
    run
}

/// One scale point's sample in `coding-tooling/work-evidence/v1` form.
pub fn sample(patches: usize) -> String {
    let run = measure(patches);
    format!(
        "{{\"dimensions\":{{\"patches\":{patches}}},\"metrics\":{{\"largest_read_patch_tests\":{},\"largest_read_fine_samples\":{}}}}}",
        run.largest_patch_tests, run.largest_fine_samples
    )
}
