//! Deterministic work samples of `zone-wal-frame` in `.performance/contract.json` (#1548),
//! printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! One batch's frame as a durable zone's storage worker encodes it under
//! `MMORPG_CRASH_LOSS=wal` (`persistence::hosted`, as its `tick` runs the WAL's
//! `encode_frame` after the batch's cold steps): a Greyhaven zone with `players` admitted
//! durable characters, of which `inputs` sent one command during the batch. The frame holds
//! the batch's journal segment (each accepted input and each tick's checkpoint), the
//! sessions and every in-zone character's revision. The worker only queues it: the WAL's
//! writer thread writes and syncs it, and it takes no database round trip.
mod durable_zone;
mod replay_suffix;

use std::collections::BTreeMap;

use durable_zone::{Error, ZONE, Zone};
use game_server::{MatchRuntime, ReplayLog};
use mmorpg_core::ZoneCommand;
use mmorpg_game_server::persistence::{WalWork, evidence_frame};
use replay_suffix::suffix;

/// Ticks one batch carries.
const BATCH_TICKS: u64 = 3;
/// One batch's frame after the first `inputs` characters each sent one command.
fn sample(zone: &mut Zone, inputs: usize) -> Result<String, Error> {
    // The previous batch ends here: the journal suffix starts after this checkpoint.
    zone.runtime.checkpoint_replay()?;
    let cursor = replay(zone)?.records().len();
    let walkers: Vec<_> = zone.sessions.iter().copied().take(inputs).collect();
    for lease in walkers {
        let walk = ZoneCommand::Move {
            forward: 0,
            strafe: 1,
            facing: 0,
        };
        zone.command(lease, walk)?;
    }
    for _ in 0..BATCH_TICKS {
        zone.runtime.advance_tick()?;
    }
    let journal = suffix(replay(zone)?, cursor)?;
    let image = zone.runtime.checkpoint_replay()?;
    let players = zone.sessions.len();
    let revisions: BTreeMap<_, _> = (0..players)
        .map(|index| (format!("worker-{index}"), 1))
        .collect();
    let mut work = WalWork::default();
    evidence_frame(ZONE, &journal, &image, &revisions, &mut work)?;
    assert_eq!(work.frames_encoded, 1, "one frame per batch");
    assert_eq!(
        work.journal_records,
        u64::try_from(inputs)? + BATCH_TICKS,
        "the journal holds each input and each tick's checkpoint"
    );
    assert_eq!(work.characters_recorded, u64::try_from(players)?);
    Ok(format!(
        "{{\"dimensions\":{{\"players\":{players},\"inputs\":{inputs}}},\"metrics\":{{\"frames_encoded\":{},\"journal_records\":{},\"sessions_recorded\":{},\"characters_recorded\":{},\"frame_bytes\":{}}}}}",
        work.frames_encoded,
        work.journal_records,
        work.sessions_recorded,
        work.characters_recorded,
        work.frame_bytes
    ))
}

fn replay(zone: &Zone) -> Result<&ReplayLog, Error> {
    Ok(zone.runtime.replay_log().ok_or("replay capture is off")?)
}

fn main() -> Result<(), Error> {
    let mut zone = Zone::new(MatchRuntime::new_with_replay_capture)?;
    let mut samples = Vec::new();
    // One zone grows through the scale points: admissions are the slow part.
    for (players, inputs) in [(4, 1), (16, 1), (16, 4), (16, 16), (64, 1)] {
        zone.admit_until(players)?;
        samples.push(sample(&mut zone, inputs)?);
    }
    println!(
        "{{\"operations\":[{{\"id\":\"zone-wal-frame\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
