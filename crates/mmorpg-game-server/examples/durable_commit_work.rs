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

use game_server::{MatchRuntime, ReconnectToken, SessionLease};
use mmorpg_core::{CharacterId, ClassChoice, ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_game_server::ZoneGameServerAdapter;
use mmorpg_game_server::durable_commit::{self, CommitWork};
use mmorpg_greyhaven::greyhaven_vale;

const ZONE: ZoneId = ZoneId::new(1);
/// Ticks newly admitted characters get to come to rest on the spawn line.
const SETTLE_TICKS: u32 = 300;
/// Ticks the moving characters walk off the spawn line between the two commits: past a body's
/// width, with the walk's start ramp (#1763), so the next admissions land on a clear line.
const WALK_TICKS: u32 = 10;

type Error = Box<dyn std::error::Error>;

struct Zone {
    runtime: MatchRuntime<ZoneGameServerAdapter>,
    sessions: Vec<SessionLease>,
    sequence: u32,
}

impl Zone {
    fn new() -> Result<Self, Error> {
        let mut adapter = ZoneGameServerAdapter::with_content(ZONE, greyhaven_vale::content())?;
        adapter.zone_mut().enable_reward_tracking(4096, 256)?;
        adapter.require_durable_character_claims();
        Ok(Self {
            runtime: MatchRuntime::new(adapter, 600),
            sessions: Vec::new(),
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
            let record = {
                let mut scratch = ZoneSimulation::with_content(ZONE, greyhaven_vale::content())?;
                let class = ClassChoice::from_appearance(4).ok_or("no such class")?;
                scratch.create_character(1, class)?;
                scratch.capture_character(1, CharacterId::new(format!("worker-{index}"))?)?
            };
            let input = ZoneGameServerAdapter::character_admission_input(&record)?;
            self.runtime.submit_host_input(lease.player_id, &input)?;
            self.sessions.push(lease);
        }
        // Everyone settles on the ground before the baseline commit.
        for _ in 0..SETTLE_TICKS {
            self.runtime.advance_tick()?;
        }
        Ok(())
    }

    fn command(&mut self, lease: SessionLease, command: ZoneCommand) -> Result<(), Error> {
        self.sequence += 1;
        self.runtime.submit_command(
            lease.player_id,
            lease.connection_epoch,
            self.sequence,
            &mmorpg_protocol::encode_command(command),
        )?;
        Ok(())
    }

    /// One committed tick's work after the first `moving` characters walked.
    fn sample(&mut self, moving: usize) -> Result<String, Error> {
        let content = Arc::clone(self.runtime.simulation().zone().content());
        let baseline = self.runtime.advance_tick()?;
        let committed: BTreeMap<_, _> = durable_commit::committed_tick(
            &baseline.payload,
            &content,
            &mut CommitWork::default(),
        )?
        .records
        .into_iter()
        .map(|(id, stored)| (id, stored.record))
        .collect();
        let walkers: Vec<_> = self.sessions.iter().copied().take(moving).collect();
        for &lease in &walkers {
            // East (left of +Z) into the open plaza: five walks west reach the scenery.
            let walk = ZoneCommand::Move {
                forward: 0,
                strafe: -1,
                facing: 0,
            };
            self.command(lease, walk)?;
        }
        for _ in 0..WALK_TICKS {
            self.runtime.advance_tick()?;
        }
        for &lease in &walkers {
            let stop = ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: 0,
            };
            self.command(lease, stop)?;
        }
        let tick = self.runtime.advance_tick()?;
        let mut work = CommitWork::default();
        let read = durable_commit::committed_tick(&tick.payload, &content, &mut work)?;
        for (id, stored) in &read.records {
            durable_commit::needs_write(committed.get(id), &stored.record, false, false, &mut work);
        }
        assert_eq!(work.zone_restores, 0, "the commit restores no zone");
        assert_eq!(
            work.records_written,
            u64::try_from(moving)?,
            "only the walkers' records changed"
        );
        let players = self.sessions.len();
        Ok(format!(
            "{{\"dimensions\":{{\"players\":{players},\"moving\":{moving}}},\"metrics\":{{\"zone_restores\":{},\"records_captured\":{},\"records_written\":{}}}}}",
            work.zone_restores, work.records_captured, work.records_written
        ))
    }
}

fn main() -> Result<(), Error> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let mut zone = Zone::new()?;
    let mut samples = Vec::new();
    // One zone grows through the scale points: admissions are the slow part.
    for (players, moving) in [(4, 1), (16, 1), (16, 4), (16, 16), (64, 1)] {
        zone.admit_until(players)?;
        samples.push(zone.sample(moving)?);
    }
    println!(
        "{{\"operations\":[{{\"id\":\"durable-commit-tick\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
