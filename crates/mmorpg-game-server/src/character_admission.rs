//! Trusted, replayed character admission. Storage I/O stays in the host service.
use game_server::SimulationError;
use mmorpg_core::{CharacterId, CharacterRecord, ZoneSimulation};
use mmorpg_protocol::{
    decode_canonical_snapshot, decode_character_record, encode_character_record,
};

use crate::{ZoneGameServerAdapter, map_protocol_error, map_zone_error};

pub(super) struct ParkedCharacter {
    pub record: CharacterRecord,
    // Keeps transport snapshots valid while off-tick logout storage finishes.
    // It is derived on replay, and never restores a live authoritative body.
    pub projection: game_server::SimulationSnapshot,
    /// The waiting zone payouts paid as it parked (#1153), whose receipts commit with its
    /// parked record.
    pub grants: Vec<mmorpg_core::RewardKey>,
}

/// One session's durable character at a tick boundary, as a character checkpoint stores it.
pub struct StoredCharacter {
    pub player: game_server::PlayerId,
    pub parked: bool,
    pub record: CharacterRecord,
    /// A parked record's grants paid as it parked (#1153); none for an active one, whose
    /// grants are the zone's.
    pub grants: Vec<mmorpg_core::RewardKey>,
}

impl ZoneGameServerAdapter {
    /// Stable identity for a successfully bound live session.
    #[must_use]
    pub fn character_id(&self, player: game_server::PlayerId) -> Option<&CharacterId> {
        self.characters.get(&player)
    }

    /// Encodes already leased server data, never a client-supplied record.
    pub fn character_admission_input(record: &CharacterRecord) -> Result<Vec<u8>, SimulationError> {
        let mut payload = vec![1, 1]; // host-input version, admission tag
        payload.extend_from_slice(&encode_character_record(record).map_err(map_protocol_error)?);
        if payload.len() > game_server::MAX_COMMAND_PAYLOAD_BYTES {
            return Err(SimulationError::new(
                "character admission exceeds host input limit",
            ));
        }
        Ok(payload)
    }

    /// Receipt pages are trusted server inputs loaded before character activation.
    /// A page is independently replayable and idempotent; no database is queried here.
    pub fn reward_receipt_input(key: mmorpg_core::RewardKey) -> Result<Vec<u8>, SimulationError> {
        let mut payload = vec![1, 3];
        payload.extend_from_slice(
            &mmorpg_protocol::encode_reward_receipt(key).map_err(map_protocol_error)?,
        );
        Ok(payload)
    }

    /// `selective` recovery (ADR 0023, #1548): readmits an active session from `record`, its
    /// character's latest logged outcome that recovery has just written to the store, as an
    /// admission readmits a session (`[1, 14] · record`). The unit, party and combat state
    /// start afresh; the receipts the zone held for the session stay. A recorded host input,
    /// so replay readmits it at the same tick.
    pub fn readmission_input(record: &CharacterRecord) -> Result<Vec<u8>, SimulationError> {
        let mut payload = vec![1, 14];
        payload.extend_from_slice(&encode_character_record(record).map_err(map_protocol_error)?);
        if payload.len() > game_server::MAX_COMMAND_PAYLOAD_BYTES {
            return Err(SimulationError::new(
                "character readmission exceeds host input limit",
            ));
        }
        Ok(payload)
    }

    /// A receipt the store holds for a session [`Self::readmission_input`] readmitted
    /// (`[1, 15] · receipt`): a grant the snapshot the zone recovered from did not know, which
    /// the logged outcome or an earlier write after the snapshot carried.
    pub fn readmission_receipt_input(
        key: mmorpg_core::RewardKey,
    ) -> Result<Vec<u8>, SimulationError> {
        let mut payload = vec![1, 15];
        payload.extend_from_slice(
            &mmorpg_protocol::encode_reward_receipt(key).map_err(map_protocol_error)?,
        );
        Ok(payload)
    }

    /// `[1, 14]` and `[1, 15]`: see [`Self::readmission_input`].
    fn readmit(
        &mut self,
        player: game_server::PlayerId,
        payload: &[u8],
    ) -> Result<bool, SimulationError> {
        let active = |adapter: &Self, id: &mmorpg_core::CharacterId| {
            adapter.characters.get(&player) == Some(id)
                && !adapter.parked_characters.contains_key(&player)
        };
        if let Some(bytes) = payload.strip_prefix(&[1, 15]) {
            let key = mmorpg_protocol::decode_reward_receipt(bytes).map_err(map_protocol_error)?;
            if !self.characters.contains_key(&player)
                || self.parked_characters.contains_key(&player)
            {
                return Err(SimulationError::new(
                    "a readmission receipt needs an active session",
                ));
            }
            self.zone
                .load_reward_receipt(player, key)
                .map_err(map_zone_error)?;
            return Ok(true);
        }
        let Some(bytes) = payload.strip_prefix(&[1, 14]) else {
            return Ok(false);
        };
        let record = decode_character_record(bytes).map_err(map_protocol_error)?;
        if !active(self, &record.character_id) {
            return Err(SimulationError::new(
                "a readmission needs the session's own active character",
            ));
        }
        let receipts = self
            .zone
            .reward_history()
            .and_then(|history| history.players.get(&player))
            .cloned()
            .unwrap_or_default();
        // As an admission does (#1476): a refused record puts back the zone it started from.
        let before = self.zone.snapshot().map_err(map_zone_error)?;
        self.zone.remove_player(player);
        let readmitted = self.zone.admit_character(player, &record).and_then(|()| {
            receipts
                .into_iter()
                .try_for_each(|key| self.zone.load_reward_receipt(player, key))
        });
        if let Err(error) = readmitted {
            let mut restored = ZoneSimulation::from_snapshot(before, self.zone.content().clone())
                .map_err(map_zone_error)?;
            restored.adopt_transfers(&mut self.zone);
            *self.zone = restored;
            return Err(map_zone_error(error));
        }
        Ok(true)
    }

