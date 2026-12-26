//! Synchronous PostgreSQL composition; callers run this on owned blocking workers.
//! Epoch installation belongs to a separately privileged coordinator, after an
//! actual grant/confirmed retirement. This module never chooses a zone owner.
use super::{CharacterWrite, GrantId, TickTransfers, replication::ReplicaBarrier};
#[cfg(test)]
use game_server::SnapshotCommitBatch;
use game_server::{
    ReconnectToken, RecoverableSession, RecoveryImage, ReplayLog, SessionRecoverySnapshot,
};
use mmorpg_characters::{
    CharacterStore, PostgresEntries, StoreError, postgres::PostgresTransactionEntries,
};
use mmorpg_control_plane::ZoneLease;
use mmorpg_core::CharacterId;
use postgres::{Client, Row, Transaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(crate) const SCHEMA_VERSION: i32 = 3;
/// The journal schema's migrations in order; version `n` is the `n`-th entry.
const MIGRATIONS: [&str; 3] = [
    include_str!("../../migrations/0001_journal.sql"),
    // #1358: the operator audit (ADR 0016).
    include_str!("../../migrations/0002_operator_audit.sql"),
    // #1356: the route service's character reads (ADR 0018).
    include_str!("../../migrations/0003_route_reads.sql"),
];

/// The receipts `reward_receipts` reads: this zone's from the asked lives on, of the world's
/// finite loot and of this character, and this character's that no creature dropped.
///
/// Receipts are kept for as long as the world, so each creature's are looked up by its life in
/// the source indexes: as one condition over the table, every claim compared every receipt of
/// the zone's history with every creature. `MATERIALIZED` and `OFFSET 0` hold the planner to
/// those lookups; it cannot know how few receipts the current lives have.
const REWARD_RECEIPTS: &str = "\
WITH lives AS MATERIALIZED (
  SELECT creature,life FROM unnest($4::bigint[],$5::bigint[]) AS lives(creature,life)
), relevant AS MATERIALIZED (
  SELECT receipt.* FROM lives CROSS JOIN LATERAL (
    SELECT * FROM mmorpg_persistence.grants
    WHERE world_owned AND world_id=$1::text::uuid AND zone_id=$2
      AND source_creature=lives.creature AND source_life>=lives.life
    OFFSET 0) AS receipt
  UNION ALL
  SELECT receipt.* FROM lives CROSS JOIN LATERAL (
    SELECT * FROM mmorpg_persistence.grants
    WHERE NOT world_owned AND character_id=$3 AND world_id=$1::text::uuid AND zone_id=$2
      AND source_creature=lives.creature AND source_life>=lives.life
    OFFSET 0) AS receipt
  UNION ALL
  SELECT * FROM mmorpg_persistence.grants
  WHERE character_id=$3 AND source_creature IS NULL AND reward_key IS NOT NULL
    AND CASE
      WHEN octet_length(reward_key)<>6 THEN true
      WHEN get_byte(reward_key,1) NOT IN (7,8,11) THEN true
      ELSE world_id=$1::text::uuid AND zone_id=$2
        AND ((get_byte(reward_key,2)::bigint<<24)|(get_byte(reward_key,3)::bigint<<16)
          |(get_byte(reward_key,4)::bigint<<8)|get_byte(reward_key,5)::bigint)
          >= CASE get_byte(reward_key,1) WHEN 11 THEN $9::bigint ELSE $8::bigint END
    END
)
SELECT grant_id,character_id,world_id::text,zone_id,source_creature,source_life,world_owned,
  CASE WHEN octet_length(reward_key)::bigint<=$7 THEN reward_key ELSE NULL END AS key
