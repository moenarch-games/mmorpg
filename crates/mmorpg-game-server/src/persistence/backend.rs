//! Global backend composition (TECH-006): independent directory commands and
//! character queries, sharing PostgreSQL but never calling a zone simulation.
//! All I/O runs on an application-owned blocking worker. This is an internal
//! service port; authentication, public routing and primary promotion are outside
//! this module. Only the configured confirmed standby may supply profile facts.
use super::{
    postgres::{self, StreamFence},
    replication::ReplicaBarrier,
};
use ::postgres::Client;
use mmorpg_characters::{Committed, PostgresEntries, StoreError};
use mmorpg_control_plane::{
    HostId, LocalZonePermit,
    postgres::{self as directory, UnconfirmedZoneGrant},
};
use mmorpg_core::{CharacterId, ZoneId};
use mmorpg_postgres::{Canceller, Connection, Target};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(crate) struct BackendConfig {
    pub coordinator_primary_url: String,
    /// Production's physical standby. Without one (the trusted-LAN host, #1139)
    /// a grant is as durable as the primary, and profile reads are refused.
    pub standby: Option<BackendStandby>,
    pub timeout: Duration,
}

#[derive(Clone)]
pub(crate) struct BackendStandby {
    pub coordinator_url: String,
    pub character_url: String,
}

/// What a starting host does with an unretired grant its own host ID holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OwnGrant {
    /// Refuse: an operator retires it (`MMORPG_PERSISTENCE_MODE=retire`).
    Refuse,
    /// Take it back once it expired unrenewed by the database clock (#1097), or
    /// at once when the operator vouches the previous process stopped.
    TakeBack { confirmed_stopped: bool },
}

/// Constructed only after the directory grant and journal fence are committed
/// together and the configured standby has durably received and replayed them.
pub(crate) struct ConfirmedZoneGrant {
    grant: UnconfirmedZoneGrant,
    fence: StreamFence,
    permit: Arc<LocalZonePermit>,
}
impl ConfirmedZoneGrant {
    pub(crate) fn fence(&self) -> &StreamFence {
        &self.fence
    }
    pub(crate) fn permit(&self) -> Arc<LocalZonePermit> {
        Arc::clone(&self.permit)
    }
}

