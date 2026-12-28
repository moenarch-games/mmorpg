//! Deterministic work samples of the `cradle-reads` (#1526) and `posture-settle` (#1605)
//! operations in `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/cradle_reads.rs"]
mod cradle_reads;
#[path = "../tests/support/posture_settle.rs"]
mod posture_settle;

fn main() -> Result<(), sim_foundation::physics::PhysicsError> {
    let cradle = cradle_reads::SCALE_POINTS
        .iter()
        .map(|&(units, ticks)| cradle_reads::sample(units, ticks))
        .collect::<Result<Vec<_>, _>>()?;
    let posture = posture_settle::SCALE_POINTS
        .iter()
        .map(|&(units, ticks)| posture_settle::sample(units, ticks))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"cradle-reads\",\"samples\":[{}]}},{{\"id\":\"posture-settle\",\"samples\":[{}]}}]}}",
        cradle.join(","),
        posture.join(",")
    );
    Ok(())
}
