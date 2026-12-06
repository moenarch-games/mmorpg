//! Deterministic work samples of the `posture-settle` operation (#1605) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/posture_settle.rs"]
mod posture_settle;

fn main() -> Result<(), sim_foundation::physics::PhysicsError> {
    let samples = posture_settle::SCALE_POINTS
        .iter()
        .map(|&(units, ticks)| posture_settle::sample(units, ticks))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"posture-settle\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