    pub(super) fn admit_stored_character(
        &mut self,
        player: game_server::PlayerId,
        payload: &[u8],
    ) -> Result<(), SimulationError> {
        if self.readmit(player, payload)? {
            return Ok(());
        }
        if payload == [1, 4] {
            if self.characters.contains_key(&player) {
                return Err(SimulationError::new(
                    "cannot clear receipts of an active character",
                ));
            }
            return self
                .zone
                .clear_loaded_reward_receipts(player)
                .map_err(map_zone_error);
        }
        if let Some(bytes) = payload.strip_prefix(&[1, 3]) {
            let key = mmorpg_protocol::decode_reward_receipt(bytes).map_err(map_protocol_error)?;
            // World loot receipts are the zone's, not the session's: a zone recovered from a
            // snapshot loads the ones taken after it on any continuing session (ADR 0023).
            if self.characters.contains_key(&player) && !key.world_owned() {
                return Err(SimulationError::new(
                    "reward receipts must precede character activation",
                ));
            }
            return self
                .zone
                .load_reward_receipt(player, key)
                .map_err(map_zone_error);
        }
        if payload == [1, 2] {
            let id = self
                .characters
                .get(&player)
                .ok_or_else(|| SimulationError::new("session has no character"))?
                .clone();
            // Its waiting zone payouts are paid as it parks (#1153), so their reward lands in
            // the parked record and their receipts commit with it.
            let mine =
                |zone: &ZoneSimulation| -> std::collections::BTreeSet<mmorpg_core::RewardKey> {
                    zone.reward_history()
                        .map(|history| {
                            history
                                .grants
                                .iter()
                                .filter(|grant| grant.player == player)
                                .map(|grant| grant.key)
                                .collect()
                        })
                        .unwrap_or_default()
                };
            let before = mine(&self.zone);
            self.zone
                .pay_departing_rewards(player)
                .map_err(map_zone_error)?;
            let grants = mine(&self.zone).difference(&before).copied().collect();
            let record = self
                .zone
                .capture_character(player, id)
                .map_err(map_zone_error)?;
            let projection = game_server::GameSimulation::snapshot_for(self, player)?;
            self.zone.remove_player(player);
            self.parked_characters.insert(
                player,
                ParkedCharacter {
                    record,
                    projection,
                    grants,
                },
            );
            return Ok(());
        }
        let Some(bytes) = payload.strip_prefix(&[1, 1]) else {
            return Err(SimulationError::new("unsupported character host input"));
        };
        let record = decode_character_record(bytes).map_err(map_protocol_error)?;
        if self.characters.contains_key(&player)
            || self.characters.iter().any(|(session, id)| {
                id == &record.character_id && !self.parked_characters.contains_key(session)
            })
        {
            return Err(SimulationError::new(
                "character or session is already bound",
            ));
        }
        // Admitted in place (#1476): restoring a whole zone for every join allocated about
        // 240 MB under the runtime lock. A malformed or incompatible record must still not
        // erase the current player, so a refused admission puts back the zone it started
        // from through core's exact restore path, as staging on a restored zone did.
        let receipts = self
            .zone
            .reward_history()
            .and_then(|history| history.players.get(&player))
            .cloned()
            .unwrap_or_default();
        let before = self.zone.snapshot().map_err(map_zone_error)?;
        if !self.zone.remove_player(player) {
            return Err(SimulationError::new("unknown admission session"));
        }
        let admitted = self.zone.admit_character(player, &record).and_then(|()| {
            receipts
                .into_iter()
                .try_for_each(|key| self.zone.load_reward_receipt(player, key))
        });
        if let Err(error) = admitted {
            let mut restored = ZoneSimulation::from_snapshot(before, self.zone.content().clone())
                .map_err(map_zone_error)?;
            restored.adopt_transfers(&mut self.zone);
            *self.zone = restored;
            return Err(map_zone_error(error));
        }
        self.characters.insert(player, record.character_id);
        self.claim_deadlines.remove(&player);
        Ok(())
    }
    /// Holds the development directory lock for the whole simulation lifetime.
    pub fn require_character_claims(&mut self, ownership: std::sync::Arc<std::fs::File>) {
        self.character_ownership = Some(ownership);
        self.require_durable_character_claims();
    }

