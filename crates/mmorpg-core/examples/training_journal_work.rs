//! Damage buckets read and history rows copied from continuous practice (#1466).
use mmorpg_core::training::{Attack, Journal, Outcome, Range};
use mmorpg_core::{ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;

fn main() {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let content = greyhaven_vale::content();
    let mut host = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
    host.add_player(1).unwrap();
    let mut initial = host.snapshot().unwrap();
    initial.players[0].position = [-465., 90., 200.];
    let host = ZoneSimulation::from_snapshot(initial, content.clone()).unwrap();
    let projection = host.snapshot_for_player(1).unwrap();
    let samples = [30, 300, 1800].map(|ticks| {
        let mut journal = Journal::default();
        for tick in 1..=ticks {
            journal.record(Attack {tick, ability: 0, dummy: 1, damage: 8, outcome: Outcome::Hit});
        }
        let (view, visited) = journal.project(ticks);
        let mut range = Range::new(&projection, content.clone()).unwrap();
        let mut delayed = projection.clone();
        delayed.tick += ticks;
        let work = range.present(&mut delayed, true).unwrap();
        format!(r#"{{"dimensions":{{"ticks":{ticks}}},"metrics":{{"damage_buckets_read":{visited},"attack_rows_copied":{},"fighter_ticks":{},"combat_ticks_advanced":{}}}}}"#, view.log.len(), work.fighter_ticks, work.combat_ticks_advanced)
    });
    println!(
        r#"{{"operations":[{{"id":"project-training-journal","samples":[{}]}}]}}"#,
        samples.join(",")
    );
}