FROM relevant WHERE reward_key IS NOT NULL ORDER BY grant_id LIMIT $6";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StreamFence {
    pub lease: ZoneLease,
    pub world_id: String,
    pub timeline: u64,
}
/// One operator intervention to record (#1358): validated by the operator control
/// before it reaches storage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AuditEntry {
    pub operation: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub reason: String,
}
/// Whether an intervention's operation ID was new, or names one already recorded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AuditRecorded {
    New,
    Repeat { outcome: Option<String> },
}
#[derive(Clone, Copy)]
pub(crate) struct JournalLimits {
    pub max_batch_bytes: u64,
    pub max_retained_bytes: u64,
    pub max_retained_batches: u64,
    pub max_replay_ticks: u64,
}
impl JournalLimits {
    fn validate(self) -> Result<Self, StoreError> {
        if [
            self.max_batch_bytes,
            self.max_retained_bytes,
            self.max_retained_batches,
            self.max_replay_ticks,
        ]
        .contains(&0)
            || self.max_batch_bytes > self.max_retained_bytes
        {
            return Err(failure("invalid journal limits"));
        }
        for value in [
            self.max_batch_bytes,
            self.max_retained_bytes,
            self.max_retained_batches,
            self.max_replay_ticks,
        ] {
            integer(value)?;
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CheckpointReference {
    pub version: u8,
    pub zone_id: u32,
    pub world_id: String,
    pub timeline: u64,
    pub position: u64,
    pub tick: u64,
    pub object_key: String,
    pub sha256: [u8; 32],
    pub byte_length: u64,
    pub content_revision: u64,
    pub protocol_id: u32,
    /// Every in-zone character's store revision as the snapshot wrote it (ADR 0023): recovery
    /// continues a character only while the store still holds exactly this revision. Empty
    /// in a checkpoint written before ADR 0023 (an upgraded world), which recovery compares by
    /// record instead.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub characters: std::collections::BTreeMap<String, u64>,
}
impl CheckpointReference {
    pub(super) fn validate(&self, fence: &StreamFence) -> Result<(), StoreError> {
        if self.version != 1
            || self.zone_id != fence.lease.zone_id.get()
            || self.world_id != fence.world_id
            || self.timeline != fence.timeline
            || self.byte_length == 0
            || self.object_key.is_empty()
            || self.object_key.len() > 512
            || self
                .object_key
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err(corrupt("invalid checkpoint reference/context"));
        }
        Ok(())
    }
}

/// A recovery image's sessions as a journal row (and a `wal` frame, ADR 0023) stores them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SessionEnvelope {
    version: u8,
    reconnect_grace_ticks: u64,
    next_player_id: u32,
    sessions: Vec<SessionEntry>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionEntry {
    player_id: u32,
    token: String,
    epoch: u32,
    grace: u64,
}
impl SessionEnvelope {
    pub(super) fn capture(image: &RecoveryImage) -> Self {
        Self {
            version: 1,
            reconnect_grace_ticks: image.reconnect_grace_ticks,
            next_player_id: image.sessions.next_player_id,
            sessions: image
                .sessions
                .sessions
                .iter()
                .map(|session| SessionEntry {
                    player_id: session.player_id,
                    token: session.reconnect_token.encode_hex(),
                    epoch: session.connection_epoch,
                    grace: session.remaining_grace_ticks,
                })
                .collect(),
        }
    }
    pub(super) fn restore(self) -> Result<(u64, SessionRecoverySnapshot), StoreError> {
        if self.version != 1 || self.sessions.len() > u16::MAX as usize {
            return Err(corrupt("unsupported journal session metadata"));
        }
        let sessions = self
            .sessions
            .into_iter()
            .map(|session| {
                Ok(RecoverableSession {
                    player_id: session.player_id,
                    reconnect_token: ReconnectToken::decode_hex(&session.token)
                        .ok_or_else(|| corrupt("invalid journal reconnect token"))?,
                    connection_epoch: session.epoch,
                    remaining_grace_ticks: session.grace,
                })
            })
            .collect::<Result<Vec<_>, StoreError>>()?;
        Ok((
            self.reconnect_grace_ticks,
            SessionRecoverySnapshot {
                next_player_id: self.next_player_id,
                sessions,
            },
        ))
    }
}

pub(crate) fn migrate(client: &mut Client) -> Result<(), StoreError> {
    mmorpg_control_plane::postgres::migrate(client).map_err(sql)?;
    mmorpg_characters::postgres::migrate(client)?;
    let mut transaction = client.transaction().map_err(sql)?;
    transaction
        .execute(
            "SELECT pg_advisory_xact_lock($1)",
            &[&0x4d4d_5a4a_4d49_4752_i64],
        )
        .map_err(sql)?;
    transaction.batch_execute("CREATE SCHEMA IF NOT EXISTS mmorpg_persistence; CREATE TABLE IF NOT EXISTS mmorpg_persistence.migrations (version integer PRIMARY KEY)").map_err(sql)?;
    let version: Option<i32> = transaction
        .query_one(
            "SELECT max(version) FROM mmorpg_persistence.migrations",
            &[],
        )
        .map_err(sql)?
        .get(0);
    let applied = version.unwrap_or(0);
    if !(0..=SCHEMA_VERSION).contains(&applied) {
        return Err(corrupt("unsupported persistence schema"));
    }
    for (version, migration) in (1..).zip(MIGRATIONS).skip(applied as usize) {
        transaction.batch_execute(migration).map_err(sql)?;
        transaction
            .execute(
                "INSERT INTO mmorpg_persistence.migrations VALUES ($1)",
                &[&version],
            )
            .map_err(sql)?;
    }
    transaction.commit().map_err(sql)
}

/// Coordinator-only mirror of an already granted lease. An installed writer
/// cannot be replaced until the coordinator has confirmed and recorded retirement.
#[cfg(test)]
pub(crate) fn install_writer(
    client: &mut Client,
    lease: ZoneLease,
    expected_epoch: u64,
) -> Result<StreamFence, StoreError> {
    let mut transaction = client.transaction().map_err(sql)?;
    let fence = install_writer_in(&mut transaction, lease, expected_epoch)?;
    transaction.commit().map_err(sql)?;
    Ok(fence)
}
pub(super) fn install_writer_in(
    transaction: &mut Transaction<'_>,
    lease: ZoneLease,
    expected_epoch: u64,
) -> Result<StreamFence, StoreError> {
    if lease.epoch == 0 || lease.epoch <= expected_epoch {
        return Err(failure("writer epoch must advance"));
    }
    let zone = i64::from(lease.zone_id.get());
    transaction
        .execute(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            &[&format!("mmorpg-zone-stream:{zone}")],
        )
        .map_err(sql)?;
    let old = transaction.query_opt("SELECT writer_epoch, retired FROM mmorpg_persistence.streams WHERE zone_id=$1 FOR UPDATE", &[&zone]).map_err(sql)?;
    match old {
        // No journal writer ever: a new zone, or one a host without zone persistence
        // served before (#1139). The directory grant in this transaction fences it.
        None => {
            transaction.execute("INSERT INTO mmorpg_persistence.streams (zone_id,writer_host,writer_epoch) VALUES ($1,$2,$3)", &[&zone, &lease.host_id.as_str(), &integer(lease.epoch)?]).map_err(sql)?;
        }
        Some(row) if unsigned(row.get(0))? == expected_epoch && row.get::<_, bool>(1) => {
            transaction.execute("UPDATE mmorpg_persistence.streams SET writer_host=$2,writer_epoch=$3,retired=false WHERE zone_id=$1", &[&zone, &lease.host_id.as_str(), &integer(lease.epoch)?]).map_err(sql)?;
        }
        _ => {
            return Err(failure(
                "previous zone writer is current or was not confirmed retired",
            ));
        }
    }
    let row = transaction
        .query_one(
            "SELECT world_id::text,timeline FROM mmorpg_persistence.streams WHERE zone_id=$1",
            &[&zone],
        )
        .map_err(sql)?;
    Ok(StreamFence {
        lease,
        world_id: row.get(0),
        timeline: unsigned(row.get(1))?,
    })
}

#[cfg(test)]
pub(crate) fn record_retirement(
    client: &mut Client,
    fence: &StreamFence,
) -> Result<(), StoreError> {
    let mut transaction = client.transaction().map_err(sql)?;
    record_retirement_in(&mut transaction, fence)?;
    transaction.commit().map_err(sql)
}
pub(super) fn record_retirement_in(
    transaction: &mut Transaction<'_>,
    fence: &StreamFence,
) -> Result<(), StoreError> {
    let changed = transaction.execute("UPDATE mmorpg_persistence.streams SET retired=true WHERE zone_id=$1 AND writer_host=$2 AND writer_epoch=$3 AND timeline=$4 AND world_id=$5::text::uuid", &[
        &i64::from(fence.lease.zone_id.get()), &fence.lease.host_id.as_str(), &integer(fence.lease.epoch)?, &integer(fence.timeline)?, &fence.world_id,
    ]).map_err(sql)?;
    if changed != 1 {
        return Err(failure("stale retirement fence"));
    }
    Ok(())
}

/// Coordinator-only explicit reset after acknowledged source retirement. This
/// commits only persistence metadata: it grants no new live ownership. Confirm
/// replication before granting a successor lease. Economic records and grant
/// receipts remain outside the reset, under the original stable world UUID.
pub(crate) fn reset_retired_world(
    client: &mut Client,
    previous: &StreamFence,
    verified: &super::checkpoints::VerifiedWorldReset,
) -> Result<StreamFence, StoreError> {
    let next = StreamFence {
        timeline: previous
            .timeline
            .checked_add(1)
            .ok_or_else(|| failure("world timelines exhausted"))?,
        ..previous.clone()
    };
    let reference = verified.checkpoint().reference();
    reference.validate(&next)?;
    if reference.position != 0 {
        return Err(failure("world reset checkpoint must start a new journal"));
    }
    let encoded = serde_json::to_vec(reference).map_err(sql)?;
    let mut transaction = client.transaction().map_err(sql)?;
    transaction
        .batch_execute("SET LOCAL synchronous_commit=on")
        .map_err(sql)?;
    let row = transaction.query_opt("SELECT *,world_id::text AS world_key FROM mmorpg_persistence.streams WHERE zone_id=$1 FOR UPDATE", &[&i64::from(previous.lease.zone_id.get())]).map_err(sql)?.ok_or_else(|| failure("unknown zone journal"))?;
    if !row.get::<_, bool>("retired")
        || row.get::<_, String>("writer_host") != previous.lease.host_id.as_str()
        || unsigned(row.get("writer_epoch"))? != previous.lease.epoch
        || row.get::<_, String>("world_key") != previous.world_id
    {
        return Err(failure(
            "world reset requires confirmed retirement of the expected writer",
        ));
    }
    let timeline = unsigned(row.get("timeline"))?;
    if timeline == next.timeline {
        if row.get::<_, Option<Vec<u8>>>("checkpoint_ref").as_deref() != Some(encoded.as_slice()) {
            return Err(failure("conflicting world reset retry"));
        }
    } else if timeline == previous.timeline {
        transaction.execute("UPDATE mmorpg_persistence.streams SET timeline=$2,last_position=0,last_tick=$3,retained_bytes=0,retained_batches=0,checkpoint_position=0,checkpoint_tick=$3,checkpoint_ref=$4 WHERE zone_id=$1", &[
            &i64::from(previous.lease.zone_id.get()), &integer(next.timeline)?, &integer(reference.tick)?, &encoded,
        ]).map_err(sql)?;
        // The verified new reference and removal of disposable world history
        // are one transaction. Grant receipts and durable characters are untouched.
        transaction
            .execute(
                "DELETE FROM mmorpg_persistence.journal WHERE zone_id=$1 AND timeline<$2",
                &[
                    &i64::from(previous.lease.zone_id.get()),
                    &integer(next.timeline)?,
                ],
            )
            .map_err(sql)?;
    } else {
        return Err(failure("world reset timeline changed"));
    }
    transaction.commit().map_err(sql)?;
    Ok(next)
}

pub(crate) struct PostgresJournal {
    entries: PostgresEntries,
    fence: StreamFence,
    limits: JournalLimits,
    replication: Option<ReplicaBarrier>,
    cancelled: Arc<AtomicBool>,
    directory_fencing: bool,
    /// The stream's retained journal after this writer's last commit or prune, in
    /// bytes and batches (#1358): what the operator status shows of backpressure.
    retained: (u64, u64),
}
impl PostgresJournal {
    pub(crate) fn connect_development(
        url: &str,
        fence: StreamFence,
        timeout: Duration,
        limits: JournalLimits,
    ) -> Result<Self, StoreError> {
        let mut entries = PostgresEntries::connect(url, timeout)?;
        entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                let version: Option<i32> = transaction
                    .query_one(
                        "SELECT max(version) FROM mmorpg_persistence.migrations",
                        &[],
                    )
                    .map_err(sql)?
                    .get(0);
                if version != Some(SCHEMA_VERSION) {
                    return Err(corrupt("unsupported persistence schema"));
                }
                check_fence(transaction, &fence, false, false)?;
                Ok(())
            })
        })?;
        Ok(Self {
            entries,
            fence,
            limits: limits.validate()?,
            replication: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            directory_fencing: false,
            retained: (0, 0),
        })
    }
    /// Production durability requires an explicitly named physical standby.
    /// A successful call confirms every preceding mutation on that standby;
    /// there is no fallback to development/local durability.
    pub(crate) fn connect_replicated(
        primary_url: &str,
        standby_url: &str,
        fence: StreamFence,
        timeout: Duration,
        limits: JournalLimits,
    ) -> Result<Self, StoreError> {
        let mut journal = Self::connect_development(primary_url, fence, timeout, limits)?;
        journal.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                transaction
                    .batch_execute("SET synchronous_commit=on")
                    .map_err(sql)
            })
        })?;
        let mut replication = ReplicaBarrier::connect(primary_url, standby_url, timeout)?;
        replication.confirm(&AtomicBool::new(false))?;
        journal.replication = Some(replication);
        Ok(journal)
    }

    pub(crate) fn connect_production(
        primary_url: &str,
        standby_url: &str,
        fence: StreamFence,
        timeout: Duration,
        limits: JournalLimits,
    ) -> Result<Self, StoreError> {
        let mut journal =
            Self::connect_replicated(primary_url, standby_url, fence, timeout, limits)?;
        journal.directory_fencing = true;
        journal.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                check_fence(transaction, &journal.fence, false, true).map(|_| ())
            })
        })?;
        Ok(journal)
    }

    /// Production's zone-grant fencing (`ensure_writer_in` in every
    /// transaction) without a standby to confirm on: the trusted-LAN host and
    /// the transfer crash tests (#1139) run on one PostgreSQL.
    pub(crate) fn connect_fenced(
        url: &str,
        fence: StreamFence,
        timeout: Duration,
        limits: JournalLimits,
    ) -> Result<Self, StoreError> {
        let mut journal = Self::connect_development(url, fence, timeout, limits)?;
        journal.directory_fencing = true;
        journal.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                check_fence(transaction, &journal.fence, false, true).map(|_| ())
            })
        })?;
        Ok(journal)
    }

    pub(super) fn ensure_uninitialized(&mut self) -> Result<(), StoreError> {
        if self.initialized()? {
            return Err(failure(
                "bootstrap requires a new stream; use recovery or explicit reset",
            ));
        }
        Ok(())
    }

    /// Whether the zone's stream holds a journal or a checkpoint.
    pub(super) fn initialized(&mut self) -> Result<bool, StoreError> {
        self.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                let row = check_fence(transaction, &self.fence, false, self.directory_fencing)?;
                Ok(row.get::<_, i64>("last_position") != 0
                    || row.get::<_, Option<Vec<u8>>>("checkpoint_ref").is_some())
            })
        })
    }

    pub(super) fn set_cancellation(&mut self, cancelled: Arc<AtomicBool>) {
        self.cancelled = cancelled;
    }
    pub(super) fn cancellers(&self) -> Vec<mmorpg_postgres::Canceller> {
        let mut tokens = vec![self.entries.canceller()];
        if let Some(replication) = &self.replication {
            tokens.extend(replication.cancellers());
        }
        tokens
    }
    fn check_cancelled(&self) -> Result<(), StoreError> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(failure("persistence worker cancelled; outcome unresolved"))
        } else {
            Ok(())
        }
    }
    fn confirm_commit(&mut self) -> Result<(), StoreError> {
        self.check_cancelled()?;
        if let Some(replication) = &mut self.replication {
            replication.confirm(&self.cancelled)?;
        }
        Ok(())
    }

    pub(crate) fn characters<R>(
        &mut self,
        operation: impl FnOnce(
            &mut CharacterStore<PostgresTransactionEntries<'_>>,
        ) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        self.check_cancelled()?;
        let result = self.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                check_fence(transaction, &self.fence, true, self.directory_fencing).map(|_| ())
            })?;
            operation(store)
        })?;
        self.confirm_commit()?;
        Ok(result)
    }
    /// A tick without transfer steps ([`Self::commit_tick_with`]).
    #[cfg(test)]
    pub(crate) fn commit_tick(
        &mut self,
        expected_position: u64,
        batch: &SnapshotCommitBatch,
        writes: &[CharacterWrite],
    ) -> Result<u64, StoreError> {
        self.commit_tick_with(expected_position, batch, writes, &TickTransfers::default())
            .map(|(position, _)| position)
    }

    /// The per-batch journal commit of a world before ADR 0023: one tick's journal row, its
    /// transfer steps and character writes in one fenced transaction. Live zones no longer
    /// write it; tests keep it to build the legacy journal suffix an upgraded world recovers
    /// once. Returns the journal position and, per cancellation, whether its handoff was
    /// still pending (a retried commit reports none).
    #[cfg(test)]
    pub(crate) fn commit_tick_with(
        &mut self,
        expected_position: u64,
        batch: &SnapshotCommitBatch,
        writes: &[CharacterWrite],
        transfers: &TickTransfers,
    ) -> Result<(u64, Vec<bool>), StoreError> {
        self.check_cancelled()?;
        for begin in &transfers.begins {
            if begin.lease.holder.zone_id != self.fence.lease.zone_id
                || begin.lease.holder.zone_epoch != self.fence.lease.epoch
            {
                return Err(failure("a begun handoff's lease is not this zone writer's"));
            }
        }
        let mut previous = None;
        for write in writes {
            if previous.is_some_and(|id| id >= &write.lease.character_id)
                || write.lease.character_id != write.record.character_id
                || write.lease.holder.zone_id != self.fence.lease.zone_id
                || write.lease.holder.zone_epoch != self.fence.lease.epoch
            {
                return Err(failure(
                    "invalid character write identity, order or zone fence",
                ));
            }
            previous = Some(&write.lease.character_id);
        }
        let replay = batch
            .journal
            .encode()
            .map_err(|error| corrupt(error.to_string()))?;
        let sessions =
            serde_json::to_vec(&SessionEnvelope::capture(&batch.checkpoint)).map_err(sql)?;
        let position = expected_position
            .checked_add(1)
            .ok_or_else(|| failure("journal positions exhausted"))?;
        let payload_digest = digest_payload(
            &self.fence,
            position,
            batch.snapshot.tick,
            &replay,
            &sessions,
        );
        let commit_digest = digest_commit(payload_digest, writes, transfers)?;
        let bytes = (replay.len() as u64)
            .checked_add(sessions.len() as u64)
            .and_then(|count| count.checked_add(64))
            .ok_or_else(|| failure("journal length overflow"))?;
        if bytes > self.limits.max_batch_bytes {
            return Err(failure("journal batch byte limit reached"));
        }
        let limits = self.limits;
        let (cancelled, retained) = self.entries.transaction(|store| {
            let row = store.backend().with_sql(|transaction| check_fence(transaction, &self.fence, true, self.directory_fencing))?;
            let last_position = unsigned(row.get("last_position"))?;
            if last_position == position {
                let same = store.backend().with_sql(|transaction| Ok(transaction.query_opt("SELECT commit_digest FROM mmorpg_persistence.journal WHERE zone_id=$1 AND timeline=$2 AND position=$3", &[
                    &i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.timeline)?, &integer(position)?,
                ]).map_err(sql)?.is_some_and(|row| row.get::<_, Vec<u8>>(0) == commit_digest)))?;
                if !same { return Err(failure("conflicting or pruned journal retry")); }
                return Ok((Vec::new(), (unsigned(row.get("retained_bytes"))?, unsigned(row.get("retained_batches"))?)));
            }
            if last_position != expected_position { return Err(failure("journal position changed")); }
            let last_tick = unsigned(row.get("last_tick"))?;
            // A batch carries every tick since the previous one (game-server ADR 0016), so a
            // row covers the ticks after `last_tick` through its own (#1449).
            if batch.snapshot.tick <= last_tick { return Err(failure("journal tick is not after the last authoritative tick")); }
            let checkpoint_tick = row.get::<_, Option<i64>>("checkpoint_tick").ok_or_else(|| failure("zone has no committed checkpoint"))?;
            let retained = unsigned(row.get("retained_bytes"))?.checked_add(bytes).ok_or_else(|| failure("journal length overflow"))?;
            let count = unsigned(row.get("retained_batches"))?.checked_add(1).ok_or_else(|| failure("journal count overflow"))?;
            if retained > limits.max_retained_bytes || count > limits.max_retained_batches
                || batch.snapshot.tick.checked_sub(unsigned(checkpoint_tick)?).is_none_or(|ticks| ticks > limits.max_replay_ticks) { return Err(failure("retained journal/replay limit reached")); }
            // Transfer steps (#1139) under the same stream lock and grant fence as the writes.
            let mut cancelled = Vec::with_capacity(transfers.cancels.len());
            for (id, transfer) in &transfers.cancels {
                cancelled.push(store.cancel_handoff(id, *transfer)?);
            }
            for begin in &transfers.begins {
                store.begin_handoff(&begin.lease, &begin.transfer, begin.to)?;
            }
            write_characters(store, &self.fence, position, writes)?;
            store.backend().with_sql(|transaction| {
                transaction.execute("INSERT INTO mmorpg_persistence.journal (zone_id,timeline,position,tick,writer_epoch,replay,sessions,digest,commit_digest,byte_length) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)", &[
                    &i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.timeline)?, &integer(position)?, &integer(batch.snapshot.tick)?, &integer(self.fence.lease.epoch)?,
                    &replay, &sessions, &payload_digest.as_slice(), &commit_digest.as_slice(), &integer(bytes)?,
                ]).map_err(sql)?;
                transaction.execute("UPDATE mmorpg_persistence.streams SET last_position=$2,last_tick=$3,retained_bytes=$4,retained_batches=$5 WHERE zone_id=$1", &[
                    &i64::from(self.fence.lease.zone_id.get()), &integer(position)?, &integer(batch.snapshot.tick)?, &integer(retained)?, &integer(count)?,
                ]).map_err(sql)?;
                Ok(())
            })?;
            Ok((cancelled, (retained, count)))
        })?;
        self.retained = retained;
        self.confirm_commit()?;
        Ok((position, cancelled))
    }

    /// Commits a batch's cold steps (ADR 0023) in one transaction fenced by the zone's grant:
    /// its transfer steps (#1139: take-backs first, so a player put back live is written after
    /// the cancellation, then the begun handoffs), its character writes with their receipts
    /// and, with `snapshot`, the snapshot's checkpoint reference. A snapshot moves the
    /// stream's cursor to its own position and tick and removes the journal rows a world
    /// written before ADR 0023 retained (no live zone appends them any more). `position` is
    /// the stream position this writer last committed. Returns, per cancellation, whether its
    /// handoff was still pending. Nothing to write costs no transaction.
    pub(crate) fn commit_cold(
        &mut self,
        position: u64,
        writes: &[CharacterWrite],
        transfers: &TickTransfers,
        snapshot: Option<&super::checkpoints::VerifiedCheckpoint>,
    ) -> Result<Vec<bool>, StoreError> {
        self.check_cancelled()?;
        if writes.is_empty()
            && transfers.cancels.is_empty()
            && transfers.begins.is_empty()
            && snapshot.is_none()
        {
            return Ok(Vec::new());
        }
        for begin in &transfers.begins {
            if begin.lease.holder.zone_id != self.fence.lease.zone_id
                || begin.lease.holder.zone_epoch != self.fence.lease.epoch
            {
                return Err(failure("a begun handoff's lease is not this zone writer's"));
            }
        }
        if writes
            .iter()
            .any(|write| write.lease.character_id != write.record.character_id)
        {
            return Err(failure("invalid character write identity"));
        }
        let snapshot = match snapshot {
            Some(verified) => {
                let reference = verified.reference();
                reference.validate(&self.fence)?;
                if Some(reference.position) != position.checked_add(1) {
                    return Err(failure("a snapshot must follow the stream's position"));
                }
                Some((reference, serde_json::to_vec(reference).map_err(sql)?))
            }
            None => None,
        };
        // A receipt is anchored at the snapshot that writes it, or else at the last one.
        let anchor = snapshot
            .as_ref()
            .map_or(position, |(reference, _)| reference.position);
        let (cancelled, retained) = self.entries.transaction(|store| {
            let row = store.backend().with_sql(|transaction| {
                check_fence(transaction, &self.fence, true, self.directory_fencing)
            })?;
            if unsigned(row.get("last_position"))? != position {
                return Err(failure("journal position changed"));
            }
            let mut retained = (
                unsigned(row.get("retained_bytes"))?,
                unsigned(row.get("retained_batches"))?,
            );
            if let Some((reference, _)) = &snapshot {
                let last_tick = unsigned(row.get("last_tick"))?;
                if reference.tick < last_tick {
                    return Err(failure("a snapshot is older than the stream's last tick"));
                }
            }
            let mut cancelled = Vec::with_capacity(transfers.cancels.len());
            for (id, transfer) in &transfers.cancels {
                cancelled.push(store.cancel_handoff(id, *transfer)?);
            }
            for begin in &transfers.begins {
                store.begin_handoff(&begin.lease, &begin.transfer, begin.to)?;
            }
            write_characters(store, &self.fence, anchor, writes)?;
            if let Some((reference, encoded)) = &snapshot {
                store.backend().with_sql(|transaction| {
                    let zone = i64::from(self.fence.lease.zone_id.get());
                    let at = integer(reference.position)?;
                    let tick = integer(reference.tick)?;
                    transaction.execute("UPDATE mmorpg_persistence.streams SET last_position=$2,last_tick=$3,checkpoint_position=$2,checkpoint_tick=$3,checkpoint_ref=$4,retained_bytes=0,retained_batches=0 WHERE zone_id=$1", &[
                        &zone, &at, &tick, encoded,
                    ]).map_err(sql)?;
                    transaction.execute("DELETE FROM mmorpg_persistence.journal WHERE zone_id=$1 AND timeline=$2 AND position <= $3", &[
                        &zone, &integer(self.fence.timeline)?, &at,
                    ]).map_err(sql)?;
                    Ok(())
                })?;
                retained = (0, 0);
            }
            Ok((cancelled, retained))
        })?;
        self.retained = retained;
        self.confirm_commit()?;
        Ok(cancelled)
    }
    /// The retained journal (bytes, batches) as of this writer's last commit or prune.
    pub(crate) fn retained(&self) -> (u64, u64) {
        self.retained
    }

    /// Records an operator's intervention before it runs (#1358, ADR 0016), in a
    /// transaction fenced by this zone writer's grant: a stale writer records nothing and
    /// may not act. A repeated operation ID finds its row instead of acting twice.
    pub(crate) fn record_operation(
        &mut self,
        entry: &AuditEntry,
    ) -> Result<AuditRecorded, StoreError> {
        self.check_cancelled()?;
        let recorded = self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            check_fence(transaction, &self.fence, false, self.directory_fencing)?;
            let inserted = transaction.execute("INSERT INTO mmorpg_persistence.operator_audit (operation_id,actor,action,target,reason,zone_id,zone_epoch,host_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (operation_id) DO NOTHING", &[
                &entry.operation, &entry.actor, &entry.action, &entry.target, &entry.reason,
                &i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.lease.epoch)?, &self.fence.lease.host_id.as_str(),
            ]).map_err(sql)?;
            if inserted == 1 {
                return Ok(AuditRecorded::New);
            }
            let row = transaction.query_one("SELECT action,target,outcome FROM mmorpg_persistence.operator_audit WHERE operation_id=$1", &[&entry.operation]).map_err(sql)?;
            if row.get::<_, String>(0) != entry.action || row.get::<_, String>(1) != entry.target {
                return Err(failure("the operation ID already names another intervention"));
            }
            Ok(AuditRecorded::Repeat { outcome: row.get(2) })
        }))?;
        self.confirm_commit()?;
        Ok(recorded)
    }

    /// The outcome of a recorded intervention; a later repeat does not overwrite it.
    pub(crate) fn finish_operation(
        &mut self,
        operation: &str,
        outcome: &str,
    ) -> Result<(), StoreError> {
        self.check_cancelled()?;
        self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            check_fence(transaction, &self.fence, false, self.directory_fencing)?;
            transaction.execute("UPDATE mmorpg_persistence.operator_audit SET outcome=$2,completed_at=now() WHERE operation_id=$1 AND outcome IS NULL", &[&operation, &outcome]).map_err(sql)?;
            Ok(())
        }))?;
        self.confirm_commit()
    }

    /// The newest `limit` audit records, newest first.
    pub(crate) fn operations(&mut self, limit: u32) -> Result<serde_json::Value, StoreError> {
        self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            check_fence(transaction, &self.fence, false, self.directory_fencing)?;
            let rows = transaction.query("SELECT operation_id,to_char(requested_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),actor,action,target,reason,zone_id,zone_epoch,host_id,outcome FROM mmorpg_persistence.operator_audit ORDER BY requested_at DESC, operation_id LIMIT $1", &[&i64::from(limit)]).map_err(sql)?;
            Ok(serde_json::Value::Array(rows.iter().map(|row| serde_json::json!({
                "operation": row.get::<_, String>(0), "requestedAt": row.get::<_, String>(1),
                "actor": row.get::<_, String>(2), "action": row.get::<_, String>(3),
                "target": row.get::<_, String>(4), "reason": row.get::<_, String>(5),
                "zone": row.get::<_, i64>(6), "epoch": row.get::<_, i64>(7),
                "host": row.get::<_, String>(8), "outcome": row.get::<_, Option<String>>(9),
            })).collect()))
        }))
    }

    /// Reward-ledger anomalies from the committed grant receipts of this world (#1358):
    /// read-only, bounded, no second economy store. `receipt_limit` is the zone's
    /// admission bound on a character's receipts (Atlas 3.2.i1112).
    pub(crate) fn ledger(
        &mut self,
        receipt_limit: Option<u32>,
    ) -> Result<serde_json::Value, StoreError> {
        self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            let stream = check_fence(transaction, &self.fence, false, self.directory_fencing)?;
            let world = &self.fence.world_id;
            let totals = transaction.query_one("SELECT count(*)::bigint, count(*) FILTER (WHERE timeline=$2)::bigint, count(*) FILTER (WHERE world_owned)::bigint, count(DISTINCT character_id)::bigint FROM mmorpg_persistence.grants WHERE world_id=$1::text::uuid", &[world, &integer(self.fence.timeline)?]).map_err(sql)?;
            // Finite world loot is granted once per creature life; two receipts for one life
            // would be a duplicated payout.
            let duplicates = transaction.query("SELECT zone_id,source_creature,source_life,count(*)::bigint FROM mmorpg_persistence.grants WHERE world_id=$1::text::uuid AND world_owned GROUP BY 1,2,3 HAVING count(*)>1 ORDER BY 4 DESC,1,2,3 LIMIT 10", &[world]).map_err(sql)?;
            // A receipt anchored past the journal's committed end was never committed by it.
            let ahead: i64 = transaction.query_one("SELECT count(*)::bigint FROM mmorpg_persistence.grants WHERE world_id=$1::text::uuid AND zone_id=$2 AND timeline=$3 AND journal_position>$4", &[world, &i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.timeline)?, &stream.get::<_, i64>("last_position")]).map_err(sql)?.get(0);
            let top = transaction.query("SELECT character_id,count(*)::bigint,count(reward_key)::bigint FROM mmorpg_persistence.grants WHERE world_id=$1::text::uuid GROUP BY 1 ORDER BY 2 DESC,1 LIMIT 5", &[world]).map_err(sql)?;
            let near_bound = match receipt_limit {
                Some(limit) => transaction.query("SELECT character_id,count(*)::bigint FROM mmorpg_persistence.grants WHERE world_id=$1::text::uuid AND reward_key IS NOT NULL GROUP BY 1 HAVING count(*)*10 >= $2::bigint*9 ORDER BY 2 DESC,1 LIMIT 10", &[world, &i64::from(limit)]).map_err(sql)?,
                None => Vec::new(),
            };
            let mut anomalies = Vec::new();
            for row in &duplicates {
                anomalies.push(serde_json::json!({"kind": "world-loot-granted-twice", "zone": row.get::<_, i64>(0), "creature": row.get::<_, Option<i64>>(1), "life": row.get::<_, Option<i64>>(2), "receipts": row.get::<_, i64>(3)}));
            }
            if ahead > 0 {
                anomalies.push(serde_json::json!({"kind": "receipts-past-journal-end", "zone": self.fence.lease.zone_id.get(), "receipts": ahead}));
            }
            for row in &near_bound {
                anomalies.push(serde_json::json!({"kind": "receipts-near-admission-bound", "character": row.get::<_, String>(0), "receipts": row.get::<_, i64>(1), "bound": receipt_limit}));
            }
            Ok(serde_json::json!({
                "world": world, "timeline": self.fence.timeline,
                "grants": totals.get::<_, i64>(0), "grantsThisTimeline": totals.get::<_, i64>(1),
                "worldOwnedGrants": totals.get::<_, i64>(2), "characters": totals.get::<_, i64>(3),
                "receiptBound": receipt_limit,
                "topCharacters": top.iter().map(|row| serde_json::json!({"character": row.get::<_, String>(0), "grants": row.get::<_, i64>(1), "receipts": row.get::<_, i64>(2)})).collect::<Vec<_>>(),
                "anomalies": anomalies,
            }))
        }))
    }

    /// A character's committed facts for the operator (#1358): revision, progression
    /// summary, lease holder and pending transfer; read-only, from the primary.
    pub(crate) fn inspect_character(
        &mut self,
        id: &CharacterId,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        self.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                check_fence(transaction, &self.fence, false, self.directory_fencing).map(|_| ())
            })?;
            let Some(committed) = store.committed(id)? else {
                return Ok(None);
            };
            let pending = store.pending_handoff(id)?;
            let holder = |holder: mmorpg_characters::LeaseHolder| serde_json::json!({"zone": holder.zone_id.get(), "epoch": holder.zone_epoch});
            Ok(Some(serde_json::json!({
                "character": id.as_str(),
                "revision": committed.revision,
                "level": committed.record.level,
                "experience": committed.record.experience,
                "copper": committed.record.copper,
                "zone": committed.record.location.zone_id.get(),
                "leasedBy": committed.leased_by.map(holder),
                "pendingTransfer": pending.map(|pending| serde_json::json!({
                    "transfer": pending.transfer.transfer_id.get(),
                    "from": holder(pending.from),
                    "to": holder(pending.to),
                })),
            })))
        })
    }
    pub(crate) fn limits(&self) -> JournalLimits {
        self.limits
    }

    /// The object upload/readback verifier is the only production caller. This
    /// SQL layer publishes metadata, never treats a successful PUT as a checkpoint.
    pub(crate) fn publish_checkpoint(
        &mut self,
        verified: &super::checkpoints::VerifiedCheckpoint,
    ) -> Result<(), StoreError> {
        self.check_cancelled()?;
        let reference = verified.reference();
        reference.validate(&self.fence)?;
        let encoded = serde_json::to_vec(reference).map_err(sql)?;
        self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            let stream = check_fence(transaction, &self.fence, true, self.directory_fencing)?;
            let position = unsigned(stream.get("last_position"))?;
            let previous: Option<i64> = stream.get("checkpoint_position");
            if previous == Some(integer(reference.position)?) {
                if stream.get::<_, Option<Vec<u8>>>("checkpoint_ref").as_deref() == Some(encoded.as_slice()) {
                    return Ok(());
                }
                return Err(failure("checkpoint position already has a different immutable reference"));
            }
            if reference.position > position || previous.is_some_and(|old| reference.position < old as u64) { return Err(failure("checkpoint reference moved outside committed history")); }
            if reference.position > 0 {
                let row = transaction.query_opt("SELECT tick FROM mmorpg_persistence.journal WHERE zone_id=$1 AND timeline=$2 AND position=$3", &[
                    &i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.timeline)?, &integer(reference.position)?,
                ]).map_err(sql)?.ok_or_else(|| failure("checkpoint journal anchor is unavailable"))?;
                if unsigned(row.get(0))? != reference.tick { return Err(failure("checkpoint tick differs from journal anchor")); }
            } else if position != 0 { return Err(failure("initial checkpoint cannot replace an active journal")); }
            transaction.execute("UPDATE mmorpg_persistence.streams SET checkpoint_position=$2,checkpoint_tick=$3,checkpoint_ref=$4,last_tick=CASE WHEN last_position=0 THEN $3 ELSE last_tick END WHERE zone_id=$1", &[
                &i64::from(self.fence.lease.zone_id.get()), &integer(reference.position)?, &integer(reference.tick)?, &encoded,
            ]).map_err(sql)?;
            Ok(())
        }))?;
        self.confirm_commit()
    }
    pub(crate) fn prune(&mut self) -> Result<(), StoreError> {
        self.check_cancelled()?;
        let retained = self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            let row = check_fence(transaction, &self.fence, true, self.directory_fencing)?;
            let through: Option<i64> = row.get("checkpoint_position");
            let through = through.ok_or_else(|| failure("cannot prune without a committed checkpoint"))?;
            let removed = transaction.query_one("WITH removed AS (DELETE FROM mmorpg_persistence.journal WHERE zone_id=$1 AND timeline=$2 AND position <= $3 RETURNING byte_length) SELECT count(*)::bigint,coalesce(sum(byte_length),0)::bigint FROM removed", &[
                &i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.timeline)?, &through,
            ]).map_err(sql)?;
            let count: i64 = removed.get(0); let bytes: i64 = removed.get(1);
            transaction.execute("UPDATE mmorpg_persistence.streams SET retained_batches=retained_batches-$2,retained_bytes=retained_bytes-$3 WHERE zone_id=$1", &[&i64::from(self.fence.lease.zone_id.get()), &count, &bytes]).map_err(sql)?;
            Ok((unsigned(row.get("retained_bytes"))?.saturating_sub(unsigned(bytes)?), unsigned(row.get("retained_batches"))?.saturating_sub(unsigned(count)?)))
        }))?;
        self.retained = retained;
        self.confirm_commit()
    }
    /// Capture a stable reference before object I/O. Recovery verifies that it
    /// is still current when reading the suffix, so concurrent pruning cannot
    /// turn a missing range into a successful restore.
    pub(crate) fn checkpoint_reference(&mut self) -> Result<CheckpointReference, StoreError> {
        self.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                let row = check_fence(transaction, &self.fence, false, self.directory_fencing)?;
                let bytes: Option<Vec<u8>> = row.get("checkpoint_ref");
                let reference: CheckpointReference = serde_json::from_slice(
                    &bytes.ok_or_else(|| failure("zone has no committed checkpoint"))?,
                )
                .map_err(sql)?;
                reference.validate(&self.fence)?;
                if row.get::<_, Option<i64>>("checkpoint_position")
                    != Some(integer(reference.position)?)
                    || row.get::<_, Option<i64>>("checkpoint_tick")
                        != Some(integer(reference.tick)?)
                {
                    return Err(corrupt("checkpoint reference differs from stream cursor"));
                }
                Ok(reference)
            })
        })
    }

    /// The caller first verifies and decompresses the immutable object. This
    /// method only appends committed, contiguous, digest-checked journal rows;
    /// game-server remains the sole interpreter of commands and session state.
    pub(crate) fn recover_suffix(
        &mut self,
        reference: &CheckpointReference,
        mut image: RecoveryImage,
    ) -> Result<(u64, RecoveryImage), StoreError> {
        reference.validate(&self.fence)?;
        if image.current_tick != reference.tick {
            return Err(corrupt("checkpoint object tick differs from reference"));
        }
        self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            let stream = check_fence(transaction, &self.fence, false, self.directory_fencing)?;
            let encoded = serde_json::to_vec(reference).map_err(sql)?;
            if stream.get::<_, Option<Vec<u8>>>("checkpoint_ref").as_deref() != Some(encoded.as_slice()) {
                return Err(failure("checkpoint changed while fetching object; retry recovery"));
            }
            let last = unsigned(stream.get("last_position"))?;
            let last_tick = unsigned(stream.get("last_tick"))?;
            let count = last.checked_sub(reference.position).ok_or_else(|| corrupt("checkpoint ahead of journal"))?;
            let ticks = last_tick.checked_sub(reference.tick).ok_or_else(|| corrupt("checkpoint tick ahead of journal"))?;
            // A row ends a batch of one or more ticks (#1449): never more rows than ticks.
            if count > self.limits.max_retained_batches || ticks > self.limits.max_replay_ticks || count > ticks {
                return Err(corrupt("journal suffix exceeds recovery limits or has inconsistent ticks"));
            }
            // Inspect lengths before materializing bytea values. Holding the
            // stream share lock excludes normal journal commit/prune writers.
            let bounds = transaction.query_one(
                "SELECT count(*)::bigint,coalesce(sum(octet_length(replay)::bigint+octet_length(sessions)::bigint+64),0)::bigint,coalesce(max(octet_length(replay)::bigint+octet_length(sessions)::bigint+64),0)::bigint FROM mmorpg_persistence.journal WHERE zone_id=$1 AND timeline=$2 AND position>$3",
                &[&i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.timeline)?, &integer(reference.position)?],
            ).map_err(sql)?;
            if unsigned(bounds.get(0))? != count
                || unsigned(bounds.get(1))? > self.limits.max_retained_bytes
                || unsigned(bounds.get(2))? > self.limits.max_batch_bytes {
                return Err(corrupt("missing or oversized journal suffix"));
            }
            let rows = transaction.query(
                "SELECT position,tick,writer_epoch,replay,sessions,digest,byte_length FROM mmorpg_persistence.journal WHERE zone_id=$1 AND timeline=$2 AND position>$3 ORDER BY position",
                &[&i64::from(self.fence.lease.zone_id.get()), &integer(self.fence.timeline)?, &integer(reference.position)?],
            ).map_err(sql)?;
            let mut position = reference.position;
            for row in rows {
                position = position.checked_add(1).ok_or_else(|| corrupt("journal position overflow"))?;
                // The row's batch ends at its tick, after the previous row's (#1449).
                let tick = unsigned(row.get("tick"))?;
                let replay: Vec<u8> = row.get("replay");
                let sessions: Vec<u8> = row.get("sessions");
                let mut writer = self.fence.clone();
                writer.lease.epoch = unsigned(row.get("writer_epoch"))?;
                if unsigned(row.get("position"))? != position
                    || tick <= image.current_tick || tick > last_tick
                    || writer.lease.epoch == 0 || writer.lease.epoch > self.fence.lease.epoch
                    || unsigned(row.get("byte_length"))? != replay.len() as u64 + sessions.len() as u64 + 64
                    || row.get::<_, Vec<u8>>("digest") != digest_payload(&writer, position, tick, &replay, &sessions) {
                    return Err(corrupt("journal gap, context or digest mismatch"));
                }
                let suffix = ReplayLog::decode(&replay).map_err(sql)?;
                image.replay.append_journal(&suffix).map_err(sql)?;
                let metadata: SessionEnvelope = serde_json::from_slice(&sessions).map_err(sql)?;
                let (grace, sessions) = metadata.restore()?;
                image.current_tick = tick;
                image.reconnect_grace_ticks = grace;
                image.sessions = sessions;
            }
            if position != last || image.current_tick != last_tick {
                return Err(corrupt("journal suffix does not reach committed cursor"));
            }
            // Validate shared structural/session invariants before returning.
            image.encode().map_err(sql)?;
            Ok((position, image))
        }))
    }

    /// Load exact receipts relevant to the current/future lives, bounded before
    /// allocation. Quest completion receipts are character-global across worlds.
    ///
    /// Raid and cart incident receipts (#1128) load only from this world and zone, whose own
    /// counters number its incidents, and only at or above `floors`: an incident below them
    /// can never pay again here. Their rows stay, so a weaker world restore that rewinds the
    /// counters loads them again as future incidents and never pays them twice. The filter
    /// reads the incident from the stored receipt bytes: version, tag, big-endian `u32`.
    pub(crate) fn reward_receipts(
        &mut self,
        character: &CharacterId,
        lives: &std::collections::BTreeMap<mmorpg_core::CreatureId, u64>,
        floors: mmorpg_core::IncidentFloors,
        maximum: u32,
    ) -> Result<Vec<mmorpg_core::RewardKey>, StoreError> {
        if maximum == 0 {
            return Err(failure("reward receipt limit must be positive"));
        }
        let creatures: Vec<i64> = lives.keys().map(|id| i64::from(id.get())).collect();
        let generations: Vec<i64> = lives
            .values()
            .copied()
            .map(integer)
            .collect::<Result<_, _>>()?;
        self.entries.transaction(|store| {
            store.backend().with_sql(|transaction| {
                check_fence(transaction, &self.fence, false, self.directory_fencing)?;
                let rows = transaction
                    .query(
                        REWARD_RECEIPTS,
                        &[
                            &self.fence.world_id,
                            &i64::from(self.fence.lease.zone_id.get()),
                            &character.as_str(),
                            &creatures,
                            &generations,
                            &(i64::from(maximum) + 1),
                            &integer(mmorpg_protocol::MAX_REWARD_RECEIPT_BYTES as u64)?,
                            &i64::from(floors.raid),
                            &i64::from(floors.cart),
                        ],
                    )
                    .map_err(sql)?;
                within_receipt_bound(rows.len(), maximum)?;
                let mut keys = std::collections::BTreeSet::new();
                for row in rows {
                    let bytes: Option<Vec<u8>> = row.get("key");
                    let key = mmorpg_protocol::decode_reward_receipt(
                        &bytes.ok_or_else(|| corrupt("oversized reward receipt metadata"))?,
                    )
                    .map_err(sql)?;
                    let owner = CharacterId::new(row.get::<_, String>(1)).map_err(sql)?;
                    let world: String = row.get(2);
                    let zone: u32 = unsigned(row.get(3))?.try_into().map_err(sql)?;
                    let expected =
                        GrantId::for_reward(&world, mmorpg_core::ZoneId::new(zone), &owner, key)
                            .map_err(sql)?;
                    let source = key.creature_life();
                    if row.get::<_, String>(0) != expected.as_str()
                        || row.get::<_, bool>("world_owned") != key.world_owned()
                        || row.get::<_, Option<i64>>("source_creature")
                            != source.map(|(id, _)| i64::from(id.get()))
                        || row.get::<_, Option<i64>>("source_life")
                            != source.map(|(_, life)| integer(life)).transpose()?
                    {
                        return Err(corrupt(
                            "reward receipt metadata differs from stable grant identity",
                        ));
                    }
                    keys.insert(key);
                }
                Ok(keys.into_iter().collect())
            })
        })
    }

    #[cfg(test)]
    pub(crate) fn grant_ids(
        &mut self,
        character: Option<&CharacterId>,
    ) -> Result<Vec<GrantId>, StoreError> {
        self.entries.transaction(|store| store.backend().with_sql(|transaction| {
            check_fence(transaction, &self.fence, false, self.directory_fencing)?;
            let key = character.map(CharacterId::as_str);
            transaction.query("SELECT grant_id FROM mmorpg_persistence.grants WHERE world_id=$1::text::uuid AND ($2::text IS NULL OR character_id=$2) ORDER BY grant_id", &[&self.fence.world_id, &key]).map_err(sql)?.into_iter().map(|row| GrantId::new(row.get::<_, String>(0)).map_err(sql)).collect()
        }))
    }
}