    pub(super) fn character_snapshot(
        &self,
        canonical: Vec<u8>,
    ) -> Result<Vec<u8>, SimulationError> {
        if self.characters.is_empty() && self.outbox.is_empty() {
            return Ok(canonical);
        }
        // Version 2 (#1153) follows each parked record with its park-time grants; version 3
        // (#1449) appends the durable outbox, and is written only while it holds anything.
        let mut bytes = if self.outbox.is_empty() {
            b"MMOC\x02".to_vec()
        } else {
            b"MMOC\x03".to_vec()
        };
        bytes.extend_from_slice(&(canonical.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&canonical);
        bytes.extend_from_slice(&(self.characters.len() as u32).to_be_bytes());
        for (player, id) in &self.characters {
            // Active durable facts already exist in the canonical zone bytes.
            // Only parked (removed) bodies need a separate full record.
            let parked = self.parked_characters.get(player);
            let record = match parked {
                Some(parked) => {
                    encode_character_record(&parked.record).map_err(map_protocol_error)?
                }
                None => id.as_str().as_bytes().to_vec(),
            };
            bytes.extend_from_slice(&player.to_be_bytes());
            bytes.push(u8::from(parked.is_some()));
            bytes.extend_from_slice(&(record.len() as u32).to_be_bytes());
            bytes.extend_from_slice(&record);
            if let Some(parked) = parked {
                bytes.extend_from_slice(&(parked.grants.len() as u32).to_be_bytes());
                for &key in &parked.grants {
                    let receipt =
                        mmorpg_protocol::encode_reward_receipt(key).map_err(map_protocol_error)?;
                    bytes.extend_from_slice(&(receipt.len() as u32).to_be_bytes());
                    bytes.extend_from_slice(&receipt);
                }
            }
        }
        if !self.outbox.is_empty() {
            self.outbox.encode(&mut bytes)?;
        }
        Ok(bytes)
    }

    /// Durable records captured straight from the live zone between ticks, for
    /// routine off-tick saves (#1004). Same records as
    /// [`Self::decode_stored_zone`] over this state's character checkpoint,
    /// without encoding, decoding or restoring the zone. Canonical checkpoints
    /// stay the recovery path.
    pub(crate) fn capture_stored_characters(
        &self,
    ) -> Result<Vec<StoredCharacter>, SimulationError> {
        let mut active = std::collections::BTreeSet::new();
        self.characters
            .iter()
            .map(|(player, id)| {
                if !self.parked_characters.contains_key(player) && !active.insert(id) {
                    return Err(SimulationError::new(
                        "character is bound to multiple live sessions",
                    ));
                }
                self.stored_character(*player, id)
            })
            .collect()
    }

    /// One session's entry of [`Self::capture_stored_characters`], if it has a
    /// character, without capturing every other player's (#1449): character control
    /// asks this for each claim and logout while holding the runtime lock.
    pub(crate) fn capture_stored_character(
        &self,
        player: game_server::PlayerId,
    ) -> Result<Option<StoredCharacter>, SimulationError> {
        self.characters
            .get(&player)
            .map(|id| self.stored_character(player, id))
            .transpose()
    }

    fn stored_character(
        &self,
        player: game_server::PlayerId,
        id: &mmorpg_core::CharacterId,
    ) -> Result<StoredCharacter, SimulationError> {
        let parked = self.parked_characters.get(&player);
        let record = match parked {
            Some(parked) => parked.record.clone(),
            None => self
                .zone
                .capture_character(player, id.clone())
                .map_err(map_zone_error)?,
        };
        Ok(StoredCharacter {
            player,
            parked: parked.is_some(),
            record,
            grants: parked
                .map(|parked| parked.grants.clone())
                .unwrap_or_default(),
        })
    }

    /// Private tick-boundary records for off-tick persistence, never a player
    /// projection. `content` is the zone's own ([`mmorpg_greyhaven::content_for_zone`]).
    #[cfg(test)]
    pub(crate) fn stored_characters(
        payload: &[u8],
        content: std::sync::Arc<mmorpg_core::ZoneContent>,
    ) -> Result<Vec<StoredCharacter>, SimulationError> {
        if !payload.starts_with(b"MMOC") {
            decode_canonical_snapshot(payload).map_err(map_protocol_error)?;
            return Ok(Vec::new());
        }
        Self::decode_stored_zone(payload, content).map(|(_, records)| records)
    }

    pub(crate) fn decode_stored_zone(
        payload: &[u8],
        content: std::sync::Arc<mmorpg_core::ZoneContent>,
    ) -> Result<(ZoneSimulation, Vec<StoredCharacter>), SimulationError> {
        let (snapshot, records) = Self::decode_stored_snapshot(payload, &content)?;
        let zone = ZoneSimulation::from_snapshot(snapshot, content).map_err(map_zone_error)?;
        Ok((zone, records))
    }

    /// [`Self::decode_stored_zone`] without restoring the zone (#1449): the decoded canonical
    /// snapshot, with each active record read straight from it
    /// ([`mmorpg_core::CanonicalZoneSnapshot::capture_character`], the same record the
    /// restored zone captures). Only what capture needs is validated; the whole zone is
    /// validated where it is restored.
    pub(crate) fn decode_stored_snapshot(
        payload: &[u8],
        content: &mmorpg_core::ZoneContent,
    ) -> Result<(mmorpg_core::CanonicalZoneSnapshot, Vec<StoredCharacter>), SimulationError> {
        Self::decode_character_checkpoint(payload, content)
            .map(|(snapshot, records, _)| (snapshot, records))
    }

    /// The canonical part of a checkpoint that binds no character (#1449): its own bytes, or
    /// the canonical snapshot inside an `MMOC` envelope that holds only an outbox of facts
    /// already committed. `None` while a character is bound.
    pub(crate) fn unbound_canonical(payload: &[u8]) -> Option<&[u8]> {
        let Some(rest) = payload.strip_prefix(b"MMOC") else {
            return Some(payload);
        };
        let rest = rest.get(1..)?;
        let size = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let canonical = rest.get(4..4 + size)?;
        let count = rest.get(4 + size..8 + size)?;
        (count == [0; 4]).then_some(canonical)
    }

    /// [`Self::decode_stored_snapshot`] with the checkpoint's durable outbox (#1449).
    pub(crate) fn decode_character_checkpoint(
        payload: &[u8],
        content: &mmorpg_core::ZoneContent,
    ) -> Result<
        (
            mmorpg_core::CanonicalZoneSnapshot,
            Vec<StoredCharacter>,
            crate::outbox::DurableOutbox,
        ),
        SimulationError,
    > {
        let decode = |bytes: &[u8]| {
            let snapshot = decode_canonical_snapshot(bytes).map_err(map_protocol_error)?;
            if snapshot.content_revision != content.revision() {
                return Err(SimulationError::new(
                    "snapshot content identity does not match the supplied zone content",
                ));
            }
            Ok(snapshot)
        };
        if !payload.starts_with(b"MMOC") {
            return Ok((decode(payload)?, Vec::new(), Default::default()));
        }
        // Version 1 checkpoints predate park-time grants (#1153); they read as none. Versions
        // before 3 carry no outbox (#1449).
        let (version, mut bytes) = match payload.get(..5) {
            Some(b"MMOC\x01") => (1, &payload[5..]),
            Some(b"MMOC\x02") => (2, &payload[5..]),
            Some(b"MMOC\x03") => (3, &payload[5..]),
            _ => return Err(SimulationError::new("unsupported character checkpoint")),
        };
        fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Result<&'a [u8], SimulationError> {
            let (value, rest) = bytes
                .split_at_checked(length)
                .ok_or_else(|| SimulationError::new("truncated character checkpoint"))?;
            *bytes = rest;
            Ok(value)
        }
        fn number(bytes: &mut &[u8]) -> Result<u32, SimulationError> {
            Ok(u32::from_be_bytes(take(bytes, 4)?.try_into().map_err(
                |_| SimulationError::new("invalid checkpoint field"),
            )?))
        }
        let size = number(&mut bytes)? as usize;
        let snapshot = decode(take(&mut bytes, size)?)?;
        let count = number(&mut bytes)? as usize;
        if count > mmorpg_core::MAX_PLAYERS_PER_ZONE {
            return Err(SimulationError::new("too many stored characters"));
        }
        let mut records = Vec::with_capacity(count);
        let mut previous_player = 0;
        let mut active_characters = std::collections::BTreeSet::new();
        for _ in 0..count {
            let player = number(&mut bytes)?;
            if player <= previous_player {
                return Err(SimulationError::new(
                    "stored character identities are not strictly ordered",
                ));
            }
            previous_player = player;
            let parked = take(&mut bytes, 1)?[0];
            if parked > 1 {
                return Err(SimulationError::new("invalid parked character flag"));
            }
            let size = number(&mut bytes)? as usize;
            let value = take(&mut bytes, size)?;
            let record = if parked == 1 {
                decode_character_record(value).map_err(map_protocol_error)?
            } else {
                let id = std::str::from_utf8(value)
                    .map_err(|_| SimulationError::new("invalid character checkpoint identity"))?;
                let id = CharacterId::new(id.to_owned()).map_err(map_zone_error)?;
                snapshot
                    .capture_character(content, player, id)
                    .map_err(map_zone_error)?
            };
            if parked == 0 && !active_characters.insert(record.character_id.clone()) {
                return Err(SimulationError::new(
                    "character is bound to multiple live sessions",
                ));
            }
            let mut grants = Vec::new();
            if parked == 1 && version >= 2 {
                let count = number(&mut bytes)? as usize;
                if count > mmorpg_core::MAX_DEFERRED_REWARDS {
                    return Err(SimulationError::new("too many park-time grants"));
                }
                for _ in 0..count {
                    let size = number(&mut bytes)? as usize;
                    let key = mmorpg_protocol::decode_reward_receipt(take(&mut bytes, size)?)
                        .map_err(map_protocol_error)?;
                    grants.push(key);
                }
            }
            records.push(StoredCharacter {
                player,
                parked: parked == 1,
                record,
                grants,
            });
        }
        let outbox = if version >= 3 {
            let outbox = crate::outbox::DurableOutbox::decode(&mut bytes)?;
            if outbox.is_empty() {
                return Err(SimulationError::new("empty character checkpoint outbox"));
            }
            outbox
        } else {
            Default::default()
        };
        if !bytes.is_empty() {
            return Err(SimulationError::new("trailing character checkpoint bytes"));
        }
        Ok((snapshot, records, outbox))
    }

