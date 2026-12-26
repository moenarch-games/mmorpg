//! The adapter from a zone simulation (`mmorpg-core`) into `game-server`, and the zone host
//! modes built on it (`mmorpg-zone-host`).
//!
//! `game-server` owns transport, sessions, ticks, reconnects and replay; this crate keeps the
//! MMO side of hosting thin: character admission and saves (development files, the local
//! world, or PostgreSQL durable persistence with its outbox), accounts and invitations,
//! cross-zone handoff on a trusted LAN, parties and private runs over
//! `mmorpg-control-plane`'s directories, authorized routing, operator visibility and opt-in
//! playtest diagnostics. Storage never owns game rules, and every gameplay outcome stays
//! `mmorpg-core`'s.
//!
//! `tests/dependency_boundary.rs` asserts the workspace's documented crate boundaries.
#![forbid(unsafe_code)]

pub mod accounts;
mod baselines;
mod character_admission;
mod claim_waits;
mod crash_point;
mod departures;
pub mod diagnostics;
pub use departures::{HandoffChannel, Redirect, arrival_input, freeze_input};
pub mod dedicated_world;
mod dev_characters;
mod dev_host;
pub mod durable_commit;
mod feedback;
mod fresh_characters;
pub mod guest_access;
pub mod hosted_access;
pub mod invitation;
pub mod lifecycle;
pub mod local_world;
pub mod operations;
pub mod outbox;
#[cfg(feature = "postgres")]
pub mod persistence;
pub mod routing;
pub mod settings;
pub mod shared_assets;
pub use dev_characters::{
    DevCharacterService, DevCharacterStorage, MAX_CONSECUTIVE_SAVE_FAILURES, SaveFailure,
    SaveReport,
};
pub use dev_host::{
    DevelopmentCharacterHostConfig, serve_development_character_host, serve_managed_character_host,
};
mod fenced_runtime;
pub mod handoff;
pub mod handoff_host;
pub mod handoff_schedule;
pub mod instance;
mod off_runtime;
pub mod party;
mod published;
pub mod transfer_link;
pub mod transit;
pub mod world_seed;
pub mod world_upgrade;
pub use fenced_runtime::{FencedRuntimeError, FencedZoneRuntime};

use game_server::{
    GameSimulation, HostError, MatchHost, MatchId, MatchIdError, MatchRuntime, SimulationError,
    SimulationSnapshot, SnapshotScope,
};
use std::sync::Arc;

use mmorpg_core::{MAX_PLAYERS_PER_ZONE, TICK_HZ, ZoneContent, ZoneId, ZoneSimulation};
use mmorpg_protocol::{
    SheetRevisions, decode_command_envelope, encode_canonical_snapshot, pack_projection_cached,
};

/// Sessions of one zone that may wait for a character claim at once, where claims are
/// required (#1141). Claims are unauthenticated; the bound keeps unclaimed connections
/// from filling a zone.
pub const MAX_UNCLAIMED_SESSIONS: usize = 32;
/// An unclaimed session leaves the zone this long (30 s) after it joined (#1141).
pub const CLAIM_TIMEOUT_TICKS: u64 = mmorpg_core::long_ticks_from_ms(30_000) as u64;

pub const PINNED_GAME_SERVER_REVISION: &str = "0817c9da548eeb44914a403f7515ab3bffdfbe47";
pub const PINNED_PHYSICS_ENGINE_REVISION: &str = "1b98f84d409796b2a15b84f3fa4ed7f03a11f8bd";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ZoneHostBuildError {
    Empty,
    DuplicateZone(ZoneId),
    MatchId(MatchIdError),
    Host(HostError),
    Content(mmorpg_core::ZoneError),
}

impl std::fmt::Display for ZoneHostBuildError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => formatter.write_str("zone host must contain at least one zone"),
            Self::DuplicateZone(zone_id) => {
                write!(
                    formatter,
                    "zone {} is configured more than once",
                    zone_id.get()
                )
            }
            Self::MatchId(error) => error.fmt(formatter),
            Self::Host(error) => error.fmt(formatter),
            Self::Content(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ZoneHostBuildError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::MatchId(error) => Some(error),
            Self::Host(error) => Some(error),
            Self::Content(error) => Some(error),
            Self::Empty | Self::DuplicateZone(_) => None,
        }
    }
}