/// Writes `writes` (sorted by character, under this zone writer's leases) with their grant
/// receipts, inside the caller's fenced transaction. Every written character is locked and
/// read at once and their records sent as one statement, so a commit's round trips stay
/// constant in its characters (#1359). A receipt commits with the record that holds its
/// reward (TECH-005, ADR 0023); `position` anchors it to the zone's stream.
fn write_characters(
    store: &mut CharacterStore<PostgresTransactionEntries<'_>>,
    fence: &StreamFence,
    position: u64,
    writes: &[CharacterWrite],
) -> Result<(), StoreError> {
    let ids: Vec<CharacterId> = writes
        .iter()
        .map(|write| write.lease.character_id.clone())
        .collect();
    store.prefetch(&ids)?;
    // Every receipt of the commit goes in one statement after the records (#1548): a
    // snapshot carries the grants of every in-zone character, and one statement each
    // made its transaction grow with the grants times the database's round trip.
    let mut receipts = GrantRows::default();
    let mut previous: Option<&CharacterId> = None;
    for write in writes {
        if previous.is_some_and(|id| id >= &write.lease.character_id)
            || write.lease.holder.zone_id != fence.lease.zone_id
            || write.lease.holder.zone_epoch != fence.lease.epoch
        {
            return Err(failure("invalid character write order or zone fence"));
        }
        previous = Some(&write.lease.character_id);
        let revision =
            store.commit_at_revision(&write.lease, write.expected_revision, &write.record)?;
        if write.release {
            store.release(&write.lease, None)?;
        }
        for grant in &write.grants {
            let key = grant.reward_key();
            let source = key.and_then(mmorpg_core::RewardKey::creature_life);
            receipts.grant.push(grant.as_str().to_owned());
            receipts
                .character
                .push(write.lease.character_id.as_str().to_owned());
            receipts.revision.push(integer(revision)?);
            receipts.key.push(
                key.map(mmorpg_protocol::encode_reward_receipt)
                    .transpose()
                    .map_err(sql)?,
            );
            receipts
                .creature
                .push(source.map(|(id, _)| i64::from(id.get())));
            receipts
                .life
                .push(source.map(|(_, life)| integer(life)).transpose()?);
            receipts
                .world_owned
                .push(key.is_some_and(mmorpg_core::RewardKey::world_owned));
        }
    }
    if receipts.grant.is_empty() {
        return Ok(());
    }
    store.backend().with_sql(|transaction| {
        let inserted = transaction.execute("INSERT INTO mmorpg_persistence.grants (grant_id,character_id,zone_id,world_id,timeline,journal_position,record_revision,reward_key,source_creature,source_life,world_owned) SELECT grant_id,character_id,$3,$4::text::uuid,$5,$6,record_revision,reward_key,source_creature,source_life,world_owned FROM unnest($1::text[],$2::text[],$7::bigint[],$8::bytea[],$9::bigint[],$10::bigint[],$11::boolean[]) AS receipts(grant_id,character_id,record_revision,reward_key,source_creature,source_life,world_owned) ON CONFLICT DO NOTHING", &[
            &receipts.grant, &receipts.character, &i64::from(fence.lease.zone_id.get()), &fence.world_id,
            &integer(fence.timeline)?, &integer(position)?, &receipts.revision, &receipts.key, &receipts.creature,
            &receipts.life, &receipts.world_owned,
        ]).map_err(sql)?;
        if inserted != receipts.grant.len() as u64 {
            return Err(failure("grant already committed; admission/recovery must load its durable deduplication state"));
        }
        Ok(())
    })
}