    pub(super) fn restore_character_checkpoint(
        &mut self,
        checkpoint: &game_server::SimulationSnapshot,
    ) -> Result<(), SimulationError> {
        let content = self.zone.content().clone();
        let (snapshot, records, outbox) =
            Self::decode_character_checkpoint(&checkpoint.payload, &content)?;
        #[cfg(test)]
        crate::baselines::refuse_unrestorable(&snapshot, &records)?;
        let zone =
            ZoneSimulation::from_snapshot(snapshot, content.clone()).map_err(map_zone_error)?;
        if zone.current_tick() != checkpoint.tick || zone.zone_id() != self.zone.zone_id() {
            return Err(SimulationError::new(
                "checkpoint tick or zone differs from its recovery context",
            ));
        }
        let mut characters = std::collections::BTreeMap::new();
        let mut parked_characters = std::collections::BTreeMap::new();
        for stored in records {
            characters.insert(stored.player, stored.record.character_id.clone());
            if stored.parked {
                // Recreate only the retired session's derived presentation cache.
                // This temporary view never enters authoritative world state.
                let mut view = ZoneSimulation::from_snapshot(
                    zone.snapshot().map_err(map_zone_error)?,
                    content.clone(),
                )
                .map_err(map_zone_error)?;
                view.admit_character(stored.player, &stored.record)
                    .map_err(map_zone_error)?;
                let projection = view
                    .snapshot_for_player(stored.player)
                    .map_err(map_zone_error)?;
                let payload = mmorpg_protocol::pack_snapshot(&projection)
                    .map_err(map_protocol_error)?
                    .payload;
                parked_characters.insert(
                    stored.player,
                    ParkedCharacter {
                        record: stored.record,
                        projection: game_server::SimulationSnapshot::new(projection.tick, payload),
                        grants: stored.grants,
                    },
                );
            }
        }
        *self.zone = zone;
        // Host-phase configuration, not canonical: a restored zone keeps its host's.
        if self.handoffs.is_some() {
            self.zone.enable_waystone_departures();
        }
        if self.instances.is_some() {
            self.zone.enable_depths_entry();
        }
        self.characters = characters;
        self.parked_characters = parked_characters;
        self.outbox = outbox;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_server::{GameSimulation, MatchRuntime, ReconnectToken, verify_replay};
    use mmorpg_core::{ClassChoice, ZoneId};
    use mmorpg_greyhaven::greyhaven_vale;

    fn record() -> CharacterRecord {
        let mut zone =
            ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
        zone.create_character(99, ClassChoice::from_appearance(4).unwrap())
            .unwrap();
        zone.capture_character(99, CharacterId::new("durable-ranger").unwrap())
            .unwrap()
    }

    #[test]
    fn stored_admission_replays_under_a_different_session_identity() {
        let mut runtime = MatchRuntime::new_with_replay_capture(
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap(),
            20,
        );
        let lease = runtime.admit(ReconnectToken([1; 16])).unwrap();
        let record = record();
        let input = ZoneGameServerAdapter::character_admission_input(&record).unwrap();
        runtime.submit_host_input(lease.player_id, &input).unwrap();
        let snapshot = runtime.advance_tick().unwrap();
        let replay = runtime.replay_log().unwrap();
        let verified = verify_replay(
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap(),
            replay,
        )
        .unwrap();
        assert_eq!(verified.final_snapshot, snapshot);
    }

    #[test]
    fn a_refused_record_leaves_the_zone_as_it_was() {
        // #1476: admission works on the live zone; a record core refuses must not erase the
        // waiting player or change anything else, and the session can still be admitted.
        let adapter = || {
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap()
        };
        let mut runtime = MatchRuntime::new_with_replay_capture(adapter(), 20);
        let lease = runtime.admit(ReconnectToken([7; 16])).unwrap();
        runtime.advance_tick().unwrap();
        let before = runtime.simulation().zone().snapshot().unwrap();
        let mut refused = record();
        refused.experience = u32::MAX;
        let input = ZoneGameServerAdapter::character_admission_input(&refused).unwrap();
        let error = runtime
            .submit_host_input(lease.player_id, &input)
            .unwrap_err()
            .to_string();
        assert!(error.contains("out of range"), "{error}");
        assert_eq!(runtime.simulation().zone().snapshot().unwrap(), before);
        assert!(runtime.simulation().characters.is_empty());
        let input = ZoneGameServerAdapter::character_admission_input(&record()).unwrap();
        runtime.submit_host_input(lease.player_id, &input).unwrap();
        let snapshot = runtime.advance_tick().unwrap();
        assert_eq!(runtime.simulation().zone().player_count(), 1);
        let verified = verify_replay(adapter(), runtime.replay_log().unwrap()).unwrap();
        assert_eq!(verified.final_snapshot, snapshot);
    }

    #[test]
    fn unclaimed_sessions_are_bounded_and_time_out() {
        let adapter = || {
            let mut adapter =
                ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content())
                    .unwrap();
            adapter.require_durable_character_claims();
            adapter
        };
        let mut live = MatchRuntime::new_with_replay_capture(adapter(), 30);
        let claimed = live.admit(ReconnectToken([1; 16])).unwrap();
        let admission = ZoneGameServerAdapter::character_admission_input(&record()).unwrap();
        live.submit_host_input(claimed.player_id, &admission)
            .unwrap();
        for session in 0..crate::MAX_UNCLAIMED_SESSIONS {
            live.admit(ReconnectToken([session as u8 + 2; 16])).unwrap();
        }
        // A claimed character takes no unclaimed place; the next waiting session does.
        assert!(live.admit(ReconnectToken([200; 16])).is_err());
        for _ in 0..crate::CLAIM_TIMEOUT_TICKS {
            live.advance_tick().unwrap();
        }
        assert_eq!(live.slot_count(), crate::MAX_UNCLAIMED_SESSIONS + 1);
        let snapshot = live.advance_tick().unwrap();
        assert_eq!(live.slot_count(), 1);
        assert_eq!(live.simulation().zone().player_count(), 1);
        assert!(
            live.simulation()
                .characters
                .contains_key(&claimed.player_id)
        );
        let verified = verify_replay(adapter(), live.replay_log().unwrap()).unwrap();
        assert_eq!(verified.final_snapshot, snapshot);
        live.admit(ReconnectToken([200; 16])).unwrap();
    }

