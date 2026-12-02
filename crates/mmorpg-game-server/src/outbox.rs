//! The durable outbox (#1449): the facts a durable zone's storage worker must commit that a
//! canonical snapshot holds for one tick only.
//!
//! game-server commits a zone in batches (its ADR 0016): one commit carries every tick since
//! the previous one, with the canonical snapshot of its last tick only. Two facts would be
//! lost between those snapshots:
//!
//! - **Reward grants.** The zone's reward history keeps only the current tick's grants; their
//!   receipts must reach the grant ledger exactly once, or a character could earn a reward
//!   again after logging back in.
//! - **Departures.** A session that ends (grace expiry, an operator release, a park followed
//!   by removal) takes its body and parked record out of the zone; its final record must
//!   still be written and its lease released.
//!
//! The adapter records both here, stamped with the first tick whose snapshot carries the fact
//! (a grant: its tick; a departure: the next tick, since sessions end between ticks), and
//! keeps each for [`OUTBOX_TICKS`] ticks. The outbox is canonical adapter state: it is part of
//! the character checkpoint (`MMOC` version 3, written only while the outbox holds anything),
//! restored with it and rebuilt identically by replay, so recovery stays deterministic. The
//! storage worker reads the entries after the tick it last committed; [`MAX_UNCOMMITTED`]
//! bounds the commit window below the retention, and the worker fails closed if a batch ever
//! spans more than [`OUTBOX_TICKS`] ticks.
use std::time::Duration;

use game_server::{PlayerId, SimulationError};
use mmorpg_core::{CharacterId, CharacterRecord, RewardKey, TICK_HZ};
use mmorpg_protocol::{
    decode_character_record, decode_reward_receipt, encode_character_record, encode_reward_receipt,
};

use crate::{ZoneGameServerAdapter, map_protocol_error, map_zone_error};

/// The longest uncommitted window a durable host accepts (`MMORPG_MAX_UNCOMMITTED_MS`).
pub const MAX_UNCOMMITTED: Duration = Duration::from_secs(10);

/// Ticks an outbox entry is kept: the longest window plus one second of margin, more than
/// any batch spans (at most the window's ticks plus the tick that captures it).
pub const OUTBOX_TICKS: u64 = (MAX_UNCOMMITTED.as_secs() + 1) * TICK_HZ as u64;

/// A reward grant, with the durable character it was granted to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutboxGrant {
    pub tick: u64,
    pub player: PlayerId,
    pub character: CharacterId,
    pub key: RewardKey,
}

/// A character that left the zone, with its durable record as it left: a session that ended
/// (with the grants its park paid, #1153), or a character frozen for a transfer (#1139),
/// whose record in this zone's coordinates commits the grants it earned before freezing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Departure {
    pub tick: u64,
    pub player: PlayerId,
    pub record: CharacterRecord,
    pub grants: Vec<RewardKey>,
    /// Frozen for a transfer: its session goes on, and its lease stays with the handoff.
    pub transfer: bool,
}

/// Recent grants and departures, each in tick order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DurableOutbox {
    pub grants: Vec<OutboxGrant>,
    pub departures: Vec<Departure>,
}

impl DurableOutbox {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.grants.is_empty() && self.departures.is_empty()
    }

    /// Drops the entries a snapshot at `tick` no longer keeps: a prefix of each list, found by
    /// binary search, so a tick that expires nothing moves nothing.
    fn prune(&mut self, tick: u64) {
        let expired = |entry: u64| entry.saturating_add(OUTBOX_TICKS) <= tick;
        let grants = self.grants.partition_point(|grant| expired(grant.tick));
        self.grants.drain(..grants);
        let departures = self
            .departures
            .partition_point(|departure| expired(departure.tick));
        self.departures.drain(..departures);
    }

    /// The grants after the committed tick `committed`.
    pub fn grants_after(&self, committed: u64) -> impl Iterator<Item = &OutboxGrant> {
        self.grants
            .iter()
            .filter(move |grant| grant.tick > committed)
    }

    /// The departures after the committed tick `committed`.
    pub fn departures_after(&self, committed: u64) -> impl Iterator<Item = &Departure> {
        self.departures
            .iter()
            .filter(move |departure| departure.tick > committed)
    }

    pub(crate) fn encode(&self, bytes: &mut Vec<u8>) -> Result<(), SimulationError> {
        put_count(bytes, self.grants.len())?;
        for grant in &self.grants {
            bytes.extend_from_slice(&grant.tick.to_be_bytes());
            bytes.extend_from_slice(&grant.player.to_be_bytes());
            put_bytes(bytes, grant.character.as_str().as_bytes())?;
            put_bytes(
                bytes,
                &encode_reward_receipt(grant.key).map_err(map_protocol_error)?,
            )?;
        }
        put_count(bytes, self.departures.len())?;
        for departure in &self.departures {
            bytes.extend_from_slice(&departure.tick.to_be_bytes());
            bytes.extend_from_slice(&departure.player.to_be_bytes());
            bytes.push(u8::from(departure.transfer));
            put_bytes(
                bytes,
                &encode_character_record(&departure.record).map_err(map_protocol_error)?,
            )?;
            put_count(bytes, departure.grants.len())?;
            for &key in &departure.grants {
                put_bytes(
                    bytes,
                    &encode_reward_receipt(key).map_err(map_protocol_error)?,
                )?;
            }
        }
        Ok(())
    }

    pub(crate) fn decode(bytes: &mut &[u8]) -> Result<Self, SimulationError> {
        let mut outbox = Self::default();
        // Every entry takes at least 16 bytes, which bounds each count before allocating.
        let count = read_count(bytes, 16)?;
        outbox.grants.reserve(count);
        for _ in 0..count {
            let tick = u64_at(bytes)?;
            let player = u32_at(bytes)?;
            let id = std::str::from_utf8(sized(bytes)?)
                .map_err(|_| invalid("invalid outbox character identity"))?;
            let character = CharacterId::new(id.to_owned()).map_err(map_zone_error)?;
            let key = decode_reward_receipt(sized(bytes)?).map_err(map_protocol_error)?;
            if outbox.grants.last().is_some_and(|last| last.tick > tick) {
                return Err(invalid("outbox grants are not in tick order"));
            }
            outbox.grants.push(OutboxGrant {
                tick,
                player,
                character,
                key,
            });
        }
        let count = read_count(bytes, 16)?;
        outbox.departures.reserve(count);
        for _ in 0..count {
            let tick = u64_at(bytes)?;
            let player = u32_at(bytes)?;
            let transfer = match take(bytes, 1)? {
                [0] => false,
                [1] => true,
                _ => return Err(invalid("invalid outbox departure kind")),
            };
            let record = decode_character_record(sized(bytes)?).map_err(map_protocol_error)?;
            let grants = read_count(bytes, 4)?;
            if grants > mmorpg_core::MAX_DEFERRED_REWARDS {
                return Err(invalid("too many park-time grants"));
            }
            let grants = (0..grants)
                .map(|_| decode_reward_receipt(sized(bytes)?).map_err(map_protocol_error))
                .collect::<Result<_, _>>()?;
            if outbox
                .departures
                .last()
                .is_some_and(|last| last.tick > tick)
            {
                return Err(invalid("outbox departures are not in tick order"));
            }
            outbox.departures.push(Departure {
                tick,
                player,
                record,
                grants,
                transfer,
            });
        }
        Ok(outbox)
    }
}

