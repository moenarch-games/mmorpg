//! Deterministic work samples of `durable-commit-tick` in `.performance/contract.json` (#1449),
//! printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! One committed tick as a durable zone's storage worker reads it (`persistence::hosted`, as
//! its `tick` runs [`durable_commit::committed_tick`] and [`durable_commit::needs_write`]): a
//! Greyhaven zone with `players` admitted durable characters, of which `moving` walked since
//! the last commit. The worker reads every stored record from the decoded snapshot without
//! restoring the zone, and writes only the records that differ from their last committed one.
use std::collections::BTreeMap;
use std::sync::Arc;

mod durable_zone;

use durable_zone::{Error, Zone};
use game_server::MatchRuntime;
use mmorpg_core::ZoneCommand;
use mmorpg_game_server::durable_commit::{self, CommitWork};

/// Ticks the moving characters walk off the spawn line between the two commits: past a body's
/// width, with the walk's start ramp (#1763), so the next admissions land on a clear line.
const WALK_TICKS: u32 = 10;

/// One committed tick's work after the first `moving` characters walked.
fn sample(zone: &mut Zone, moving: usize) -> Result<String, Error> {
    let content = Arc::clone(zone.runtime.simulation().zone().content());
    let baseline = zone.runtime.advance_tick()?;
    let committed: BTreeMap<_, _> =
        durable_commit::committed_tick(&baseline.payload, &content, &mut CommitWork::default())?
            .records
            .into_iter()
            .map(|(id, stored)| (id, stored.record))
            .collect();
    let walkers: Vec<_> = zone.sessions.iter().copied().take(moving).collect();
    for &lease in &walkers {
        // East (left of +Z) into the open plaza: five walks west reach the scenery.
        let walk = ZoneCommand::Move {
            forward: 0,
            strafe: -1,
            facing: 0,
        };
        zone.command(lease, walk)?;
    }
    for _ in 0..WALK_TICKS {
        zone.runtime.advance_tick()?;
    }
    for &lease in &walkers {
        let stop = ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: 0,
        };
        zone.command(lease, stop)?;
    }
    let tick = zone.runtime.advance_tick()?;
    let mut work = CommitWork::default();
    let read = durable_commit::committed_tick(&tick.payload, &content, &mut work)?;
    for (id, stored) in &read.records {
        durable_commit::needs_write(committed.get(id), &stored.record, false, false, &mut work);
    }
    assert_eq!(
        work.records_written,
        u64::try_from(moving)?,
        "only the walkers' records changed"
    );
    let players = zone.sessions.len();
    Ok(format!(
        "{{\"dimensions\":{{\"players\":{players},\"moving\":{moving}}},\"metrics\":{{\"records_captured\":{},\"records_written\":{}}}}}",
        work.records_captured, work.records_written
    ))
}

fn main() -> Result<(), Error> {
    let mut zone = Zone::new(MatchRuntime::new)?;
    let mut samples = Vec::new();
    // One zone grows through the scale points: admissions are the slow part.
    for (players, moving) in [(4, 1), (16, 1), (16, 4), (16, 16), (64, 1)] {
        zone.admit_until(players)?;
        samples.push(sample(&mut zone, moving)?);
    }
    println!(
        "{{\"operations\":[{{\"id\":\"durable-commit-tick\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