    #[test]
    fn receipt_inputs_rebind_personal_history_and_replay_under_a_new_session() {
        let adapter = || {
            let mut adapter =
                ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content())
                    .unwrap();
            adapter.zone_mut().enable_reward_tracking(64, 16).unwrap();
            adapter.require_durable_character_claims();
            adapter
        };
        let creature = greyhaven_vale::content().creature_spawns()[0].id;
        let keys = [
            mmorpg_core::RewardKey::KillExperience { creature, life: 1 },
            mmorpg_core::RewardKey::LootMoney { creature, life: 1 },
        ];
        let mut live = MatchRuntime::new_with_replay_capture(adapter(), 30);
        let first = live.admit(ReconnectToken([31; 16])).unwrap();
        for key in keys {
            let input = ZoneGameServerAdapter::reward_receipt_input(key).unwrap();
            assert!(input.len() <= game_server::MAX_COMMAND_PAYLOAD_BYTES);
            live.submit_host_input(first.player_id, &input).unwrap();
            live.submit_host_input(first.player_id, &input).unwrap();
        }
        live.submit_host_input(first.player_id, &[1, 4]).unwrap();
        for key in keys {
            live.submit_host_input(
                first.player_id,
                &ZoneGameServerAdapter::reward_receipt_input(key).unwrap(),
            )
            .unwrap();
        }
        let admission = ZoneGameServerAdapter::character_admission_input(&record()).unwrap();
        live.submit_host_input(first.player_id, &admission).unwrap();
        live.advance_tick().unwrap();
        live.submit_host_input(first.player_id, &[1, 2]).unwrap();
        let next = live.admit(ReconnectToken([32; 16])).unwrap();
        assert_ne!(first.player_id, next.player_id);
        for key in keys {
            live.submit_host_input(
                next.player_id,
                &ZoneGameServerAdapter::reward_receipt_input(key).unwrap(),
            )
            .unwrap();
        }
        live.submit_host_input(next.player_id, &admission).unwrap();
        let snapshot = live.advance_tick().unwrap();
        let (zone, _) =
            ZoneGameServerAdapter::decode_stored_zone(&snapshot.payload, greyhaven_vale::content())
                .unwrap();
        let history = zone.reward_history().unwrap();
        assert!(!history.players.contains_key(&first.player_id));
        assert!(!history.allows(next.player_id, keys[0]));
        assert!(!history.allows(next.player_id, keys[1]));
        assert!(history.grants.is_empty());
        let verified = verify_replay(adapter(), live.replay_log().unwrap()).unwrap();
        assert_eq!(verified.final_snapshot, snapshot);
        live.freeze_for_recovery();
        let recovered =
            MatchRuntime::restore_from_recovery(adapter(), live.recovery_image().unwrap()).unwrap();
        assert_eq!(recovered.snapshot().unwrap(), snapshot);
    }

    #[test]
    fn stored_receipts_beyond_the_zone_bound_refuse_admission_before_activation() {
        // #1112: the zone holds one receipt; the character's second is refused with a reason,
        // the claim is cleared and the zone keeps ticking.
        let mut adapter =
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
        adapter.zone_mut().enable_reward_tracking(1, 16).unwrap();
        let mut runtime = MatchRuntime::new_with_replay_capture(adapter, 30);
        let lease = runtime.admit(ReconnectToken([41; 16])).unwrap();
        let receipt = |cache| {
            ZoneGameServerAdapter::reward_receipt_input(mmorpg_core::RewardKey::Cache { cache })
                .unwrap()
        };
        runtime
            .submit_host_input(lease.player_id, &receipt(1))
            .unwrap();
        let refused = runtime
            .submit_host_input(lease.player_id, &receipt(2))
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("cannot hold this character's stored receipts"),
            "{refused}"
        );
        runtime.submit_host_input(lease.player_id, &[1, 4]).unwrap();
        runtime.advance_tick().unwrap();
        let snapshot = runtime.advance_tick().unwrap();
        let (zone, stored) =
            ZoneGameServerAdapter::decode_stored_zone(&snapshot.payload, greyhaven_vale::content())
                .unwrap();
        assert!(stored.is_empty(), "no character was activated");
        assert_eq!(zone.reward_history().unwrap().known_count(), 0);
    }

    #[test]
    fn a_character_of_many_past_raids_is_admitted_with_only_live_receipts() {
        // #1128: forty raids are over; the zone's bound of two receipts still admits a character
        // that took part in all of them, keeping only what can still pay.
        let mut adapter =
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
        adapter.zone_mut().enable_reward_tracking(2, 16).unwrap();
        let mut state = adapter.zone_mut().snapshot().unwrap();
        state.tick = 100_000;
        state.raid.incidents = 40;
        state.raid.last = Some(mmorpg_core::RaidResolution {
            incident: 40,
            at: state.tick,
            outcome: mmorpg_core::RaidOutcome::Lost,
            defence: false,
        });
        *adapter.zone_mut() =
            mmorpg_core::ZoneSimulation::from_snapshot(state, greyhaven_vale::content()).unwrap();
        let mut runtime = MatchRuntime::new_with_replay_capture(adapter, 30);
        let lease = runtime.admit(ReconnectToken([42; 16])).unwrap();
        let stored = (1..=40)
            .flat_map(|incident| {
                [
                    mmorpg_core::RewardKey::RaidParticipation { incident },
                    mmorpg_core::RewardKey::RaidDefence { incident },
                ]
            })
            .chain([mmorpg_core::RewardKey::Cache { cache: 1 }]);
        for key in stored {
            runtime
                .submit_host_input(
                    lease.player_id,
                    &ZoneGameServerAdapter::reward_receipt_input(key).unwrap(),
                )
                .unwrap();
        }
        let admission = ZoneGameServerAdapter::character_admission_input(&record()).unwrap();
        runtime
            .submit_host_input(lease.player_id, &admission)
            .unwrap();
        let snapshot = runtime.advance_tick().unwrap();
        let (zone, stored) =
            ZoneGameServerAdapter::decode_stored_zone(&snapshot.payload, greyhaven_vale::content())
                .unwrap();
        assert_eq!(stored.len(), 1, "the character is active");
        let history = zone.reward_history().unwrap();
        assert_eq!(
            history
                .players
                .values()
                .flatten()
                .copied()
                .collect::<Vec<_>>(),
            vec![mmorpg_core::RewardKey::Cache { cache: 1 }]
        );
    }

    #[test]
    fn invalid_or_duplicate_admission_preserves_existing_live_state() {
        let mut adapter =
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
        adapter.add_player(1).unwrap();
        adapter.add_player(2).unwrap();
        let mut invalid = record();
        invalid.level = 0;
        let before = adapter.snapshot().unwrap();
        let input = ZoneGameServerAdapter::character_admission_input(&invalid).unwrap();
        assert!(adapter.apply_host_input(1, &input).is_err());
        assert_eq!(adapter.snapshot().unwrap(), before);
        let record = record();
        let input = ZoneGameServerAdapter::character_admission_input(&record).unwrap();
        adapter.apply_host_input(1, &input).unwrap();
        assert_eq!(adapter.character_id(1), Some(&record.character_id));
        let before = adapter.snapshot().unwrap();
        assert!(adapter.apply_host_input(2, &input).is_err());
        assert_eq!(adapter.snapshot().unwrap(), before);
    }
    #[test]
    fn an_ended_session_stays_in_the_outbox_for_batched_commits_and_replay() {
        let content = greyhaven_vale::content;
        let mut runtime = MatchRuntime::new_with_replay_capture(
            ZoneGameServerAdapter::with_content(ZoneId::new(1), content()).unwrap(),
            20,
        );
        let lease = runtime.admit(ReconnectToken([3; 16])).unwrap();
        let record = record();
        let input = ZoneGameServerAdapter::character_admission_input(&record).unwrap();
        runtime.submit_host_input(lease.player_id, &input).unwrap();
        runtime.submit_host_input(lease.player_id, &[1, 2]).unwrap();
        let parked = runtime.advance_tick().unwrap();
        // The session ends after the parked tick; no later snapshot binds it.
        assert!(runtime.disconnect(lease.player_id, lease.connection_epoch));
        while runtime.simulation().character_id(lease.player_id).is_some() {
            runtime.advance_tick().unwrap();
        }
        let mut snapshot = runtime.advance_tick().unwrap();
        assert!(snapshot.payload.starts_with(b"MMOC\x03"));
        let (_, stored, outbox) =
            ZoneGameServerAdapter::decode_character_checkpoint(&snapshot.payload, &content())
                .unwrap();
        assert!(stored.is_empty());
        let [departure] = outbox.departures_after(parked.tick).collect::<Vec<_>>()[..] else {
            panic!("one departure after the parked tick");
        };
        assert_eq!(
            (departure.player, &departure.record, departure.transfer),
            (lease.player_id, &record, false)
        );
        assert!(outbox.departures_after(snapshot.tick).next().is_none());
        // Canonical adapter state: restore and replay rebuild it exactly.
        let mut restored = ZoneGameServerAdapter::with_content(ZoneId::new(1), content()).unwrap();
        restored.restore_checkpoint(&snapshot).unwrap();
        assert_eq!(restored.snapshot().unwrap(), snapshot);
        let verified = verify_replay(
            ZoneGameServerAdapter::with_content(ZoneId::new(1), content()).unwrap(),
            runtime.replay_log().unwrap(),
        )
        .unwrap();
        assert_eq!(verified.final_snapshot, snapshot);
        // It expires after the outbox's ticks; the checkpoint is plain canonical again.
        let departed = departure.tick;
        while runtime.simulation().current_tick() < departed + crate::outbox::OUTBOX_TICKS {
            snapshot = runtime.advance_tick().unwrap();
        }
        assert!(!snapshot.payload.starts_with(b"MMOC"));
    }

    #[test]
    fn logout_parks_the_exact_record_for_off_tick_commit_and_replay() {
        let mut runtime = MatchRuntime::new_with_replay_capture(
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap(),
            20,
        );
        let lease = runtime.admit(ReconnectToken([2; 16])).unwrap();
        let record = record();
        let input = ZoneGameServerAdapter::character_admission_input(&record).unwrap();
        runtime.submit_host_input(lease.player_id, &input).unwrap();
        let last_projection = runtime.snapshot_for(lease.player_id).unwrap();
        runtime.submit_host_input(lease.player_id, &[1, 2]).unwrap();
        // A heartbeat already in transit must not interrupt the pending logout.
        runtime
            .submit_command(
                lease.player_id,
                lease.connection_epoch,
                1,
                &mmorpg_protocol::encode_command(mmorpg_core::ZoneCommand::Move {
                    forward: 1,
                    strafe: 0,
                    facing: 0,
                }),
            )
            .unwrap();
        let snapshot = runtime.advance_tick().unwrap();
        // Storage may still be committing when the next transport snapshot runs.
        assert_eq!(
            runtime.snapshot_for(lease.player_id).unwrap(),
            last_projection
        );
        let stored = ZoneGameServerAdapter::stored_characters(
            &snapshot.payload,
            mmorpg_greyhaven::greyhaven_vale::content(),
        )
        .unwrap();
        assert_eq!(stored.len(), 1);
        assert!(stored[0].parked);
        assert_eq!(stored[0].record, record);
        let verified = verify_replay(
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap(),
            runtime.replay_log().unwrap(),
        )
        .unwrap();
        assert_eq!(verified.final_snapshot, snapshot);
    }
    #[test]
    fn canonical_checkpoint_restores_character_bindings_physics_and_parked_sessions() {
        let adapter = || {
            ZoneGameServerAdapter::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap()
        };
        let mut live = MatchRuntime::new_with_replay_capture(adapter(), 30);
        let lease = live.admit(ReconnectToken([1; 16])).unwrap();
        let input = ZoneGameServerAdapter::character_admission_input(&record()).unwrap();
        live.submit_host_input(lease.player_id, &input).unwrap();
        for _ in 0..5 {
            live.advance_tick().unwrap();
        }
        let image = live.checkpoint_replay().unwrap();
        let mut restored = MatchRuntime::restore_from_recovery(adapter(), image).unwrap();
        let resumed = restored
            .reconnect(ReconnectToken([1; 16]), ReconnectToken([2; 16]))
            .unwrap();
        let movement = mmorpg_protocol::encode_command(mmorpg_core::ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 16384,
        });
        live.submit_command(lease.player_id, lease.connection_epoch, 1, &movement)
            .unwrap();
        restored
            .submit_command(resumed.player_id, resumed.connection_epoch, 1, &movement)
            .unwrap();
        for _ in 0..3 {
            assert_eq!(
                live.advance_tick().unwrap(),
                restored.advance_tick().unwrap()
            );
        }
        live.submit_host_input(lease.player_id, &[1, 2]).unwrap();
        let snapshot = live.snapshot().unwrap();
        let mut parked = adapter();
        parked.restore_checkpoint(&snapshot).unwrap();
        assert_eq!(parked.snapshot().unwrap(), snapshot);
        assert!(parked.snapshot_for(lease.player_id).is_ok());
        assert_eq!(
            parked.character_id(lease.player_id),
            Some(&record().character_id)
        );

        // A well-hashed envelope still cannot change the authoritative tick/zone context.
        let before = parked.snapshot().unwrap();
        let wrong_tick =
            game_server::SimulationSnapshot::new(snapshot.tick + 1, snapshot.payload.clone());
        assert!(parked.restore_checkpoint(&wrong_tick).is_err());
        assert_eq!(parked.snapshot().unwrap(), before);
        let mut other_zone =
            ZoneGameServerAdapter::with_content(ZoneId::new(2), greyhaven_vale::content()).unwrap();
        assert!(other_zone.restore_checkpoint(&snapshot).is_err());
    }
}