pub(crate) struct GlobalBackend {
    coordinator: Client,
    coordinator_canceller: Canceller,
    replication: Option<ReplicaBarrier>,
    profiles: Option<PostgresEntries>,
    cancelled: Arc<AtomicBool>,
    fenced: bool,
}
impl GlobalBackend {
    pub(crate) fn connect(config: BackendConfig) -> Result<Self, StoreError> {
        if config.timeout.is_zero() {
            return Err(error("global backend timeout must be positive"));
        }
        let mut target = Target::parse(&config.coordinator_primary_url).map_err(error)?;
        target.config_mut().connect_timeout(config.timeout);
        let Connection {
            client: mut coordinator,
            canceller: coordinator_canceller,
        } = target.connect().map_err(error)?;
        let millis = config.timeout.as_millis().max(1);
        coordinator
            .batch_execute(&format!(
                "SET statement_timeout={millis}; SET lock_timeout={millis}"
            ))
            .map_err(error)?;
        // Connection never performs schema changes. Operators explicitly run
        // the directory/journal migrations with the independently privileged role.
        mmorpg_postgres::require_schema(
            &mut coordinator,
            "mmorpg_coordination",
            directory::SCHEMA_VERSION,
        )
        .map_err(error)?;
        mmorpg_postgres::require_schema(
            &mut coordinator,
            "mmorpg_persistence",
            postgres::SCHEMA_VERSION,
        )
        .map_err(error)?;
        let (replication, profiles) = match &config.standby {
            Some(standby) => {
                let mut replication = ReplicaBarrier::connect(
                    &config.coordinator_primary_url,
                    &standby.coordinator_url,
                    config.timeout,
                )?;
                replication.confirm(&AtomicBool::new(false))?;
                let profiles = PostgresEntries::connect(&standby.character_url, config.timeout)?;
                (Some(replication), Some(profiles))
            }
            None => (None, None),
        };
        Ok(Self {
            coordinator,
            coordinator_canceller,
            replication,
            profiles,
            cancelled: Arc::new(AtomicBool::new(false)),
            fenced: false,
        })
    }
    pub(super) fn set_cancellation(&mut self, flag: Arc<AtomicBool>) {
        self.cancelled = flag;
    }
    pub(super) fn cancellers(&self) -> Vec<mmorpg_postgres::Canceller> {
        let mut tokens = vec![self.coordinator_canceller.clone()];
        tokens.extend(self.profiles.as_ref().map(PostgresEntries::canceller));
        if let Some(replication) = &self.replication {
            tokens.extend(replication.cancellers());
        }
        tokens
    }
    pub(crate) fn assignment(
        &mut self,
        zone: ZoneId,
    ) -> Result<Option<directory::StoredAssignment>, StoreError> {
        directory::read_assignment(&mut self.coordinator, zone).map_err(error)
    }
    pub(crate) fn retired_fence(
        &mut self,
        zone: ZoneId,
        expected_epoch: Option<u64>,
    ) -> Result<StreamFence, StoreError> {
        let assignment = self
            .assignment(zone)?
            .ok_or_else(|| error("zone has no directory assignment"))?;
        if !assignment.retired
            || expected_epoch.is_some_and(|epoch| epoch != assignment.lease.epoch)
        {
            return Err(error("expected zone writer is not confirmed retired"));
        }
        let row = self.coordinator.query_one("SELECT writer_host,writer_epoch,world_id::text,timeline,retired FROM mmorpg_persistence.streams WHERE zone_id=$1", &[&i64::from(zone.get())]).map_err(error)?;
        if !row.get::<_, bool>(4)
            || row.get::<_, String>(0) != assignment.lease.host_id.as_str()
            || row.get::<_, i64>(1) != i64::try_from(assignment.lease.epoch).map_err(error)?
        {
            return Err(error("retired directory and journal assignments disagree"));
        }
        Ok(StreamFence {
            lease: assignment.lease,
            world_id: row.get(2),
            timeline: u64::try_from(row.get::<_, i64>(3)).map_err(error)?,
        })
    }
    /// The committed checkpoint reference of `fence`'s stream and its journal's last
    /// position (#1357): the upgrade step converts only a checkpoint the journal ends at.
    pub(crate) fn stream_checkpoint(
        &mut self,
        fence: &StreamFence,
    ) -> Result<(postgres::CheckpointReference, u64), StoreError> {
        let row = self
            .coordinator
            .query_one(
                "SELECT checkpoint_ref,last_position,checkpoint_position FROM mmorpg_persistence.streams WHERE zone_id=$1",
                &[&i64::from(fence.lease.zone_id.get())],
            )
            .map_err(error)?;
        let reference: postgres::CheckpointReference = serde_json::from_slice(
            &row.get::<_, Option<Vec<u8>>>(0)
                .ok_or_else(|| error("the zone has no committed checkpoint"))?,
        )
        .map_err(error)?;
        reference.validate(fence)?;
        if row.get::<_, Option<i64>>(2) != Some(i64::try_from(reference.position).map_err(error)?) {
            return Err(error("checkpoint reference differs from stream cursor"));
        }
        Ok((
            reference,
            u64::try_from(row.get::<_, i64>(1)).map_err(error)?,
        ))
    }
    /// A zone's directory grant and journal stream for the operator (#1358): who writes
    /// it at which epoch, whether that grant is still renewed, and where its journal and
    /// checkpoint stand. Read-only; works for a peer host's zone too.
    pub(crate) fn operator_zone(&mut self, zone: ZoneId) -> Result<serde_json::Value, StoreError> {
        let id = i64::from(zone.get());
        let grant = self
            .coordinator
            .query_opt(
                "SELECT epoch,host_id,retired,expires_at>now(),GREATEST(0,extract(epoch FROM expires_at-now())*1000)::bigint FROM mmorpg_coordination.zones WHERE zone_id=$1",
                &[&id],
            )
            .map_err(error)?
            .map(|row| {
                serde_json::json!({
                    "epoch": row.get::<_, i64>(0),
                    "host": row.get::<_, String>(1),
                    "retired": row.get::<_, bool>(2),
                    "renewed": row.get::<_, bool>(3),
                    "expiresInMs": row.get::<_, i64>(4),
                })
            });
        let stream = self
            .coordinator
            .query_opt(
                "SELECT timeline,writer_host,writer_epoch,retired,last_position,last_tick,checkpoint_tick,retained_batches,retained_bytes FROM mmorpg_persistence.streams WHERE zone_id=$1",
                &[&id],
            )
            .map_err(error)?
            .map(|row| {
                serde_json::json!({
                    "timeline": row.get::<_, i64>(0),
                    "writerHost": row.get::<_, String>(1),
                    "writerEpoch": row.get::<_, i64>(2),
                    "retired": row.get::<_, bool>(3),
                    "lastPosition": row.get::<_, i64>(4),
                    "lastTick": row.get::<_, i64>(5),
                    "checkpointTick": row.get::<_, Option<i64>>(6),
                    "retainedBatches": row.get::<_, i64>(7),
                    "retainedBytes": row.get::<_, i64>(8),
                })
            });
        Ok(serde_json::json!({"grant": grant, "stream": stream}))
    }
    /// Explicit operator path after the source process is stopped. It cannot
    /// resume a persisted assignment or infer retirement from lease expiry.
    pub(crate) fn confirm_stopped_assignment(
        &mut self,
        zone: ZoneId,
        expected_epoch: u64,
    ) -> Result<(), StoreError> {
        let assignment = self
            .assignment(zone)?
            .ok_or_else(|| error("unknown zone assignment"))?;
        if assignment.lease.epoch != expected_epoch {
            return Err(error("zone epoch changed"));
        }
        let row = self
            .coordinator
            .query_one(
                "SELECT world_id::text,timeline FROM mmorpg_persistence.streams WHERE zone_id=$1",
                &[&i64::from(zone.get())],
            )
            .map_err(error)?;
        let fence = StreamFence {
            lease: assignment.lease,
            world_id: row.get(0),
            timeline: u64::try_from(row.get::<_, i64>(1)).map_err(error)?,
        };
        let mut transaction = self.coordinator.transaction().map_err(error)?;
        directory::retire_in(&mut transaction, &fence.lease).map_err(error)?;
        postgres::record_retirement_in(&mut transaction, &fence)?;
        if let Err(cause) = transaction.commit() {
            self.fenced = true;
            return Err(error(cause));
        }
        self.confirm()
    }
    pub(crate) fn reset_retired(
        &mut self,
        previous: &StreamFence,
        checkpoint: &super::checkpoints::VerifiedWorldReset,
    ) -> Result<StreamFence, StoreError> {
        self.ready()?;
        self.retired_fence(previous.lease.zone_id, Some(previous.lease.epoch))?;
        let next = postgres::reset_retired_world(&mut self.coordinator, previous, checkpoint)?;
        self.confirm()?;
        Ok(next)
    }
    fn ready(&self) -> Result<(), StoreError> {
        if self.fenced {
            Err(error(
                "global backend authority is fenced after an uncertain commit",
            ))
        } else {
            Ok(())
        }
    }
    fn confirm(&mut self) -> Result<(), StoreError> {
        let Some(replication) = &mut self.replication else {
            return Ok(());
        };
        if let Err(cause) = replication.confirm(&self.cancelled) {
            self.fenced = true;
            return Err(cause);
        }
        Ok(())
    }
    /// Retires the unretired grant `previous` that this host ID's earlier
    /// process left behind (#1097), its journal writer with it, under
    /// [`OwnGrant::TakeBack`]. The matching ID alone proves nothing: that
    /// process may be hung, not stopped, and would keep simulating the zone.
    /// So unless the operator vouches that it stopped, the grant must first
    /// expire unrenewed by the database clock. A running host stops serving
    /// before its grant's deadline by its own clock (its permit lapses), so an
    /// expired grant has no writer left; a grant renewed meanwhile has one.
    /// `Ok(false)` while it is still valid.
    pub(crate) fn retire_own(
        &mut self,
        previous: &mmorpg_control_plane::ZoneLease,
        confirmed_stopped: bool,
    ) -> Result<bool, StoreError> {
        self.ready()?;
        let zone = i64::from(previous.zone_id.get());
        let mut transaction = self.coordinator.transaction().map_err(error)?;
        let retired = if confirmed_stopped {
            directory::retire_in(&mut transaction, previous).map_err(error)?;
            true
        } else {
            directory::retire_expired_in(&mut transaction, previous).map_err(error)?
        };
        if !retired {
            return Ok(false);
        }
        // Its journal writer, if it had one (a zone served without persistence had none).
        let stream = transaction
            .query_opt(
                "SELECT world_id::text,timeline,writer_epoch,retired FROM mmorpg_persistence.streams WHERE zone_id=$1",
                &[&zone],
            )
            .map_err(error)?;
        if let Some(row) = stream
            && !row.get::<_, bool>(3)
            && row.get::<_, i64>(2) == i64::try_from(previous.epoch).map_err(error)?
        {
            let fence = StreamFence {
                lease: previous.clone(),
                world_id: row.get(0),
                timeline: u64::try_from(row.get::<_, i64>(1)).map_err(error)?,
            };
            postgres::record_retirement_in(&mut transaction, &fence)?;
        }
        if let Err(cause) = transaction.commit() {
            self.fenced = true;
            return Err(error(cause));
        }
        self.confirm()?;
        Ok(true)
    }
    pub(crate) fn grant(
        &mut self,
        zone: ZoneId,
        host: HostId,
        expected_epoch: u64,
        ttl: Duration,
    ) -> Result<ConfirmedZoneGrant, StoreError> {
        self.ready()?;
        let requested_at = Instant::now();
        let mut transaction = self.coordinator.transaction().map_err(error)?;
        let grant = directory::acquire_in(
            &mut transaction,
            zone,
            host,
            expected_epoch,
            ttl,
            requested_at,
        )
        .map_err(error)?;
        let fence =
            postgres::install_writer_in(&mut transaction, grant.lease().clone(), expected_epoch)?;
        if let Err(cause) = transaction.commit() {
            self.fenced = true;
            return Err(error(cause));
        }
        self.confirm()?;
        let permit = match LocalZonePermit::from_confirmed_lease(
            grant.lease().clone(),
            grant.requested_at(),
            grant.valid_for(),
        ) {
            Ok(permit) => Arc::new(permit),
            Err(cause) => {
                self.fenced = true;
                return Err(error(cause));
            }
        };
        Ok(ConfirmedZoneGrant {
            grant,
            fence,
            permit,
        })
    }
    pub(crate) fn renew(
        &mut self,
        active: &mut ConfirmedZoneGrant,
        ttl: Duration,
    ) -> Result<(), StoreError> {
        let result = self.renew_inner(active, ttl);
        if result.is_err() {
            let _ = active.permit.revoke();
        }
        result
    }
    fn renew_inner(
        &mut self,
        active: &mut ConfirmedZoneGrant,
        ttl: Duration,
    ) -> Result<(), StoreError> {
        self.ready()?;
        active
            .permit
            .ensure_current(active.fence.lease.zone_id)
            .map_err(error)?;
        let requested_at = Instant::now();
        let mut transaction = self.coordinator.transaction().map_err(error)?;
        let renewed = directory::renew_in(&mut transaction, &active.grant, ttl, requested_at)
            .map_err(error)?;
        if let Err(cause) = transaction.commit() {
            self.fenced = true;
            return Err(error(cause));
        }
        self.confirm()?;
        active
            .permit
            .renew_confirmed(renewed.lease(), renewed.requested_at(), renewed.valid_for())
            .map_err(error)?;
        active.fence.lease = renewed.lease().clone();
        active.grant = renewed;
        Ok(())
    }
    /// Call after stopping/joining the source host and its storage worker. The
    /// shared local permit is revoked before any ownership metadata changes.
    pub(crate) fn retire_after_stop(
        &mut self,
        active: &ConfirmedZoneGrant,
    ) -> Result<(), StoreError> {
        active.permit.revoke().map_err(error)?;
        let mut transaction = self.coordinator.transaction().map_err(error)?;
        directory::retire_in(&mut transaction, active.grant.lease()).map_err(error)?;
        postgres::record_retirement_in(&mut transaction, &active.fence)?;
        if let Err(cause) = transaction.commit() {
            self.fenced = true;
            return Err(error(cause));
        }
        self.confirm()
    }
    /// CQRS read: no zone lookup, RPC or simulation access. A fixed read-only
    /// standby snapshot excludes later unconfirmed primary writes even if this
    /// physical standby is promoted while the query is running.
    pub(crate) fn committed_character(
        &mut self,
        id: &CharacterId,
    ) -> Result<Option<Committed>, StoreError> {
        let (Some(replication), Some(profiles)) = (&self.replication, &mut self.profiles) else {
            return Err(error("profile reads need the configured standby"));
        };
        profiles.transaction(|store| {
            store.backend().with_sql(|transaction| {
                transaction
                    .batch_execute("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                    .map_err(error)?;
                replication.ensure_standby_snapshot(transaction)
            })?;
            store.committed(id)
        })
    }
}
fn error(cause: impl std::fmt::Display) -> StoreError {
    StoreError::Backend(cause.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::postgres::{JournalLimits, PostgresJournal};
    use mmorpg_characters::LeaseHolder;
    use mmorpg_core::{ClassChoice, PlayerClass, Sex, ZoneSimulation};
    use mmorpg_greyhaven::greyhaven_vale;

    fn role(url: &str, role: &str) -> String {
        let separator = if url.contains('?') { '&' } else { '?' };
        format!("{url}{separator}options=-c%20role%3D{role}")
    }
    #[test]
    fn global_backend_confirms_atomic_grants_and_reads_profiles_without_a_zone_host() {
        let (Ok(primary), Ok(standby)) = (
            std::env::var("MMORPG_CHARACTERS_POSTGRES_URL"),
            std::env::var("MMORPG_POSTGRES_STANDBY_URL"),
        ) else {
            return;
        };
        let mut admin = mmorpg_postgres::connect(&primary).unwrap();
        postgres::migrate(&mut admin).unwrap();
        admin
            .execute("SELECT pg_advisory_lock($1)", &[&0x4d4d_5a4a_5445_5354_i64])
            .unwrap();
        let number: i64 = admin.query_one("SELECT greatest(coalesce((SELECT max(zone_id) FROM mmorpg_persistence.streams),1000),coalesce((SELECT max(zone_id) FROM mmorpg_coordination.zones),1000))+1", &[]).unwrap().get(0);
        let zone = ZoneId::new(number.try_into().unwrap());
        let config = BackendConfig {
            coordinator_primary_url: role(&primary, "mmorpg_zone_coordinator"),
            standby: Some(BackendStandby {
                coordinator_url: role(&standby, "mmorpg_zone_coordinator"),
                character_url: role(&standby, "mmorpg_character_profiles"),
            }),
            timeout: Duration::from_secs(5),
        };
        let mut backend = GlobalBackend::connect(config).unwrap();
        // An existing conflicting journal fence must roll back acquisition of
        // the independently owned directory grant in the same transaction.
        let collision = ZoneId::new(zone.get() + 1);
        admin.execute("INSERT INTO mmorpg_persistence.streams (zone_id,writer_host,writer_epoch) VALUES ($1,'unretired-reference-writer',77)", &[&i64::from(collision.get())]).unwrap();
        assert!(
            backend
                .grant(
                    collision,
                    HostId::new("new-process").unwrap(),
                    0,
                    Duration::from_secs(30)
                )
                .is_err()
        );
        let count: i64 = admin
            .query_one(
                "SELECT count(*)::bigint FROM mmorpg_coordination.zones WHERE zone_id=$1",
                &[&i64::from(collision.get())],
            )
            .unwrap()
            .get(0);
        assert_eq!(count, 0);
        let mut grant = backend
            .grant(
                zone,
                HostId::new("backend-test").unwrap(),
                0,
                Duration::from_secs(30),
            )
            .unwrap();
        grant.permit().ensure_current(zone).unwrap();
        assert!(
            backend
                .grant(
                    zone,
                    HostId::new("duplicate-process").unwrap(),
                    1,
                    Duration::from_secs(30)
                )
                .is_err()
        );
        backend.renew(&mut grant, Duration::from_secs(40)).unwrap();
        let limits = JournalLimits {
            max_batch_bytes: 1024 * 1024,
            max_retained_bytes: 2 * 1024 * 1024,
            max_retained_batches: 100,
            max_replay_ticks: 100,
        };
        let mut journal = PostgresJournal::connect_production(
            &role(&primary, "mmorpg_zone_journal"),
            &role(&standby, "mmorpg_zone_journal"),
            grant.fence().clone(),
            Duration::from_secs(5),
            limits,
        )
        .unwrap();
        let character = CharacterId::new(format!("backend-profile-{}", zone.get())).unwrap();
        let mut zone_state = ZoneSimulation::with_content(zone, greyhaven_vale::content()).unwrap();
        zone_state
            .create_character(
                1,
                ClassChoice {
                    class: PlayerClass::Warden,
                    sex: Sex::Male,
                },
            )
            .unwrap();
        let mut record = zone_state.capture_character(1, character.clone()).unwrap();
        record.copper = 77;
        journal
            .characters(|store| {
                let acquired = store.acquire(
                    &character,
                    LeaseHolder {
                        zone_id: zone,
                        zone_epoch: grant.fence().lease.epoch,
                    },
                )?;
                store.commit(&acquired.lease, &record)
            })
            .unwrap();
        let profile = backend.committed_character(&character).unwrap().unwrap();
        assert_eq!(profile.record, record);
        assert_eq!(profile.revision, 1);
        let mut query_only = admin.transaction().unwrap();
        query_only
            .batch_execute("SET LOCAL ROLE mmorpg_character_profiles")
            .unwrap();
        assert!(
            query_only
                .execute(
                    "UPDATE mmorpg_characters.entries SET entry=entry WHERE character_id=$1",
                    &[&character.as_str()]
                )
                .is_err()
        );
        query_only.rollback().unwrap();
        backend.retire_after_stop(&grant).unwrap();
        assert!(grant.permit().ensure_current(zone).is_err());
        assert!(journal.characters(|_| Ok(())).is_err());
        // A fresh process gets a greater epoch and keeps the persistence stream.
        let successor = backend
            .grant(
                zone,
                HostId::new("successor-process").unwrap(),
                1,
                Duration::from_secs(30),
            )
            .unwrap();
        assert_eq!(successor.fence().lease.epoch, 2);
        assert_eq!(successor.fence().world_id, grant.fence().world_id);
        assert_eq!(
            backend
                .committed_character(&character)
                .unwrap()
                .unwrap()
                .record
                .copper,
            77
        );
        backend.retire_after_stop(&successor).unwrap();
    }
}
