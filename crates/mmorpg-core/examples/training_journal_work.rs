//! Damage buckets read and history rows copied from continuous practice (#1466).
use mmorpg_core::training::{Attack, Journal, Outcome};

fn main() {
    let samples = [30, 300, 1800].map(|ticks| {
        let mut journal = Journal::default();
        for tick in 1..=ticks {
            journal.record(Attack {tick, ability: 0, dummy: 1, damage: 8, outcome: Outcome::Hit});
        }
        let (view, visited) = journal.project(ticks);
        format!(r#"{{"dimensions":{{"ticks":{ticks}}},"metrics":{{"damage_buckets_read":{visited},"attack_rows_copied":{}}}}}"#, view.log.len())
    });
    println!(
        r#"{{"operations":[{{"id":"project-training-journal","samples":[{}]}}]}}"#,
        samples.join(",")
    );
}