#[cfg(test)]
mod direct_capture_tests {
    use super::*;
    use game_server::GameSimulation;
    use mmorpg_core::{ClassChoice, TransferId, WaystoneSet, ZoneCommand, waystone};
    use mmorpg_greyhaven::{SEAM_TEST_EAST, SEAM_TEST_WEST, seam_test};

    fn durable(player: u32, id: &str, at: Option<(f32, f32)>) -> CharacterRecord {
        let content = seam_test::west();
        let mut zone =
            ZoneSimulation::with_content(seam_test::WEST_ZONE, std::sync::Arc::clone(&content))
                .unwrap();
        zone.create_character(player, ClassChoice::from_appearance(4).unwrap())
            .unwrap();
        if let Some((x, z)) = at {
            let mut state = zone.snapshot().unwrap();
            let body = state
                .players
                .iter_mut()
                .find(|body| body.player_id == player)
                .unwrap();
            body.position = [x, 90.0, z];
            zone = ZoneSimulation::from_snapshot(state, content).unwrap();
        }
        let mut record = zone
            .capture_character(player, CharacterId::new(id).unwrap())
            .unwrap();
        record.waystones = WaystoneSet::from_ids([SEAM_TEST_WEST, SEAM_TEST_EAST]).unwrap();
        record
    }

