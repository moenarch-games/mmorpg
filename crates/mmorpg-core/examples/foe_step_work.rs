//! Deterministic work samples of the `foe-step` operation (#1916) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/foe_step.rs"]
mod foe_step;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = foe_step::SCALE_POINTS
        .iter()
        .map(|&(fighters, near, far)| foe_step::sample(fighters, near, far))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"foe-step\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
