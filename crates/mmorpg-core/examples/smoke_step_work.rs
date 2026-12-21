//! Deterministic work samples of the `smoke-step` operation (#949) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/smoke_step.rs"]
mod smoke_step;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = smoke_step::SCALE_POINTS
        .iter()
        .map(|&(clouds, idle)| smoke_step::sample(clouds, idle))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"smoke-step\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
