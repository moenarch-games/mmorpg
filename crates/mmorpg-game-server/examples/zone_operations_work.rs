//! Deterministic work samples of `zone-operations-tick` in `.performance/contract.json`
//! (#1358), printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! What operator visibility adds to one committed tick of a durable zone: its storage
//! worker records the commit into the zone's [`ZoneOps`] (a fixed number of relaxed
//! atomic stores, whatever the zone holds), and the zone's
//! `expired_admissions` asks the [`ReleaseQueue`] for operator releases (one atomic load
//! with none pending, one visit per pending request otherwise). Neither grows with the
//! characters the zone holds.
use mmorpg_game_server::operations::{OpsWork, ReleaseQueue, ZoneOps};
use std::time::Duration;

const TICKS: u64 = 30;

fn zone_operations_tick(bindings: u32, releases: u32) -> String {
    let zone = ZoneOps::new(1, 1);
    zone.set_limits(64 * 1024 * 1024, 900, 900);
    let queue = ReleaseQueue::default();
    for player in 0..releases {
        queue.request(player);
    }
    let mut work = OpsWork::default();
    for tick in 1..=TICKS {
        // The worker writes `bindings` character records in the tick's transaction; the
        // metrics see only the tick's totals.
        let retained = (u64::from(bindings) * 512 * tick, tick);
        zone.committed(tick, tick, retained, Duration::from_micros(800), &mut work);
        let _ = queue.due();
    }
    work.release_requests_visited = queue.visited();
    format!(
        "{{\"dimensions\":{{\"bindings\":{bindings},\"releases\":{releases}}},\"metrics\":{{\"metric_stores_per_tick\":{},\"release_requests_visited_per_tick\":{}}}}}",
        work.metric_stores / TICKS,
        work.release_requests_visited / TICKS
    )
}

fn main() {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples: Vec<_> = [(16, 1), (128, 1), (1024, 1), (128, 4), (128, 8)]
        .into_iter()
        .map(|(bindings, releases)| zone_operations_tick(bindings, releases))
        .collect();
    println!(
        "{{\"operations\":[{{\"id\":\"zone-operations-tick\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
}