    fn admit(adapter: &mut ZoneGameServerAdapter, player: u32, record: &CharacterRecord) {
        adapter.add_player(player).unwrap();
        let input = ZoneGameServerAdapter::character_admission_input(record).unwrap();
        adapter.apply_host_input(player, &input).unwrap();
    }

    fn view(stored: Vec<StoredCharacter>) -> Vec<(u32, bool, CharacterRecord)> {
        stored
            .into_iter()
            .map(|stored| (stored.player, stored.parked, stored.record))
            .collect()
    }

    /// #1004: routine saves read the live zone directly and must yield exactly
    /// the records the checkpoint restore path derives, for an active
    /// character, a parked logout and a character frozen for a handoff.
    #[test]
    fn direct_capture_matches_checkpoint_records_for_active_parked_and_departed() {
        let mut adapter =
            ZoneGameServerAdapter::with_content(seam_test::WEST_ZONE, seam_test::west()).unwrap();
        let stone = waystone(SEAM_TEST_WEST).unwrap().stone;
        let (x, z) = (stone[0] as f32, stone[1] as f32 + 300.0);
        admit(&mut adapter, 1, &durable(1, "active-hero", None));
        admit(&mut adapter, 2, &durable(2, "parked-hero", None));
        admit(&mut adapter, 3, &durable(3, "traveller", Some((x, z))));
        adapter.zone.enable_waystone_departures();
        let movement = mmorpg_protocol::encode_command(ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 0,
        });
        adapter.apply_command(1, 1, &movement).unwrap();
        let travel = mmorpg_protocol::encode_command(ZoneCommand::UseWaystone {
            waystone: SEAM_TEST_EAST,
        });
        adapter.apply_command(3, 1, &travel).unwrap();
        for _ in 0..3 {
            adapter.advance_tick().unwrap();
        }
        assert!(adapter.zone.departure(3).is_some(), "the traveller departs");
        adapter.apply_host_input(2, &[1, 2]).unwrap();
        adapter
            .apply_host_input(
                3,
                &crate::departures::freeze_input(TransferId::new(7).unwrap()),
            )
            .unwrap();
        adapter.advance_tick().unwrap();

