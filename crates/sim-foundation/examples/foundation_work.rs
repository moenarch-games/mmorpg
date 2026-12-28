//! Deterministic work samples of the `grounded-reads` (#1148), `mover-pairs` (#1149) and
//! `fine-ground-reads` (#1625) operations in `.performance/contract.json`, printed as the
//! `operations` part of `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the
//! envelope. Counters only; nothing is timed.
#[path = "../tests/support/fine_ground_reads.rs"]
mod fine_ground_reads;
#[path = "../tests/support/grounded_reads.rs"]
mod grounded_reads;
#[path = "../tests/support/mover_pairs.rs"]
mod mover_pairs;

fn main() -> Result<(), sim_foundation::physics::PhysicsError> {
    let grounded = grounded_reads::SCALE_POINTS
        .iter()
        .map(|&(units, ticks)| grounded_reads::sample(units, ticks))
        .collect::<Result<Vec<_>, _>>()?;
    let pairs = mover_pairs::SCALE_POINTS
        .iter()
        .map(|&(walkers, sleepers)| mover_pairs::sample(walkers, sleepers))
        .collect::<Result<Vec<_>, _>>()?;
    let fine = fine_ground_reads::SCALE_POINTS.map(fine_ground_reads::sample);
    println!(
        "{{\"operations\":[{{\"id\":\"grounded-reads\",\"samples\":[{}]}},{{\"id\":\"mover-pairs\",\"samples\":[{}]}},{{\"id\":\"fine-ground-reads\",\"samples\":[{}]}}]}}",
        grounded.join(","),
        pairs.join(","),
        fine.join(",")
    );
    Ok(())
}