pub struct ZoneGameServerAdapter {
    zone: published::PublishedZone,
    characters: std::collections::BTreeMap<game_server::PlayerId, mmorpg_core::CharacterId>,
    parked_characters:
        std::collections::BTreeMap<game_server::PlayerId, character_admission::ParkedCharacter>,
    character_ownership: Option<Arc<std::fs::File>>,
    requires_character_claims: bool,
    authority: Option<Arc<mmorpg_control_plane::LocalZonePermit>>,
    /// Sessions whose character left through a transfer (#145).
    departing: std::collections::BTreeMap<game_server::PlayerId, departures::Departing>,
    /// Players whose transfer was taken back: not offered again until they
    /// leave the crossing strip.
    held_back: std::collections::BTreeSet<game_server::PlayerId>,
    /// The sheet revisions each session last acknowledged (#544): a projection carries a
    /// sheet only while it differs. Transport state, rebuilt from replayed commands.
    sheet_acks: std::collections::BTreeMap<game_server::PlayerId, SheetRevisions>,
    /// Each session's last inventory sheet encoding, reused while unchanged (#1007). A
    /// publication cache only: dropped with the player and on restore, never replayed.
    sheet_encodings: std::sync::Mutex<
        std::collections::BTreeMap<game_server::PlayerId, mmorpg_protocol::SheetEncodingCache>,
    >,
    handoffs: Option<departures::HandoffChannel>,
    parties: Option<party::PartyChannel>,
    instances: Option<instance::InstanceChannel>,
    /// Players refused at a threshold: no new request until they leave its strip (#404).
    threshold_held: mmorpg_control_plane::instance::ThresholdHolds,
    /// Sessions still waiting to claim a character, with the tick they expire at
    /// (#1141). Only kept while claims are required; never canonical state.
    claim_deadlines: claim_waits::ClaimWaits,
    /// Sessions an operator asked to end at the next tick (#1358); live host state only.
    releases: Option<Arc<operations::ReleaseQueue>>,
    /// Restored sessions whose character moved on in the store after the snapshot the
    /// zone recovered from (ADR 0023): they end at the next tick, without a write. Live
    /// host state only; the journal records each removal.
    recovery_departures: std::collections::BTreeSet<game_server::PlayerId>,
    /// Recent grants and departures a batched durable commit must still see (#1449);
    /// canonical: part of the character checkpoint and rebuilt by replay.
    outbox: outbox::DurableOutbox,
    /// Events and chat of ticks no projection carried (#1449); transport state only, like
    /// the sheet encodings.
    feedback: std::sync::Mutex<feedback::Feedback>,
    /// The host's opt-in playtest diagnostics (#1496): numeric work counters only, never
    /// canonical, replayed or projected.
    diagnostics: Option<Arc<diagnostics::ZoneDiagnostics>>,
}

