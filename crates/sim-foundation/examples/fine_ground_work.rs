//! Deterministic work samples of the `fine-ground-reads` operation (#1625) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed.
#[path = "../tests/support/fine_ground_reads.rs"]
mod fine_ground_reads;

fn main() {
    let samples: Vec<String> = fine_ground_reads::SCALE_POINTS
        .iter()
        .map(|&patches| fine_ground_reads::sample(patches))
        .collect();
    println!(
        "{{\"operations\":[{{\"id\":\"fine-ground-reads\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
}
