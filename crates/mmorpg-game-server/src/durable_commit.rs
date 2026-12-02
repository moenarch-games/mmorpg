//! What a durable zone's storage worker reads from each committed tick (#1449): the live
//! characters' durable records and the zone's reward facts, straight from the tick's decoded
//! canonical snapshot. Nothing here restores the zone: rebuilding it with its content took
//! ~130 ms a tick for Greyhaven and capped a durable host at 3–7 ticks/s, while decoding the
//! snapshot and reading the records takes well under a millisecond.
//!
//! The work is counted for `durable-commit-tick` in `.performance/contract.json`
//! (`examples/durable_commit_work.rs`).
//!
//! A commit may carry several ticks (game-server ADR 0016): the snapshot is its last tick's, and
//! the grants and departures of the earlier ones come from the durable outbox
//! ([`crate::outbox`]).
use std::collections::BTreeMap;
use std::sync::Arc;

use game_server::SimulationError;
use mmorpg_core::{CanonicalZoneSnapshot, CharacterId, CharacterRecord, ZoneContent};

use crate::ZoneGameServerAdapter;
pub use crate::character_admission::StoredCharacter;
use crate::outbox::DurableOutbox;

/// Deterministic work of one committed tick's character capture.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CommitWork {
    /// Whole-zone restores (`ZoneSimulation::from_snapshot`); none on this path.
    pub zone_restores: u64,
    /// Durable records read from the snapshot or the checkpoint: one per stored session.
    pub records_captured: u64,
    /// Character records that differ from their last committed one and are written.
    pub records_written: u64,
}

/// One committed tick as the storage worker reads it.
pub struct CommittedTick {
    pub snapshot: CanonicalZoneSnapshot,
    /// One record per durable character. An old parked session can share a durable identity
    /// with a newer active admission; the active body's facts take precedence.
    pub records: BTreeMap<CharacterId, StoredCharacter>,
    /// The grants and departures of the zone's recent ticks: a batch commits those after
    /// the tick it last committed (#1449).
    pub outbox: DurableOutbox,
}

/// Reads tick `payload` (the adapter's canonical or character checkpoint bytes) without
/// restoring the zone. `content` is the zone's own.
pub fn committed_tick(
    payload: &[u8],
    content: &Arc<ZoneContent>,
    work: &mut CommitWork,
) -> Result<CommittedTick, SimulationError> {
    let (snapshot, stored, outbox) =
        ZoneGameServerAdapter::decode_character_checkpoint(payload, content)?;
    let mut records = BTreeMap::new();
    for stored in stored {
        work.records_captured += 1;
        let id = stored.record.character_id.clone();
        if records
            .get(&id)
            .is_none_or(|previous: &StoredCharacter| previous.parked || !stored.parked)
        {
            records.insert(id, stored);
        }
    }
    Ok(CommittedTick {
        snapshot,
        records,
        outbox,
    })
}

/// Whether a character's record commits with this tick: when it leaves the zone, carries
/// grants, or differs from the record last committed for it.
pub fn needs_write(
    committed: Option<&CharacterRecord>,
    record: &CharacterRecord,
    release: bool,
    grants: bool,
    work: &mut CommitWork,
) -> bool {
    let write = release || grants || committed != Some(record);
    work.records_written += u64::from(write);
    write
}
