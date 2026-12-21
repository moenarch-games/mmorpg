//! Deterministic work samples of the `fight-step` operation (#1904) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/fight_step.rs"]
mod fight_step;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = fight_step::SCALE_POINTS
        .iter()
        .map(|&(fighters, near, far)| fight_step::sample(fighters, near, far))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"fight-step\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
