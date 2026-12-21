//! Deterministic work samples of the `sparring-release` operation (#1584) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/sparring_release.rs"]
mod sparring_release;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = sparring_release::SCALE_POINTS
        .iter()
        .map(|&(recruits, idle)| sparring_release::sample(recruits, idle))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"sparring-release\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