impl ZoneGameServerAdapter {
    /// After each tick: drops expired entries and keeps the tick's grants to durable
    /// characters.
    pub(crate) fn note_tick_grants(&mut self) {
        let tick = self.zone.current_tick();
        self.outbox.prune(tick);
        let Some(history) = self.zone.reward_history() else {
            return;
        };
        for grant in &history.grants {
            if let Some(character) = self.characters.get(&grant.player) {
                self.outbox.grants.push(OutboxGrant {
                    tick,
                    player: grant.player,
                    character: character.clone(),
                    key: grant.key,
                });
            }
        }
    }

    /// Before a session bound to a durable character leaves the zone without a transfer:
    /// keeps its final record, effective with the next tick's snapshot.
    pub(crate) fn note_departure(&mut self, player: PlayerId) {
        let Some(id) = self.characters.get(&player) else {
            return;
        };
        let (record, grants) = match self.parked_characters.get(&player) {
            Some(parked) => (parked.record.clone(), parked.grants.clone()),
            None => match self.zone.capture_character(player, id.clone()) {
                Ok(record) => (record, Vec::new()),
                // Claimed but never admitted: nothing of it entered the zone.
                Err(_) => return,
            },
        };
        self.outbox.departures.push(Departure {
            tick: self.zone.current_tick().saturating_add(1),
            player,
            record,
            grants,
            transfer: false,
        });
    }

    /// As a live character freezes for a transfer: keeps its record as it froze, in this
    /// zone's coordinates, effective with the next tick's snapshot.
    pub(crate) fn note_freeze(&mut self, player: PlayerId, record: CharacterRecord) {
        self.outbox.departures.push(Departure {
            tick: self.zone.current_tick().saturating_add(1),
            player,
            record,
            grants: Vec::new(),
            transfer: true,
        });
    }
}

fn invalid(message: &str) -> SimulationError {
    SimulationError::new(message)
}

fn put_count(bytes: &mut Vec<u8>, count: usize) -> Result<(), SimulationError> {
    let count = u32::try_from(count).map_err(|_| invalid("outbox too large"))?;
    bytes.extend_from_slice(&count.to_be_bytes());
    Ok(())
}

fn put_bytes(bytes: &mut Vec<u8>, value: &[u8]) -> Result<(), SimulationError> {
    put_count(bytes, value.len())?;
    bytes.extend_from_slice(value);
    Ok(())
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Result<&'a [u8], SimulationError> {
    let (value, rest) = bytes
        .split_at_checked(length)
        .ok_or_else(|| invalid("truncated character checkpoint outbox"))?;
    *bytes = rest;
    Ok(value)
}

fn u32_at(bytes: &mut &[u8]) -> Result<u32, SimulationError> {
    let mut value = [0; 4];
    value.copy_from_slice(take(bytes, 4)?);
    Ok(u32::from_be_bytes(value))
}

fn u64_at(bytes: &mut &[u8]) -> Result<u64, SimulationError> {
    let mut value = [0; 8];
    value.copy_from_slice(take(bytes, 8)?);
    Ok(u64::from_be_bytes(value))
}

/// A count whose entries each take at least `smallest` bytes of what remains.
fn read_count(bytes: &mut &[u8], smallest: usize) -> Result<usize, SimulationError> {
    let count = u32_at(bytes)? as usize;
    if count > bytes.len() / smallest {
        return Err(invalid(
            "character checkpoint outbox count exceeds its bytes",
        ));
    }
    Ok(count)
}

fn sized<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], SimulationError> {
    let length = u32_at(bytes)? as usize;
    take(bytes, length)
}