impl ZoneGameServerAdapter {
    /// Attach before placing the runtime into a serving host. Offline replay
    /// validation can use a fresh unguarded adapter; this live capability is
    /// never serialized into canonical state or recorded as a gameplay input.
    pub fn with_authority(
        mut self,
        permit: Arc<mmorpg_control_plane::LocalZonePermit>,
    ) -> Result<Self, SimulationError> {
        permit
            .ensure_current(self.zone.zone_id())
            .map_err(|error| SimulationError::new(error.to_string()))?;
        self.authority = Some(permit);
        Ok(self)
    }
    pub fn require_durable_character_claims(&mut self) {
        self.requires_character_claims = true;
        self.reset_claim_deadlines();
    }
    /// Every session in the zone without a character waits for its claim from now on.
    fn reset_claim_deadlines(&mut self) {
        self.claim_deadlines.clear();
        if !self.requires_character_claims {
            return;
        }
        let deadline = self.zone.current_tick() + CLAIM_TIMEOUT_TICKS;
        let waiting: Vec<_> = self
            .zone
            .player_ids()
            .filter(|player| {
                !self.characters.contains_key(player) && !self.departing.contains_key(player)
            })
            .collect();
        for player in waiting {
            self.claim_deadlines.insert(player, deadline);
        }
    }
    /// Lets an operator end sessions of this zone at its next tick (#1358): the runtime
    /// removes each requested player as an expired admission, which its journal records.
    pub fn attach_releases(&mut self, releases: Arc<operations::ReleaseQueue>) {
        self.releases = Some(releases);
    }
    /// Ends `players`' sessions at the zone's first tick after a recovery (ADR 0023): the
    /// runtime removes each as an expired admission, which its journal records, so the
    /// departure replays like any other. Their characters' stores already moved on.
    pub fn end_sessions_on_recovery(&mut self, players: &[game_server::PlayerId]) {
        self.recovery_departures.extend(players.iter().copied());
    }
    /// Adds this zone's tick and projection work to `diagnostics` (#1496). Diagnostic
    /// counters only: they change no outcome, replay or projection.
    pub fn attach_diagnostics(&mut self, diagnostics: Arc<diagnostics::ZoneDiagnostics>) {
        self.diagnostics = Some(diagnostics);
    }
    /// Claim-wait entries the per-tick expiry has visited since creation (#1141): one per
    /// expired session, none on a tick where no wait ends. A work counter.
    #[must_use]
    pub fn claim_expiry_visits(&self) -> u64 {
        self.claim_deadlines.visits()
    }
    fn ensure_authority(&self) -> Result<(), SimulationError> {
        if let Some(permit) = &self.authority {
            permit
                .ensure_current(self.zone.zone_id())
                .map_err(|error| SimulationError::new(error.to_string()))?;
        }
        Ok(())
    }
    fn sheet_encodings_mut(
        &mut self,
    ) -> &mut std::collections::BTreeMap<game_server::PlayerId, mmorpg_protocol::SheetEncodingCache>
    {
        self.sheet_encodings
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn feedback_mut(&mut self) -> &mut feedback::Feedback {
        self.feedback
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn remove_bound_player(&mut self, player_id: game_server::PlayerId) -> bool {
        self.note_departure(player_id);
        self.feedback_mut().remove(player_id);
        self.claim_deadlines.remove(&player_id);
        self.recovery_departures.remove(&player_id);
        if let Some(releases) = &self.releases {
            releases.settled(player_id);
        }
        self.characters.remove(&player_id);
        self.held_back.remove(&player_id);
        self.threshold_held.release(player_id);
        self.sheet_acks.remove(&player_id);
        self.sheet_encodings_mut().remove(&player_id);
        self.departing.remove(&player_id).is_some()
            || self.parked_characters.remove(&player_id).is_some()
            || self.zone.remove_player(player_id)
    }

    #[must_use]
    pub fn new(zone_id: ZoneId) -> Self {
        Self {
            zone: ZoneSimulation::new(zone_id).into(),
            characters: Default::default(),
            parked_characters: Default::default(),
            character_ownership: None,
            requires_character_claims: false,
            authority: None,
            departing: Default::default(),
            held_back: Default::default(),
            sheet_acks: Default::default(),
            sheet_encodings: Default::default(),
            handoffs: None,
            parties: None,
            instances: None,
            threshold_held: Default::default(),
            claim_deadlines: Default::default(),
            releases: None,
            recovery_departures: Default::default(),
            diagnostics: None,
            outbox: Default::default(),
            feedback: Default::default(),
        }
    }

    /// A zone of the given content without a world seed (the content seed alone). Recovery
    /// replays onto a fresh adapter built with the same content.
    pub fn with_content(
        zone_id: ZoneId,
        content: Arc<ZoneContent>,
    ) -> Result<Self, mmorpg_core::ZoneError> {
        Self::with_world_seed(zone_id, content, 0)
    }

    /// A zone of the given content in a world with the host's secret `world_seed` (#1111;
    /// see [`crate::world_seed`]). Recovery that replays from genesis builds its fresh adapter with
    /// the same seed; recovery from a canonical baseline takes the seed from the baseline.
    pub fn with_world_seed(
        zone_id: ZoneId,
        content: Arc<ZoneContent>,
        world_seed: u64,
    ) -> Result<Self, mmorpg_core::ZoneError> {
        Ok(Self {
            zone: ZoneSimulation::with_world_seed(zone_id, content, world_seed)?.into(),
            characters: Default::default(),
            parked_characters: Default::default(),
            character_ownership: None,
            requires_character_claims: false,
            authority: None,
            departing: Default::default(),
            held_back: Default::default(),
            sheet_acks: Default::default(),
            sheet_encodings: Default::default(),
            handoffs: None,
            parties: None,
            instances: None,
            threshold_held: Default::default(),
            claim_deadlines: Default::default(),
            releases: None,
            recovery_departures: Default::default(),
            diagnostics: None,
            outbox: Default::default(),
            feedback: Default::default(),
        })
    }

    #[must_use]
    pub fn zone(&self) -> &ZoneSimulation {
        &self.zone
    }

    pub fn zone_mut(&mut self) -> &mut ZoneSimulation {
        &mut self.zone
    }

    #[must_use]
    pub fn into_zone(self) -> ZoneSimulation {
        self.zone.into_zone()
    }
}

pub fn zone_match_id(zone_id: ZoneId) -> Result<MatchId, MatchIdError> {
    MatchId::new(format!("zone-{}", zone_id.get()))
}

/// The zone a [`zone_match_id`] names (#1275): its inverse, refusing any other match id.
pub fn match_zone(id: &MatchId) -> Result<ZoneId, String> {
    id.as_str()
        .strip_prefix("zone-")
        .ok_or("not a zone match")?
        .parse::<u32>()
        .map(ZoneId::new)
        .map_err(|error| error.to_string())
}

/// The class and character a session's character claim names (#1275): the class appearance
/// byte, then the character id in UTF-8.
pub(crate) fn decode_character_claim(
    payload: &[u8],
) -> Result<(mmorpg_core::ClassChoice, mmorpg_core::CharacterId), String> {
    let (&appearance, raw_id) = payload.split_first().ok_or("missing character claim")?;
    let class = mmorpg_core::ClassChoice::from_appearance(u32::from(appearance))
        .ok_or("invalid character class")?;
    let id = std::str::from_utf8(raw_id).map_err(|error| error.to_string())?;
    let character =
        mmorpg_core::CharacterId::new(id.to_owned()).map_err(|error| error.to_string())?;
    Ok((class, character))
}

pub fn build_zone_host(
    zone_ids: impl IntoIterator<Item = ZoneId>,
    reconnect_grace_ticks: u64,
) -> Result<MatchHost<ZoneGameServerAdapter>, ZoneHostBuildError> {
    let matches = build_zone_matches(zone_ids)?;
    let mut host = MatchHost::new(matches.len()).map_err(ZoneHostBuildError::Host)?;
    for (match_id, simulation) in matches {
        let runtime = MatchRuntime::new(simulation, reconnect_grace_ticks);
        host.insert(match_id, runtime).map_err(|failure| {
            let (error, _, _) = failure.into_parts();
            ZoneHostBuildError::Host(error)
        })?;
    }
    Ok(host)
}

pub fn build_zone_matches(
    zone_ids: impl IntoIterator<Item = ZoneId>,
) -> Result<Vec<(MatchId, ZoneGameServerAdapter)>, ZoneHostBuildError> {
    build_zone_matches_in_world(zone_ids, 0)
}

/// [`build_zone_matches`] in a world with the host's secret `world_seed` (#1111).
pub fn build_zone_matches_in_world(
    zone_ids: impl IntoIterator<Item = ZoneId>,
    world_seed: u64,
) -> Result<Vec<(MatchId, ZoneGameServerAdapter)>, ZoneHostBuildError> {
    let zone_ids = zone_ids.into_iter().collect::<Vec<_>>();
    if zone_ids.is_empty() {
        return Err(ZoneHostBuildError::Empty);
    }

    let mut ordered = zone_ids.clone();
    ordered.sort_unstable();
    if let Some(duplicate) = ordered.windows(2).find_map(|pair| {
        let [left, right] = pair else {
            return None;
        };
        (left == right).then_some(*left)
    }) {
        return Err(ZoneHostBuildError::DuplicateZone(duplicate));
    }

    zone_ids
        .into_iter()
        .map(|zone_id| {
            let match_id = zone_match_id(zone_id).map_err(ZoneHostBuildError::MatchId)?;
            let simulation = ZoneGameServerAdapter::with_world_seed(
                zone_id,
                mmorpg_greyhaven::content_for_zone(zone_id),
                world_seed,
            )
            .map_err(ZoneHostBuildError::Content)?;
            Ok((match_id, simulation))
        })
        .collect()
}

impl GameSimulation for ZoneGameServerAdapter {
    fn tick_hz(&self) -> u16 {
        TICK_HZ
    }

    fn max_players(&self) -> usize {
        MAX_PLAYERS_PER_ZONE
    }

    fn current_tick(&self) -> u64 {
        self.zone.current_tick()
    }

    fn add_player(&mut self, player_id: game_server::PlayerId) -> Result<(), SimulationError> {
        self.ensure_authority()?;
        if self.requires_character_claims && self.claim_deadlines.len() >= MAX_UNCLAIMED_SESSIONS {
            return Err(SimulationError::new(
                "too many sessions are waiting to claim a character",
            ));
        }
        self.zone.add_player(player_id).map_err(map_zone_error)?;
        if self.requires_character_claims {
            self.claim_deadlines
                .insert(player_id, self.zone.current_tick() + CLAIM_TIMEOUT_TICKS);
        }
        Ok(())
    }

    fn remove_player(&mut self, player_id: game_server::PlayerId) -> bool {
        if self.ensure_authority().is_err() {
            return false;
        }
        self.remove_bound_player(player_id)
    }

    fn try_remove_player(
        &mut self,
        player_id: game_server::PlayerId,
    ) -> Result<bool, SimulationError> {
        self.ensure_authority()?;
        Ok(self.remove_bound_player(player_id))
    }

    fn apply_command(
        &mut self,
        player_id: game_server::PlayerId,
        sequence: u32,
        payload: &[u8],
    ) -> Result<(), SimulationError> {
        self.ensure_authority()?;
        if self.requires_character_claims
            && !self.characters.contains_key(&player_id)
            && !self.departing.contains_key(&player_id)
        {
            return Err(SimulationError::new(
                "claim a durable character before gameplay",
            ));
        }
        let envelope = decode_command_envelope(payload).map_err(map_protocol_error)?;
        if self.parked_characters.contains_key(&player_id)
            || self.departing.contains_key(&player_id)
        {
            // Ignore in-flight gameplay after logout without interrupting its reply.
            return Ok(());
        }
        match envelope.observed {
            Some(observed) => {
                self.zone
                    .apply_observed_command(player_id, sequence, envelope.command, observed)
            }
            None => self
                .zone
                .apply_command(player_id, sequence, envelope.command),
        }
        .map_err(map_zone_error)?;
        // Only an applied command counts, so replay rebuilds the same acknowledgements.
        if let Some(sheets) = envelope.sheets {
            self.sheet_acks.insert(player_id, sheets);
        }
        Ok(())
    }

    fn apply_host_input(
        &mut self,
        player_id: game_server::PlayerId,
        payload: &[u8],
    ) -> Result<(), SimulationError> {
        self.ensure_authority()?;
        if self.apply_transfer_input(player_id, payload)?
            || self.apply_party_input(player_id, payload)?
            || self.apply_instance_input(player_id, payload)?
        {
            return Ok(());
        }
        self.admit_stored_character(player_id, payload)
    }

    fn advance_tick(&mut self) -> Result<(), SimulationError> {
        self.ensure_authority()?;
        // The ending tick's feedback, for players it was not projected for (#1449).
        self.feedback
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keep_unprojected(&self.zone);
        self.zone.advance_tick().map_err(map_zone_error)?;
        if let Some(diagnostics) = &self.diagnostics {
            diagnostics.record_tick(
                diagnostics::TickReading::of(&self.zone),
                &mut diagnostics::DiagnosticsWork::default(),
            );
        }
        self.note_tick_grants();
        self.exchange_departures();
        self.publish_parties();
        self.publish_instances();
        Ok(())
    }

    fn restore_checkpoint(
        &mut self,
        checkpoint: &SimulationSnapshot,
    ) -> Result<(), SimulationError> {
        self.ensure_authority()?;
        self.sheet_encodings_mut().clear();
        self.feedback_mut().clear();
        self.restore_character_checkpoint(checkpoint)?;
        self.reset_claim_deadlines();
        Ok(())
    }

    /// Sessions that did not claim a character within [`CLAIM_TIMEOUT_TICKS`] (#1141);
    /// the runtime removes them and closes their connections. Visits only those.
    fn expired_admissions(&self) -> Vec<game_server::PlayerId> {
        let mut expired = self.claim_deadlines.expired(self.zone.current_tick());
        expired.extend(self.recovery_departures.iter().copied());
        // Sessions an operator released (#1358); one atomic load when there are none.
        if let Some(releases) = &self.releases {
            expired.extend(releases.due());
        }
        expired
    }

    fn snapshot_scope(&self) -> SnapshotScope {
        SnapshotScope::PlayerScoped
    }

    fn snapshot(&self) -> Result<SimulationSnapshot, SimulationError> {
        self.ensure_authority()?;
        let snapshot = self.zone.snapshot().map_err(map_zone_error)?;
        let canonical = encode_canonical_snapshot(&snapshot).map_err(map_protocol_error)?;
        let payload = self.character_snapshot(canonical)?;
        Ok(SimulationSnapshot::new(snapshot.tick, payload))
    }

    fn snapshot_for(
        &self,
        player_id: game_server::PlayerId,
    ) -> Result<SimulationSnapshot, SimulationError> {
        self.project_viewer(player_id, None)
    }

    fn snapshot_for_with_context(
        &self,
        player_id: game_server::PlayerId,
        context: game_server::PlayerSnapshotContext<'_>,
    ) -> Result<SimulationSnapshot, SimulationError> {
        self.project_viewer(player_id, Some(context))
    }
}

impl ZoneGameServerAdapter {
    fn project_viewer(
        &self,
        player_id: game_server::PlayerId,
        context: Option<game_server::PlayerSnapshotContext<'_>>,
    ) -> Result<SimulationSnapshot, SimulationError> {
        self.ensure_authority()?;
        if let Some(parked) = self.parked_characters.get(&player_id) {
            return Ok(parked.projection.clone());
        }
        if let Some(departing) = self.departing.get(&player_id) {
            return self.departing_projection(departing);
        }
        let acknowledged = self.sheet_acks.get(&player_id).copied().unwrap_or_default();
        let mut caches = self
            .sheet_encodings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cache = caches.entry(player_id).or_default();
        // Sheets whose stamps the cache holds are neither built nor encoded again (#1056), and
        // the units' records are shared with the round's other viewers (#1883).
        let mut projection = self
            .zone
            .project(player_id, &cache.held())
            .map_err(map_zone_error)?;
        if let Some(context) = context
            && let Some(mmorpg_core::EntityRef::Creature(target)) =
                projection.snapshot.viewer.target
            && projection.snapshot.viewer.training.is_none()
            && projection
                .snapshot
                .entities
                .iter()
                .any(|entity| entity.entity() == mmorpg_core::EntityRef::Creature(target))
        {
            projection.snapshot.viewer.claimed_encounter =
                self.zone
                    .observable_claim(player_id, target, |participant| {
                        context.is_connected(participant)
                            && !self.parked_characters.contains_key(&participant)
                            && !self.departing.contains_key(&participant)
                    });
        }
        // Feedback of earlier ticks no projection carried goes first (#1449).
        self.feedback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .carry(player_id, &mut projection);
        // Budget-driven packing: entities beyond one datagram are omitted by
        // relevance priority, never truncated by transport.
        let payload = pack_projection_cached(&projection, acknowledged, cache)
            .map_err(map_protocol_error)?
            .payload;
        if let Some(diagnostics) = &self.diagnostics {
            diagnostics.record_projection(
                diagnostics::ProjectionReading {
                    candidates_tested: projection.stats.candidates_tested,
                    relevant: projection.stats.relevant,
                    entity_records: projection.work.entity_records_built,
                    payload_bytes: payload.len(),
                },
                &mut diagnostics::DiagnosticsWork::default(),
            );
        }
        Ok(SimulationSnapshot::new(projection.snapshot.tick, payload))
    }
}

fn map_zone_error(error: mmorpg_core::ZoneError) -> SimulationError {
    SimulationError::new(error.to_string())
}

fn map_protocol_error(error: mmorpg_protocol::ProtocolError) -> SimulationError {
    SimulationError::new(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_server::{MatchRuntime, RECONNECT_TOKEN_BYTES, ReconnectToken};
    use mmorpg_core::ZoneCommand;
    use mmorpg_protocol::{decode_canonical_snapshot, decode_snapshot, encode_command};

    /// Forward-movement headings: yaw 0 faces +Z, a quarter turn faces +X.
    const EAST: u16 = mmorpg_core::trig::YAW_QUARTER_TURN;
    const SOUTH: u16 = 2 * mmorpg_core::trig::YAW_QUARTER_TURN;

    fn run(facing: u16) -> ZoneCommand {
        ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing,
        }
    }

    #[test]
    fn revoked_permit_rejects_simulation_mutation_and_projection() {
        let zone = ZoneId::new(7);
        let lease = mmorpg_control_plane::ZoneLease {
            zone_id: zone,
            host_id: mmorpg_control_plane::HostId::new("permit-adapter").unwrap(),
            epoch: 1,
            expires_at_tick: 100,
        };
        let permit = Arc::new(
            mmorpg_control_plane::LocalZonePermit::from_confirmed_lease(
                lease,
                std::time::Instant::now(),
                std::time::Duration::from_secs(60),
            )
            .unwrap(),
        );
        let mut adapter = ZoneGameServerAdapter::new(zone);
        adapter.add_player(1).unwrap();
        let before = adapter.zone.snapshot().unwrap();
        let mut adapter = adapter.with_authority(Arc::clone(&permit)).unwrap();
        permit.revoke().unwrap();
        assert!(adapter.add_player(2).is_err());
        assert!(adapter.try_remove_player(1).is_err());
        assert!(!adapter.remove_player(1));
        assert!(
            adapter
                .apply_command(1, 1, &encode_command(run(EAST)))
                .is_err()
        );
        assert!(adapter.apply_host_input(1, &[1, 2]).is_err());
        assert!(adapter.advance_tick().is_err());
        assert!(adapter.snapshot().is_err());
        assert!(adapter.snapshot_for(1).is_err());
        assert_eq!(adapter.zone.snapshot().unwrap(), before);
    }

    #[test]
    fn zones_map_to_stable_route_safe_match_ids() {
        assert_eq!(zone_match_id(ZoneId::new(42)).unwrap().as_str(), "zone-42");
    }

    #[test]
    fn adapter_keeps_canonical_and_player_scoped_snapshots_separate() {
        mmorpg_greyhaven::install();
        let mut adapter = ZoneGameServerAdapter::new(ZoneId::new(7));
        // One default spawn row: player 24 stands beyond player 1's 45 m radius.
        for player_id in 1..=24 {
            adapter.add_player(player_id).unwrap();
        }
        adapter.zone_mut().apply_command(1, 9, run(EAST)).unwrap();

        let canonical = decode_canonical_snapshot(&adapter.snapshot().unwrap().payload).unwrap();
        let projected = decode_snapshot(&adapter.snapshot_for(1).unwrap().payload).unwrap();

        assert_eq!(adapter.snapshot_scope(), SnapshotScope::PlayerScoped);
        assert_eq!(canonical.players.len(), 24);
        assert_eq!(canonical.players[0].forward, 1);
        assert_eq!(canonical.players[0].facing, EAST);
        assert_eq!(canonical.players[0].last_sequence, 9);
        assert_eq!(projected.viewer_id, 1);
        assert_eq!(projected.acknowledged_sequence, 9);
        assert_eq!(projected.entities.len(), 23);
        assert_eq!(projected.entities[0].id, 1);
        assert_eq!(projected.entities[0].facing, EAST);
        assert!(projected.entities.iter().all(|entity| entity.id != 24));
    }

    #[test]
    fn shared_game_server_runtime_drives_the_same_zone_authority() {
        mmorpg_greyhaven::install();
        let adapter = ZoneGameServerAdapter::new(ZoneId::new(9));
        let mut runtime = MatchRuntime::new(adapter, 120);
        let lease = runtime
            .admit(ReconnectToken([7; RECONNECT_TOKEN_BYTES]))
            .unwrap();
        let payload = encode_command(run(EAST));

        runtime
            .submit_command(lease.player_id, lease.connection_epoch, 1, &payload)
            .unwrap();
        for _ in 0..5 {
            runtime.advance_tick().unwrap();
        }
        runtime
            .submit_command(
                lease.player_id,
                lease.connection_epoch,
                2,
                &encode_command(ZoneCommand::Jump),
            )
            .unwrap();
        assert!(
            runtime
                .submit_command(lease.player_id, lease.connection_epoch, 3, &[1, 1, 1, 0])
                .is_err(),
            "legacy command wire version is rejected"
        );

        let snapshot =
            decode_snapshot(&runtime.snapshot_for(lease.player_id).unwrap().payload).unwrap();
        assert_eq!(snapshot.zone_id, ZoneId::new(9));
        assert_eq!(snapshot.tick, 5);
        assert_eq!(snapshot.viewer_id, lease.player_id);
        assert_eq!(snapshot.entities.len(), 1);
        assert!(snapshot.entities[0].position[0] > 0);
    }

    #[test]
    fn game_server_recovery_restores_zone_and_reconnect_state() {
        mmorpg_greyhaven::install();
        let zone_id = ZoneId::new(9);
        let previous_token = ReconnectToken([7; RECONNECT_TOKEN_BYTES]);
        let replacement_token = ReconnectToken([8; RECONNECT_TOKEN_BYTES]);
        let mut runtime =
            MatchRuntime::new_with_replay_capture(ZoneGameServerAdapter::new(zone_id), 120);
        let lease = runtime.admit(previous_token).unwrap();
        let payload = encode_command(run(EAST));

        runtime
            .submit_command(lease.player_id, lease.connection_epoch, 9, &payload)
            .unwrap();
        for _ in 0..5 {
            runtime.advance_tick().unwrap();
        }
        assert!(runtime.disconnect(lease.player_id, lease.connection_epoch));
        runtime.freeze_for_recovery();

        let image = runtime.recovery_image().unwrap();
        let mut restored =
            MatchRuntime::restore_from_recovery(ZoneGameServerAdapter::new(zone_id), image)
                .unwrap();
        let snapshot = decode_canonical_snapshot(&restored.snapshot().unwrap().payload).unwrap();
        let reconnected = restored
            .reconnect(previous_token, replacement_token)
            .unwrap();

        assert_eq!(snapshot.zone_id, zone_id);
        assert_eq!(snapshot.tick, 5);
        assert_eq!(snapshot.players[0].last_sequence, 9);
        assert!(snapshot.players[0].position[0] > 0.0);
        assert_eq!(reconnected.player_id, lease.player_id);
        assert_eq!(reconnected.connection_epoch, lease.connection_epoch + 1);
    }

    #[test]
    fn recovery_replays_combat_intents_onto_the_hosted_content() {
        use mmorpg_core::{EntityRef, NpcId};
        let zone_id = ZoneId::new(1);
        // On the instant walk (#1763): the swing pressed with the first step is a running strike
        // only when that step is already at a run.
        let content = std::sync::Arc::new(
            (*mmorpg_greyhaven::greyhaven_vale::content())
                .clone()
                .with_movement_feel(mmorpg_core::WalkFeel::INSTANT),
        );
        let hosted = || {
            ZoneGameServerAdapter::with_content(zone_id, std::sync::Arc::clone(&content)).unwrap()
        };
        let token = ReconnectToken([3; RECONNECT_TOKEN_BYTES]);
        let mut runtime = MatchRuntime::new_with_replay_capture(hosted(), 120);
        let lease = runtime.admit(token).unwrap();
        // The marshal stands beside the plaza; a swing never hits an NPC: the running strike
        // begins (#885) and whiffs with events, not a session error.
        let marshal = EntityRef::Npc(NpcId::new(1));
        for (sequence, command) in [
            ZoneCommand::SelectTarget(Some(marshal)),
            ZoneCommand::Swing {
                facing: 0,
                aim: None,
            },
            run(SOUTH),
        ]
        .into_iter()
        .enumerate()
        {
            runtime
                .submit_command(
                    lease.player_id,
                    lease.connection_epoch,
                    u32::try_from(sequence).unwrap() + 1,
                    &encode_command(command),
                )
                .unwrap();
        }
        runtime.advance_tick().unwrap();
        let projection =
            decode_snapshot(&runtime.snapshot_for(lease.player_id).unwrap().payload).unwrap();
        assert_eq!(projection.viewer.target, Some(marshal));
        assert_eq!(
            projection.events,
            [mmorpg_core::ZoneEvent::StrikeBegan {
                source: EntityRef::Player(lease.player_id),
                family: mmorpg_core::WeaponFamily::Unarmed,
                variant: mmorpg_core::StrikeVariant::Running,
                contact: mmorpg_core::FamilyMelee::of(mmorpg_core::WeaponFamily::Unarmed)
                    .running
                    .contact_ticks,
                aim: None,
            }]
        );
        for _ in 0..90 {
            runtime.advance_tick().unwrap();
        }
        runtime.freeze_for_recovery();
        let expected = runtime.snapshot().unwrap().payload;
        let image = runtime.recovery_image().unwrap();
        let restored = MatchRuntime::restore_from_recovery(hosted(), image).unwrap();
        assert_eq!(restored.snapshot().unwrap().payload, expected);
        let canonical = decode_canonical_snapshot(&expected).unwrap();
        assert_eq!(
            canonical.creatures.len(),
            mmorpg_greyhaven::greyhaven_vale::content()
                .creature_spawns()
                .len(),
            "the vale's creatures are hosted"
        );
        assert_eq!(canonical.content_revision, content.revision());
    }

    #[test]
    fn host_rejects_empty_and_duplicate_zone_sets() {
        assert_eq!(
            build_zone_host([], 120).err(),
            Some(ZoneHostBuildError::Empty)
        );
        assert_eq!(
            build_zone_host([ZoneId::new(4), ZoneId::new(4)], 120).err(),
            Some(ZoneHostBuildError::DuplicateZone(ZoneId::new(4)))
        );
    }

    #[test]
    fn one_host_advances_zones_independently() {
        let first_zone = ZoneId::new(10);
        let second_zone = ZoneId::new(11);
        let first_match = zone_match_id(first_zone).unwrap();
        let second_match = zone_match_id(second_zone).unwrap();
        let mut host = build_zone_host([first_zone, second_zone], 120).unwrap();

        let first_lease = host
            .with_runtime_mut(&first_match, |runtime| {
                runtime.admit(ReconnectToken([1; RECONNECT_TOKEN_BYTES]))
            })
            .unwrap()
            .unwrap();
        let second_lease = host
            .with_runtime_mut(&second_match, |runtime| {
                runtime.admit(ReconnectToken([2; RECONNECT_TOKEN_BYTES]))
            })
            .unwrap()
            .unwrap();

        let first_command = encode_command(run(EAST));
        let second_command = encode_command(run(SOUTH));
        host.with_runtime_mut(&first_match, |runtime| {
            runtime.submit_command(
                first_lease.player_id,
                first_lease.connection_epoch,
                1,
                &first_command,
            )
        })
        .unwrap()
        .unwrap();
        host.with_runtime_mut(&second_match, |runtime| {
            runtime.submit_command(
                second_lease.player_id,
                second_lease.connection_epoch,
                1,
                &second_command,
            )
        })
        .unwrap()
        .unwrap();

        for _ in 0..3 {
            host.with_runtime_mut(&first_match, MatchRuntime::advance_tick)
                .unwrap()
                .unwrap();
        }
        host.with_runtime_mut(&second_match, MatchRuntime::advance_tick)
            .unwrap()
            .unwrap();

        let first_snapshot = host
            .with_runtime_mut(&first_match, |runtime| {
                runtime.snapshot_for(first_lease.player_id)
            })
            .unwrap()
            .unwrap();
        let second_snapshot = host
            .with_runtime_mut(&second_match, |runtime| {
                runtime.snapshot_for(second_lease.player_id)
            })
            .unwrap()
            .unwrap();
        let first_snapshot = decode_snapshot(&first_snapshot.payload).unwrap();
        let second_snapshot = decode_snapshot(&second_snapshot.payload).unwrap();

        // Each first player starts on spawn slot 0 of the hosted vale, and runs up the movement
        // feel's start ramp (#1763): `ticks` of it from `from`, rounded to the wire's whole units.
        let [spawn_x, spawn_z] = mmorpg_greyhaven::greyhaven_vale::SPAWN_GRID.origin;
        let ramp = |from: i32, ticks: u32, sign: f32| {
            let feel = mmorpg_greyhaven::greyhaven_vale::content().movement_feel();
            let run = mmorpg_core::RUN_SPEED_SUBUNITS_PER_TICK;
            let mut drive = [0, 0];
            let mut covered = 0;
            for _ in 0..ticks {
                drive = mmorpg_core::feel::drive(feel, run, drive, [run, 0], true);
                covered += drive[0];
            }
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let at = (from as f32
                + sign * covered as f32 / mmorpg_core::physics::SUBUNITS_PER_UNIT as f32)
                .round() as i32;
            at
        };
        assert_eq!(first_snapshot.zone_id, first_zone);
        assert_eq!(first_snapshot.tick, 3);
        assert_eq!(
            first_snapshot.entities[0].position,
            [ramp(spawn_x, 3, 1.0), 90, spawn_z]
        );
        assert_eq!(second_snapshot.zone_id, second_zone);
        assert_eq!(second_snapshot.tick, 1);
        assert_eq!(
            second_snapshot.entities[0].position,
            [spawn_x, 90, ramp(spawn_z, 1, -1.0)]
        );
    }

    #[test]
    fn a_world_seed_stays_out_of_projections_and_replays_only_onto_its_world() {
        const SEED: u64 = 0x5eed_c0de_1111_f00d;
        let zone_id = ZoneId::new(1);
        let hosted = |seed| {
            ZoneGameServerAdapter::with_world_seed(
                zone_id,
                mmorpg_greyhaven::greyhaven_vale::content(),
                seed,
            )
            .unwrap()
        };
        let mut runtime = MatchRuntime::new_with_replay_capture(hosted(SEED), 120);
        let lease = runtime
            .admit(ReconnectToken([5; RECONNECT_TOKEN_BYTES]))
            .unwrap();
        for _ in 0..30 {
            runtime.advance_tick().unwrap();
        }
        let canonical = runtime.snapshot().unwrap().payload;
        assert_eq!(
            decode_canonical_snapshot(&canonical).unwrap().world_seed,
            SEED
        );
        // The player's projection, with its observations, never carries the seed.
        let projection = runtime.snapshot_for(lease.player_id).unwrap().payload;
        for bytes in [SEED.to_be_bytes(), SEED.to_le_bytes()] {
            assert!(!projection.windows(8).any(|window| window == bytes));
        }
        // Replay from genesis reproduces the world only on an adapter of the same seed.
        runtime.freeze_for_recovery();
        let image = runtime.recovery_image().unwrap();
        assert!(MatchRuntime::restore_from_recovery(hosted(0), image.clone()).is_err());
        let restored = MatchRuntime::restore_from_recovery(hosted(SEED), image).unwrap();
        assert_eq!(restored.snapshot().unwrap().payload, canonical);
    }
}