        let direct = view(adapter.capture_stored_characters().unwrap());
        let restored = view(
            ZoneGameServerAdapter::stored_characters(
                &adapter.snapshot().unwrap().payload,
                seam_test::west(),
            )
            .unwrap(),
        );
        assert_eq!(direct, restored);
        let summary: Vec<_> = direct
            .iter()
            .map(|(player, parked, record)| (*player, *parked, record.character_id.as_str()))
            .collect();
        assert_eq!(
            summary,
            [(1, false, "active-hero"), (2, true, "parked-hero")],
            "the frozen traveller belongs to its handoff, not to routine saves"
        );
    }

    /// #1153: a logout pays the character's waiting zone payout into its parked record, and the
    /// payout's grant travels with that record through the character checkpoint, so it commits
    /// with it instead of being lost.
    #[test]
    fn a_logout_pays_the_waiting_payout_into_the_parked_record() {
        let mut adapter =
            ZoneGameServerAdapter::with_content(seam_test::WEST_ZONE, seam_test::west()).unwrap();
        admit(&mut adapter, 2, &durable(2, "parked-hero", None));
        let key = mmorpg_core::RewardKey::CartDefence { incident: 9 };
        let mut state = adapter.zone.snapshot().unwrap();
        let mut history = mmorpg_core::RewardHistory::new(4_096, 4).unwrap();
        history.deferred.insert(mmorpg_core::DeferredReward {
            since: 1,
            grant: mmorpg_core::RewardGrant { player: 2, key },
            payout: mmorpg_core::RewardPayout {
                experience: 0,
                copper: 7,
            },
        });
        state.rewards = Some(history);
        *adapter.zone =
            ZoneSimulation::from_snapshot(state, adapter.zone.content().clone()).unwrap();
        let before = adapter
            .zone
            .capture_character(2, CharacterId::new("parked-hero".to_owned()).unwrap())
            .unwrap()
            .copper;

        adapter.apply_host_input(2, &[1, 2]).unwrap();
        let parked = &adapter.parked_characters[&2];
        assert_eq!(parked.record.copper, before + 7);
        assert_eq!(parked.grants, [key]);
        assert!(
            adapter.zone.reward_history().unwrap().deferred.is_empty(),
            "nothing waits for a departed player"
        );
        let restored = ZoneGameServerAdapter::stored_characters(
            &adapter.snapshot().unwrap().payload,
            seam_test::west(),
        )
        .unwrap();
        let stored = restored.iter().find(|stored| stored.player == 2).unwrap();
        assert!(stored.parked);
        assert_eq!(stored.grants, [key]);
        assert_eq!(stored.record.copper, before + 7);
    }
}
