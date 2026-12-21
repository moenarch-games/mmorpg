//! Deterministic work samples of the `hurt-test` operation (#1539) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/hurt_step.rs"]
mod hurt_step;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = hurt_step::SCALE_POINTS
        .iter()
        .map(|&(pairs, idle, crowd)| hurt_step::sample(pairs, idle, crowd))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"hurt-test\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
