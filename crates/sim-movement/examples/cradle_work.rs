//! Deterministic work samples of the `cradle-reads` operation (#1526) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/cradle_reads.rs"]
mod cradle_reads;

fn main() -> Result<(), sim_foundation::physics::PhysicsError> {
    let samples = cradle_reads::SCALE_POINTS
        .iter()
        .map(|&(units, ticks)| cradle_reads::sample(units, ticks))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"cradle-reads\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
