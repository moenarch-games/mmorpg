//! Recovery through the canonical wire bytes: copies restored from them run on beside the original.
#![allow(dead_code)]
use std::collections::BTreeMap;
use std::sync::Arc;

use mmorpg_core::{CanonicalZoneSnapshot, PlayerId, ZoneCommand, ZoneSimulation};
use mmorpg_protocol::{
    decode_canonical_snapshot, decode_snapshot, encode_canonical_snapshot, pack_snapshot,
};

/// The zone restored from `zone`'s canonical bytes, which writes the same bytes again.
pub fn recovered(zone: &ZoneSimulation) -> ZoneSimulation {
    let bytes = encode_canonical_snapshot(&zone.snapshot().unwrap()).unwrap();
    let restored = ZoneSimulation::from_snapshot(
        decode_canonical_snapshot(&bytes).unwrap(),
        Arc::clone(zone.content()),
    )
    .expect("canonical bytes restore the zone");
    assert_eq!(
        encode_canonical_snapshot(&restored.snapshot().unwrap()).unwrap(),
        bytes
    );
    restored
}

/// The canonical bytes and every player's projection.
fn bytes(zone: &ZoneSimulation) -> (Vec<u8>, Vec<Vec<u8>>) {
    let state = zone.snapshot().unwrap();
    let projections = state.players.iter().map(|player| {
        let view = zone.snapshot_for_player(player.player_id).unwrap();
        pack_snapshot(&view).unwrap().payload
    });
    (
        encode_canonical_snapshot(&state).unwrap(),
        projections.collect(),
    )
}

pub fn continue_equally(left: &mut ZoneSimulation, right: &mut ZoneSimulation, ticks: usize) {
    for _ in 0..ticks {
        left.advance_tick().unwrap();
        right.advance_tick().unwrap();
        let expected = bytes(left);
        assert_eq!(bytes(right), expected);
        for payload in &expected.1 {
            decode_snapshot(payload).unwrap();
        }
    }
}

/// A zone and the script that commands its players each tick.
pub struct Run {
    pub zone: ZoneSimulation,
    script: fn(&mut Run),
    sequences: BTreeMap<PlayerId, u32>,
}

impl Run {
    pub fn new(zone: ZoneSimulation, script: fn(&mut Run)) -> Self {
        Self {
            zone,
            script,
            sequences: BTreeMap::new(),
        }
    }

    pub fn apply(&mut self, player: PlayerId, command: ZoneCommand) {
        let sequence = self.sequences.entry(player).or_default();
        *sequence += 1;
        self.zone.apply_command(player, *sequence, command).unwrap();
    }

    fn step(&mut self) {
        (self.script)(self);
        self.zone.advance_tick().unwrap();
    }
}

pub type Checkpoint = (&'static str, fn(&CanonicalZoneSnapshot) -> bool);

/// Runs the script until every checkpoint held once, before tick `limit`; where one first holds, a
/// recovered copy then steps beside the original for `compared` ticks.
pub fn verify_checkpoints(mut run: Run, checkpoints: &[Checkpoint], compared: u64, limit: u64) {
    let mut pending = checkpoints.to_vec();
    let mut copies: Vec<(&str, Run, u64)> = Vec::new();
    while !pending.is_empty() || !copies.is_empty() {
        let state = run.zone.snapshot().unwrap();
        pending.retain(|(name, reached)| {
            let reached = reached(&state);
            if reached {
                let copy = Run {
                    zone: recovered(&run.zone),
                    script: run.script,
                    sequences: run.sequences.clone(),
                };
                copies.push((*name, copy, compared));
            }
            !reached
        });
        assert!(
            state.tick < limit,
            "checkpoints never reached: {:?}",
            pending.iter().map(|(name, _)| name).collect::<Vec<_>>()
        );
        run.step();
        let expected = bytes(&run.zone);
        for (name, copy, remaining) in &mut copies {
            copy.step();
            assert_eq!(
                bytes(&copy.zone),
                expected,
                "{name} copy diverged at tick {}",
                run.zone.current_tick()
            );
            *remaining -= 1;
        }
        copies.retain(|(_, _, remaining)| *remaining > 0);
    }
}