/// One commit's grant receipts, column by column, for a single `unnest` insert.
#[derive(Default)]
struct GrantRows {
    grant: Vec<String>,
    character: Vec<String>,
    revision: Vec<i64>,
    key: Vec<Option<Vec<u8>>>,
    creature: Vec<Option<i64>>,
    life: Vec<Option<i64>>,
    world_owned: Vec<bool>,
}

fn check_fence(
    transaction: &mut Transaction<'_>,
    fence: &StreamFence,
    write: bool,
    directory_fencing: bool,
) -> Result<Row, StoreError> {
    if directory_fencing {
        mmorpg_control_plane::postgres::ensure_writer_in(transaction, &fence.lease).map_err(sql)?;
    }
    let query = if write {
        "SELECT *,world_id::text AS world_key FROM mmorpg_persistence.streams WHERE zone_id=$1 FOR UPDATE"
    } else {
        "SELECT *,world_id::text AS world_key FROM mmorpg_persistence.streams WHERE zone_id=$1 FOR SHARE"
    };
    let row = transaction
        .query_opt(query, &[&i64::from(fence.lease.zone_id.get())])
        .map_err(sql)?
        .ok_or_else(|| failure("unknown zone journal"))?;
    if unsigned(row.get("writer_epoch"))? != fence.lease.epoch
        || row.get::<_, String>("writer_host") != fence.lease.host_id.as_str()
        || unsigned(row.get("timeline"))? != fence.timeline
        || row.get::<_, String>("world_key") != fence.world_id
        || row.get::<_, bool>("retired")
    {
        return Err(failure("stale zone journal fence"));
    }
    Ok(row)
}
fn digest_payload(
    fence: &StreamFence,
    position: u64,
    tick: u64,
    replay: &[u8],
    sessions: &[u8],
) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"mmorpg/journal/v1\0");
    digest.update(fence.lease.zone_id.get().to_be_bytes());
    for value in [fence.timeline, fence.lease.epoch, position, tick] {
        digest.update(value.to_be_bytes());
    }
    for bytes in [fence.world_id.as_bytes(), replay, sessions] {
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    digest.finalize().into()
}
#[cfg(test)]
fn digest_commit(
    payload: [u8; 32],
    writes: &[CharacterWrite],
    transfers: &TickTransfers,
) -> Result<[u8; 32], StoreError> {
    let mut digest = Sha256::new();
    // A tick without transfer steps keeps the digest it always had.
    if !transfers.cancels.is_empty() || !transfers.begins.is_empty() {
        digest.update(b"mmorpg/character-journal-transfers/v1\0");
        digest.update((transfers.cancels.len() as u64).to_be_bytes());
        for (id, transfer) in &transfers.cancels {
            digest.update((id.as_str().len() as u64).to_be_bytes());
            digest.update(id.as_str().as_bytes());
            digest.update(transfer.get().to_be_bytes());
        }
        digest.update((transfers.begins.len() as u64).to_be_bytes());
        for begin in &transfers.begins {
            let encoded =
                mmorpg_protocol::encode_character_transfer(&begin.transfer).map_err(sql)?;
            digest.update(begin.lease.generation.to_be_bytes());
            digest.update(begin.to.zone_id.get().to_be_bytes());
            digest.update(begin.to.zone_epoch.to_be_bytes());
            digest.update((encoded.len() as u64).to_be_bytes());
            digest.update(encoded);
        }
    }
    digest.update(b"mmorpg/character-journal-commit/v1\0");
    digest.update(payload);
    digest.update((writes.len() as u64).to_be_bytes());
    for write in writes {
        digest.update([u8::from(write.release)]);
        for value in [
            write.lease.generation,
            write.expected_revision,
            write.lease.holder.zone_epoch,
        ] {
            digest.update(value.to_be_bytes());
        }
        digest.update(write.lease.holder.zone_id.get().to_be_bytes());
        digest.update((write.lease.character_id.as_str().len() as u64).to_be_bytes());
        digest.update(write.lease.character_id.as_str().as_bytes());
        let record = mmorpg_protocol::encode_character_record(&write.record).map_err(sql)?;
        digest.update((record.len() as u64).to_be_bytes());
        digest.update(record);
        digest.update((write.grants.len() as u64).to_be_bytes());
        for grant in &write.grants {
            let key = grant
                .reward_key()
                .map(mmorpg_protocol::encode_reward_receipt)
                .transpose()
                .map_err(sql)?
                .unwrap_or_default();
            digest.update((key.len() as u64).to_be_bytes());
            digest.update(key);
            digest.update((grant.as_str().len() as u64).to_be_bytes());
            digest.update(grant.as_str().as_bytes());
        }
    }
    Ok(digest.finalize().into())
}
fn integer(value: u64) -> Result<i64, StoreError> {
    value.try_into().map_err(sql)
}
fn unsigned(value: i64) -> Result<u64, StoreError> {
    value
        .try_into()
        .map_err(|_| corrupt("negative persisted counter"))
}
/// Whether an admission that replays `receipts` stored receipts fits the zone's bound.
pub(super) fn within_receipt_bound(receipts: usize, maximum: u32) -> Result<(), StoreError> {
    if receipts as u64 > u64::from(maximum) {
        return Err(StoreError::AdmissionRefused(
            "the character's stored reward receipts exceed the zone's receipt bound",
        ));
    }
    Ok(())
}
fn failure(message: impl Into<String>) -> StoreError {
    StoreError::Backend(message.into())
}
fn corrupt(message: impl Into<String>) -> StoreError {
    StoreError::Corrupt(message.into())
}
fn sql(error: impl std::fmt::Display) -> StoreError {
    failure(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ZoneGameServerAdapter;
    use game_server::MatchRuntime;
    use mmorpg_characters::LeaseHolder;
    use mmorpg_control_plane::HostId;
    use mmorpg_core::{ClassChoice, PlayerClass, Sex, ZoneId, ZoneSimulation};

    fn raid(incident: u32) -> mmorpg_core::RewardKey {
        mmorpg_core::RewardKey::RaidParticipation { incident }
    }

    #[test]
    fn the_receipt_query_reads_incidents_where_the_encoding_puts_them() {
        // `reward_receipts` filters incident receipts on these bytes (#1128): version, tag
        // (7 raid participation, 8 raid defence, 11 cart defence), big-endian incident.
        let incident = 0x0102_0304;
        for (key, tag) in [
            (raid(incident), 7),
            (mmorpg_core::RewardKey::RaidDefence { incident }, 8),
            (mmorpg_core::RewardKey::CartDefence { incident }, 11),
        ] {
            let bytes = mmorpg_protocol::encode_reward_receipt(key).unwrap();
            assert_eq!(bytes[1..], [tag, 1, 2, 3, 4]);
        }
        for key in [
            mmorpg_core::RewardKey::QuestCompletion {
                quest: mmorpg_core::QuestId::new(1),
            },
            mmorpg_core::RewardKey::Discovery {
                area: mmorpg_core::AreaId::new(1),
            },
            mmorpg_core::RewardKey::Cache { cache: 1 },
        ] {
            let bytes = mmorpg_protocol::encode_reward_receipt(key).unwrap();
            assert!(bytes.len() != 6 || ![7, 8, 11].contains(&bytes[1]));
        }
    }

    /// The receipts of `REWARD_RECEIPTS`, as one condition over the whole table.
    const EVERY_RECEIPT: &str = "SELECT grant_id FROM mmorpg_persistence.grants WHERE reward_key IS NOT NULL AND ((world_id=$1::text::uuid AND zone_id=$2 AND (world_owned OR character_id=$3) AND EXISTS (SELECT 1 FROM unnest($4::bigint[],$5::bigint[]) AS lives(creature,life) WHERE source_creature=lives.creature AND source_life>=lives.life)) OR (character_id=$3 AND source_creature IS NULL AND CASE WHEN octet_length(reward_key)<>6 THEN true WHEN get_byte(reward_key,1) NOT IN (7,8,11) THEN true ELSE world_id=$1::text::uuid AND zone_id=$2 AND ((get_byte(reward_key,2)::bigint<<24)|(get_byte(reward_key,3)::bigint<<16)|(get_byte(reward_key,4)::bigint<<8)|get_byte(reward_key,5)::bigint) >= CASE get_byte(reward_key,1) WHEN 11 THEN $9::bigint ELSE $8::bigint END END)) AND octet_length(reward_key)::bigint<=$7 ORDER BY grant_id LIMIT $6";

    #[test]
    fn a_claim_finds_its_receipts_by_index_as_if_it_read_them_all() {
        let Ok(url) = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL") else {
            return;
        };
        let mut client = mmorpg_postgres::connect(&url).unwrap();
        migrate(&mut client).unwrap();
        let mut history = client.transaction().unwrap();
        // Rolled back at the end. The receipts need no characters' records, only their names.
        history
            .batch_execute(
                "SET LOCAL session_replication_role = replica;
                INSERT INTO mmorpg_persistence.grants (grant_id,character_id,zone_id,world_id,timeline,journal_position,record_revision,reward_key,source_creature,source_life,world_owned)
                SELECT 'history/'||kill||'/'||kind,'looter-'||kill%7,900000+(kill%11=0)::int,'00000000-0000-0000-0000-00000000f00d',0,0,1,decode('0102','hex'),kill%40,kill/40+1,kind<2
                FROM generate_series(0,9999) kill,generate_series(0,3) kind;
                INSERT INTO mmorpg_persistence.grants (grant_id,character_id,zone_id,world_id,timeline,journal_position,record_revision,reward_key)
                SELECT 'history/own/'||owner||'/'||n,'looter-'||owner,900000+(n%5=0)::int,'00000000-0000-0000-0000-00000000f00d',0,0,1,
                    decode('01'||(ARRAY['05','07','08','0b'])[n%4+1]||lpad(to_hex(n),8,'0'),'hex')
                FROM generate_series(0,6) owner,generate_series(0,59) n;
                ANALYZE mmorpg_persistence.grants;",
            )
            .unwrap();
        let world = "00000000-0000-0000-0000-00000000f00d";
        // From the lives still to come, over the last few, to the whole history of some.
        for (owner, zone, back, creatures, limit) in [
            ("looter-3", 900_000_i64, 0_i64, 40_i64, 4097_i64),
            ("looter-3", 900_000, 2, 40, 4097),
            ("looter-0", 900_001, 3, 45, 4097),
            ("looter-5", 900_000, 300, 6, 100_000),
            ("looter-5", 900_000, 2, 40, 9),
            ("nobody", 900_000, 1, 40, 4097),
            ("looter-1", 900_000, 0, 0, 4097),
        ] {
            let ids: Vec<i64> = (0..creatures).collect();
            let lives = vec![(251 - back).max(1); ids.len()];
            let mut found = |statement: &str| -> Vec<String> {
                history
                    .query(
                        statement,
                        &[
                            &world, &zone, &owner, &ids, &lives, &limit, &64_i64, &20_i64, &30_i64,
                        ],
                    )
                    .unwrap()
                    .iter()
                    .map(|row| row.get(0))
                    .collect()
            };
            assert_eq!(
                found(REWARD_RECEIPTS),
                found(EVERY_RECEIPT),
                "{owner} in {zone}, {back} lives back"
            );
        }
        let ids: Vec<i64> = (0..40).collect();
        let plan: Vec<String> = history
            .query(
                &format!("EXPLAIN {REWARD_RECEIPTS}"),
                &[
                    &world,
                    &900_000_i64,
                    &"looter-3",
                    &ids,
                    &vec![251_i64; 40],
                    &4097_i64,
                    &64_i64,
                    &20_i64,
                    &30_i64,
                ],
            )
            .unwrap()
            .iter()
            .map(|row| row.get(0))
            .collect();
        for index in ["grants_world_source", "grants_personal_source"] {
            assert!(plan.iter().any(|line| line.contains(index)), "{plan:#?}");
        }
        assert!(
            !plan.iter().any(|line| line.contains("Seq Scan on grants")),
            "{plan:#?}"
        );
    }

    #[test]
    fn postgres_journal_recovers_committed_suffix_and_fences_retired_writer() {
        let Ok(url) = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL") else {
            return;
        };
        let mut coordinator = mmorpg_postgres::connect(&url).unwrap();
        migrate(&mut coordinator).unwrap();
        migrate(&mut coordinator).unwrap();
        coordinator
            .execute("SELECT pg_advisory_lock($1)", &[&0x4d4d_5a4a_5445_5354_i64])
            .unwrap();
        // Serialize stream allocation across invocations of this database test.
        let zone_number: i64 = coordinator
            .query_one(
                "SELECT coalesce(max(zone_id),1000)+1 FROM mmorpg_persistence.streams",
                &[],
            )
            .unwrap()
            .get(0);
        let zone = ZoneId::new(zone_number.try_into().unwrap());
        let adapter = || ZoneGameServerAdapter::new(zone);
        let mut baseline = MatchRuntime::new_with_replay_capture(adapter(), 30);
        let image = baseline.checkpoint_replay().unwrap();
        let lease = ZoneLease {
            zone_id: zone,
            host_id: HostId::new("journal-test").unwrap(),
            epoch: 1,
            expires_at_tick: 1000,
        };
        let fence = install_writer(&mut coordinator, lease.clone(), 0).unwrap();
        assert!(
            install_writer(
                &mut coordinator,
                ZoneLease {
                    epoch: 2,
                    ..lease.clone()
                },
                1
            )
            .is_err()
        );
        let limits = JournalLimits {
            max_batch_bytes: 1024 * 1024,
            max_retained_bytes: 2 * 1024 * 1024,
            max_retained_batches: 2,
            max_replay_ticks: 2,
        };
        let mut journal = if let Ok(standby) = std::env::var("MMORPG_POSTGRES_STANDBY_URL") {
            PostgresJournal::connect_replicated(
                &url,
                &standby,
                fence.clone(),
                Duration::from_secs(5),
                limits,
            )
            .unwrap()
        } else {
            PostgresJournal::connect_development(
                &url,
                fence.clone(),
                Duration::from_secs(5),
                limits,
            )
            .unwrap()
        };
        let reference = CheckpointReference {
            version: 1,
            zone_id: zone.get(),
            world_id: fence.world_id.clone(),
            timeline: fence.timeline,
            position: 0,
            tick: 0,
            object_key: "test/checkpoint.zst".into(),
            sha256: [1; 32],
            byte_length: 1,
            content_revision: 0,
            protocol_id: 1,
            characters: Default::default(),
        };
        journal
            .publish_checkpoint(
                &super::super::checkpoints::VerifiedCheckpoint::for_sql_test(reference.clone()),
            )
            .unwrap();
        assert_eq!(journal.checkpoint_reference().unwrap(), reference);
        let mut live = MatchRuntime::new_with_replay_capture(adapter(), 30);
        let character = CharacterId::new(format!("journal-test-{zone_number}")).unwrap();
        let acquired = journal
            .characters(|store| {
                store.acquire(
                    &character,
                    LeaseHolder {
                        zone_id: zone,
                        zone_epoch: 1,
                    },
                )
            })
            .unwrap();
        let mut simulation =
            ZoneSimulation::with_content(zone, mmorpg_greyhaven::greyhaven_vale::content())
                .unwrap();
        simulation
            .create_character(
                1,
                ClassChoice {
                    class: PlayerClass::Warden,
                    sex: Sex::Male,
                },
            )
            .unwrap();
        let mut record = simulation.capture_character(1, character.clone()).unwrap();
        record.copper = 123;
        let writes = [CharacterWrite {
            lease: acquired.lease,
            expected_revision: 0,
            record: record.clone(),
            release: false,
            grants: [
                GrantId::new(format!("test/{zone_number}/reward")).unwrap(),
                GrantId::for_reward(
                    &fence.world_id,
                    zone,
                    &character,
                    mmorpg_core::RewardKey::LootMoney {
                        creature: mmorpg_core::CreatureId::new(7),
                        life: 2,
                    },
                )
                .unwrap(),
                GrantId::for_reward(
                    &fence.world_id,
                    zone,
                    &character,
                    mmorpg_core::RewardKey::KillExperience {
                        creature: mmorpg_core::CreatureId::new(7),
                        life: 2,
                    },
                )
                .unwrap(),
                GrantId::for_reward(
                    &fence.world_id,
                    zone,
                    &character,
                    mmorpg_core::RewardKey::QuestCompletion {
                        quest: mmorpg_core::QuestId::new(1),
                    },
                )
                .unwrap(),
                GrantId::for_reward(&fence.world_id, zone, &character, raid(1)).unwrap(),
                GrantId::for_reward(&fence.world_id, zone, &character, raid(2)).unwrap(),
            ]
            .into(),
        }];
        let snapshot = live.advance_tick().unwrap();
        let batch = SnapshotCommitBatch {
            match_id: crate::zone_match_id(zone).unwrap(),
            snapshot: snapshot.clone(),
            journal: live.replay_log().unwrap().clone(),
            checkpoint: live.checkpoint_replay().unwrap(),
        };
        assert_eq!(journal.commit_tick(0, &batch, &writes).unwrap(), 1);
        assert_eq!(journal.commit_tick(0, &batch, &writes).unwrap(), 1);
        assert_eq!(
            journal.grant_ids(Some(&character)).unwrap(),
            writes[0].grants.iter().cloned().collect::<Vec<_>>()
        );
        // Another zone's cart incident: its numbers are that zone's own (#1128).
        let foreign = mmorpg_core::ZoneId::new(zone.get() + 1_000_000);
        let cart = mmorpg_core::RewardKey::CartDefence { incident: 4 };
        coordinator
            .execute(
                "INSERT INTO mmorpg_persistence.grants (grant_id,character_id,zone_id,world_id,timeline,journal_position,record_revision,reward_key) VALUES ($1,$2,$3,$4::text::uuid,0,0,1,$5)",
                &[
                    &GrantId::for_reward(&fence.world_id, foreign, &character, cart)
                        .unwrap()
                        .as_str(),
                    &character.as_str(),
                    &i64::from(foreign.get()),
                    &fence.world_id,
                    &mmorpg_protocol::encode_reward_receipt(cart).unwrap(),
                ],
            )
            .unwrap();
        let lives = [(mmorpg_core::CreatureId::new(7), 2)].into();
        // Raid incident 1 can no longer pay; 2 still can.
        let floors = mmorpg_core::IncidentFloors { raid: 2, cart: 1 };
        assert_eq!(
            journal
                .reward_receipts(&character, &lives, floors, 4)
                .unwrap()
                .len(),
            4
        );
        assert!(
            journal
                .reward_receipts(&character, &lives, floors, 3)
                .is_err()
        );
        let later = [(mmorpg_core::CreatureId::new(7), 3)].into();
        let past = mmorpg_core::IncidentFloors { raid: 3, cart: 1 };
        assert_eq!(
            journal
                .reward_receipts(&character, &later, past, 4)
                .unwrap(),
            vec![mmorpg_core::RewardKey::QuestCompletion {
                quest: mmorpg_core::QuestId::new(1)
            }]
        );
        // A weaker restore rewinds the counters: both incidents are to come again and stay
        // refused; the other zone's cart day never loads here.
        let rewound = mmorpg_core::IncidentFloors { raid: 1, cart: 1 };
        assert_eq!(
            journal
                .reward_receipts(&character, &later, rewound, 4)
                .unwrap(),
            vec![
                mmorpg_core::RewardKey::QuestCompletion {
                    quest: mmorpg_core::QuestId::new(1)
                },
                raid(1),
                raid(2),
            ]
        );
        let other = CharacterId::new("other-receipt-owner").unwrap();
        assert_eq!(
            journal.reward_receipts(&other, &lives, floors, 4).unwrap(),
            vec![mmorpg_core::RewardKey::LootMoney {
                creature: mmorpg_core::CreatureId::new(7),
                life: 2
            }]
        );
        let committed = journal
            .characters(|store| store.committed(&character))
            .unwrap()
            .unwrap();
        assert_eq!(committed.record, record);
        assert_eq!(committed.revision, 1);
        if let Ok(standby) = std::env::var("MMORPG_POSTGRES_STANDBY_URL") {
            let profiles = CharacterStore::new(
                PostgresEntries::connect(&standby, Duration::from_secs(5)).unwrap(),
            );
            assert_eq!(
                profiles.committed(&character).unwrap().unwrap().record,
                record
            );
        }
        let (position, recovered) = journal.recover_suffix(&reference, image.clone()).unwrap();
        assert_eq!(position, 1);
        let restored = MatchRuntime::restore_from_recovery(adapter(), recovered).unwrap();
        assert_eq!(restored.snapshot().unwrap(), snapshot);
        coordinator.execute("UPDATE mmorpg_persistence.journal SET digest=decode(repeat('00',32),'hex') WHERE zone_id=$1", &[&zone_number]).unwrap();
        assert!(journal.recover_suffix(&reference, image).is_err());
        let latest = CheckpointReference {
            position: 1,
            tick: 1,
            object_key: "test/checkpoint-1.zst".into(),
            ..reference
        };
        journal
            .publish_checkpoint(
                &super::super::checkpoints::VerifiedCheckpoint::for_sql_test(latest.clone()),
            )
            .unwrap();
        journal.prune().unwrap();
        journal
            .publish_checkpoint(
                &super::super::checkpoints::VerifiedCheckpoint::for_sql_test(latest.clone()),
            )
            .unwrap();
        assert_eq!(
            journal.grant_ids(Some(&character)).unwrap().len(),
            writes[0].grants.len() + 1 // and the other zone's cart day
        );
        let retained: i64 = coordinator
            .query_one(
                "SELECT retained_batches FROM mmorpg_persistence.streams WHERE zone_id=$1",
                &[&zone_number],
            )
            .unwrap()
            .get(0);
        assert_eq!(retained, 0);
        let reset_reference = CheckpointReference {
            timeline: fence.timeline + 1,
            position: 0,
            tick: 0,
            object_key: "test/reset.zst".into(),
            sha256: [2; 32],
            ..latest
        };
        let reset = super::super::checkpoints::VerifiedWorldReset::for_sql_test(reset_reference);
        assert!(reset_retired_world(&mut coordinator, &fence, &reset).is_err());
        record_retirement(&mut coordinator, &fence).unwrap();
        record_retirement(&mut coordinator, &fence).unwrap();
        assert!(journal.commit_tick(0, &batch, &[]).is_err());
        let next = reset_retired_world(&mut coordinator, &fence, &reset).unwrap();
        assert_eq!(
            reset_retired_world(&mut coordinator, &fence, &reset).unwrap(),
            next
        );
        if let Ok(standby) = std::env::var("MMORPG_POSTGRES_STANDBY_URL") {
            let mut barrier =
                ReplicaBarrier::connect(&url, &standby, Duration::from_secs(5)).unwrap();
            barrier.confirm(&AtomicBool::new(false)).unwrap();
        }
        let successor =
            install_writer(&mut coordinator, ZoneLease { epoch: 2, ..lease }, 1).unwrap();
        assert_eq!(successor.world_id, fence.world_id);
        assert_eq!(successor.timeline, fence.timeline + 1);
        assert!(journal.checkpoint_reference().is_err());
        let mut restarted = if let Ok(standby) = std::env::var("MMORPG_POSTGRES_STANDBY_URL") {
            PostgresJournal::connect_replicated(
                &url,
                &standby,
                successor,
                Duration::from_secs(5),
                limits,
            )
            .unwrap()
        } else {
            PostgresJournal::connect_development(&url, successor, Duration::from_secs(5), limits)
                .unwrap()
        };
        assert_eq!(
            restarted
                .reward_receipts(&character, &lives, rewound, 8)
                .unwrap()
                .len(),
            5 // the reset world's raids are still to come
        );
        let reacquired = restarted
            .characters(|store| {
                store.acquire(
                    &character,
                    LeaseHolder {
                        zone_id: zone,
                        zone_epoch: 2,
                    },
                )
            })
            .unwrap();
        let mut duplicate = writes[0].clone();
        duplicate.lease = reacquired.lease;
        duplicate.expected_revision = reacquired.revision;
        duplicate.record.copper += 123;
        // Even a stale/weaker world that attempts the grant again cannot commit
        // another mutation: grant receipts survive the discarded journal timeline.
        assert!(restarted.commit_tick(0, &batch, &[duplicate]).is_err());
        let committed = restarted
            .characters(|store| store.committed(&character))
            .unwrap()
            .unwrap();
        assert_eq!((committed.revision, committed.record.copper), (1, 123));
        assert_eq!(restarted.checkpoint_reference().unwrap().position, 0);
    }
}
