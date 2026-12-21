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
use std::collections::BTreeMap;

use game_server::{MatchRuntime, ReconnectToken, ReplayLog, SessionLease};
use mmorpg_core::{CharacterId, ClassChoice, ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_game_server::ZoneGameServerAdapter;
use mmorpg_game_server::persistence::{WalWork, evidence_frame};
use mmorpg_greyhaven::greyhaven_vale;

const ZONE: ZoneId = ZoneId::new(1);
/// Ticks newly admitted characters get to come to rest on the spawn line.
const SETTLE_TICKS: u32 = 300;
/// Ticks one batch carries.
const BATCH_TICKS: u64 = 3;
/// game-server's replay record header: kind, tick and body length.
const RECORD_HEADER_BYTES: usize = 1 + 8 + 4;

type Error = Box<dyn std::error::Error>;

struct Zone {
    runtime: MatchRuntime<ZoneGameServerAdapter>,
    sessions: Vec<SessionLease>,
    revisions: BTreeMap<String, u64>,
    sequence: u32,
}

impl Zone {
    fn new() -> Result<Self, Error> {
        let mut adapter = ZoneGameServerAdapter::with_content(ZONE, greyhaven_vale::content())?;
        adapter.zone_mut().enable_reward_tracking(4096, 256)?;
        adapter.require_durable_character_claims();
        Ok(Self {
            runtime: MatchRuntime::new_with_replay_capture(adapter, 600),
            sessions: Vec::new(),
            revisions: BTreeMap::new(),
            sequence: 0,
        })
    }

    /// Admits durable characters until `players` are in the zone.
    fn admit_until(&mut self, players: usize) -> Result<(), Error> {
        while self.sessions.len() < players {
            let index = u32::try_from(self.sessions.len())?;
            let mut token = [0; 16];
            token[..4].copy_from_slice(&(index + 1).to_be_bytes());
            let lease = self.runtime.admit(ReconnectToken(token))?;
            let id = format!("worker-{index}");
            let record = {
                let mut scratch = ZoneSimulation::with_content(ZONE, greyhaven_vale::content())?;
                let class = ClassChoice::from_appearance(4).ok_or("no such class")?;
                scratch.create_character(1, class)?;
                scratch.capture_character(1, CharacterId::new(id.clone())?)?
            };
            let input = ZoneGameServerAdapter::character_admission_input(&record)?;
            self.runtime.submit_host_input(lease.player_id, &input)?;
            self.sessions.push(lease);
            self.revisions.insert(id, 1);
        }
        for _ in 0..SETTLE_TICKS {
            self.runtime.advance_tick()?;
        }
        Ok(())
    }

    /// One batch's frame after the first `inputs` characters each sent one command.
    fn sample(&mut self, inputs: usize) -> Result<String, Error> {
        // The previous batch ends here: the journal suffix starts after this checkpoint.
        self.runtime.checkpoint_replay()?;
        let cursor = self.replay()?.records().len();
        let walkers: Vec<_> = self.sessions.iter().copied().take(inputs).collect();
        for lease in walkers {
            self.sequence += 1;
            let walk = ZoneCommand::Move {
                forward: 0,
                strafe: 1,
                facing: 0,
            };
            self.runtime.submit_command(
                lease.player_id,
                lease.connection_epoch,
                self.sequence,
                &mmorpg_protocol::encode_command(walk),
            )?;
        }
        for _ in 0..BATCH_TICKS {
            self.runtime.advance_tick()?;
        }
        let journal = suffix(self.replay()?, cursor)?;
        let image = self.runtime.checkpoint_replay()?;
        let mut work = WalWork::default();
        evidence_frame(ZONE, &journal, &image, &self.revisions, &mut work)?;
        let players = self.sessions.len();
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

    fn replay(&self) -> Result<&ReplayLog, Error> {
        Ok(self.runtime.replay_log().ok_or("replay capture is off")?)
    }
}

/// The journal segment after the first `from` records of `log`, as the durable host hands
/// a batch's journal to its storage worker (game-server keeps that slice crate-private).
fn suffix(log: &ReplayLog, from: usize) -> Result<ReplayLog, Error> {
    let bytes = log.encode()?;
    let header = ReplayLog::default().encode()?.len();
    let mut offset = header;
    for _ in 0..from {
        let length = bytes
            .get(offset + 9..offset + RECORD_HEADER_BYTES)
            .ok_or("truncated replay")?;
        offset += RECORD_HEADER_BYTES + usize::try_from(u32::from_be_bytes(length.try_into()?))?;
    }
    let mut segment = bytes[..header].to_vec();
    segment.extend_from_slice(bytes.get(offset..).ok_or("truncated replay")?);
    let journal = ReplayLog::decode(&segment)?;
    assert!(
        journal.records() == &log.records()[from..],
        "the segment holds exactly the batch's records"
    );
    Ok(journal)
}

fn main() -> Result<(), Error> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let mut zone = Zone::new()?;
    let mut samples = Vec::new();
    // One zone grows through the scale points: admissions are the slow part.
    for (players, inputs) in [(4, 1), (16, 1), (16, 4), (16, 16), (64, 1)] {
        zone.admit_until(players)?;
        samples.push(zone.sample(inputs)?);
    }
    println!(
        "{{\"operations\":[{{\"id\":\"zone-wal-frame\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
