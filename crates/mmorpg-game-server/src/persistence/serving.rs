//! The durable zone host (#1139): zone grants, hot zone state in memory with cold
//! character writes and snapshots fenced by the zone grant (ADR 0023), and, when
//! configured, cross-zone handoff with its peer hosts. Two storage setups share it: production's
//! (physical standbys, S3 checkpoints, `MMORPG_PERSISTENCE_MODE`) and the trusted-LAN
//! host's (one PostgreSQL, a checkpoint directory, `MMORPG_HANDOFF_DATABASE_URL`).
//! Public authentication/routing remains outside this local application boundary.
use super::{
    backend::{BackendConfig, BackendStandby, GlobalBackend, OwnGrant},
    checkpoints::{CheckpointLimits, CheckpointObjects, S3Config},
    global_worker::BackendWorker,
    hosted::{
        CheckpointStore, CrashLoss, Durability, HostedHandoffs, HostedPersistence,
        HostedPersistenceConfig, PersistenceWorker, Startup,
    },
    postgres::JournalLimits,
    turns::PlayerTurns,
    wal::WalSettings,
    zone_lifecycle::{ZoneLifecycle, ZoneServices},
};
use crate::handoff::HandoffStore;
use crate::handoff_host::{HandoffHost, HostCharacters, LocalZone, ZoneRoute};
use crate::instance::{InstanceChannel, InstanceService, InstanceZone};
use crate::off_runtime::{OffRuntime, spawn_dropping_off_runtime};
use crate::settings::{DurableSettings, HostSettings};
use crate::{HandoffChannel, ZoneGameServerAdapter, zone_match_id};
use game_server::{
    ControlContext, ControlServiceError, DurablePublication, LiveMatchHost, MatchControlService,
    MatchHost, MatchHostStatusConfig, MatchHostWebTransportConfig, MatchId, MatchRuntime, PlayerId,
    SnapshotCommitBatch, SnapshotCommitFuture, SnapshotCommitter, SnapshotPersistence,
};
use mmorpg_characters::{CharacterLease, StoreError};
use mmorpg_control_plane::party::{LocalParties, PartyDirectory};
use mmorpg_control_plane::postgres::{PostgresHandoffs, PostgresInstances, PostgresParties};
use mmorpg_control_plane::shared_directory::DirectoryAuthority;
use mmorpg_core::{CharacterId, ZoneId};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;
fn message(cause: impl std::fmt::Display) -> String {
    cause.to_string()
}
/// A setting (`crate::settings`, read once by the host) this mode cannot run without.
fn required(name: &str, value: &Option<String>) -> Result<String> {
    let value = value
        .clone()
        .ok_or_else(|| format!("{name} must be configured"))?;
    if value.is_empty() {
        return Err(format!("{name} must not be empty").into());
    }
    Ok(value)
}
/// How durable commits pace the simulation (#1449, game-server ADR 0016/0017):
/// `MMORPG_MAX_UNCOMMITTED_MS` bounds how far a zone runs ahead of its last durable commit
/// (default one second, at most [`crate::outbox::MAX_UNCOMMITTED`]; 0 commits every tick
/// before the next), and `MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES` limits a committed
/// checkpoint's canonical snapshot (default 8 MiB).
fn commit_pacing(settings: &DurableSettings) -> Result<(Duration, usize)> {
    let window = Duration::from_millis(settings.max_uncommitted_ms);
    if window > crate::outbox::MAX_UNCOMMITTED {
        return Err(format!(
            "MMORPG_MAX_UNCOMMITTED_MS must be at most {}",
            crate::outbox::MAX_UNCOMMITTED.as_millis()
        )
        .into());
    }
    let snapshot_bytes = settings.checkpoint_max_snapshot_bytes;
    if snapshot_bytes == 0 || snapshot_bytes > game_server::MAX_CANONICAL_SNAPSHOT_PAYLOAD_BYTES {
        return Err(format!(
            "MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES must be between 1 and {}",
            game_server::MAX_CANONICAL_SNAPSHOT_PAYLOAD_BYTES
        )
        .into());
    }
    Ok((window, snapshot_bytes))
}
/// How much a crash may lose (ADR 0023): `MMORPG_CRASH_LOSS=selective` (the default) appends
/// important outcomes at once and transient state every `MMORPG_WAL_TRANSIENT_TICKS` (default
/// 300, 5 s) to a local write-ahead log in `MMORPG_WAL_DIR`, synced every `MMORPG_WAL_SYNC_MS`
/// (default 100), which recovery applies to the store after the snapshot; `snapshot` rolls a
/// crashed zone back to its last snapshot; `events` also writes every reward to the database
/// at once; `wal` (a diagnostic baseline) appends every batch's inputs to the log and replays
/// them. A policy with a log refuses to start without `MMORPG_WAL_DIR`.
pub(crate) fn crash_loss(settings: &DurableSettings) -> Result<(CrashLoss, Option<WalSettings>)> {
    let policy = match &settings.crash_loss {
        Some(value) => CrashLoss::parse(value)?,
        None => CrashLoss::default(),
    };
    let dir = (settings.wal_dir.clone()).filter(|dir| !dir.as_os_str().is_empty());
    let wal = match (policy.logs(), dir) {
        (true, Some(dir)) => Some(WalSettings {
            dir,
            sync: millis("MMORPG_WAL_SYNC_MS", settings.wal_sync_ms)?,
            transient_ticks: match settings.wal_transient_ticks {
                0 => return Err("MMORPG_WAL_TRANSIENT_TICKS must be positive".into()),
                ticks => ticks,
            },
        }),
        (true, None) => {
            return Err(format!(
                "MMORPG_CRASH_LOSS={}{} needs MMORPG_WAL_DIR, a directory on the host's own disk (or choose MMORPG_CRASH_LOSS=snapshot or events)",
                policy.name(),
                if settings.crash_loss.is_none() { " (the default)" } else { "" }
            )
            .into());
        }
        // Only `selective` and `wal` keep a log; the others leave a configured directory alone.
        (false, _) => None,
    };
    Ok((policy, wal))
}
/// A duration setting this host requires positive.
fn millis(name: &str, value: u64) -> Result<Duration> {
    if value == 0 {
        return Err(format!("{name} must be positive").into());
    }
    Ok(Duration::from_millis(value))
}

/// Global routing for a durable host (#1356): `MMORPG_PUBLIC_URL` names the origin clients
/// reach its WebTransport listener at; `MMORPG_HOST_HEARTBEAT_TTL_MS` bounds its liveness.
fn route_settings(
    route_prefix: &game_server::BrowserRoutePrefix,
    settings: &DurableSettings,
) -> Result<Option<crate::routing::publisher::RouteSettings>> {
    let Some(origin) = settings.public_url.clone() else {
        return Ok(None);
    };
    Ok(Some(crate::routing::publisher::RouteSettings {
        origin,
        route_prefix: route_prefix.clone(),
        heartbeat_ttl: millis(
            "MMORPG_HOST_HEARTBEAT_TTL_MS",
            settings.host_heartbeat_ttl_ms,
        )?,
    }))
}
fn backend_config(settings: &HostSettings) -> Result<BackendConfig> {
    Ok(BackendConfig {
        coordinator_primary_url: required(
            "MMORPG_COORDINATOR_DATABASE_URL",
            &settings.coordinator_database_url,
        )?,
        standby: Some(BackendStandby {
            coordinator_url: required(
                "MMORPG_COORDINATOR_STANDBY_URL",
                &settings.coordinator_standby_url,
            )?,
            character_url: required(
                "MMORPG_CHARACTER_STANDBY_URL",
                &settings.character_standby_url,
            )?,
        }),
        timeout: millis(
            "MMORPG_PERSISTENCE_TIMEOUT_MS",
            settings.durable.persistence_timeout_ms,
        )?,
    })
}
fn s3_config(settings: &DurableSettings) -> Result<S3Config> {
    Ok(S3Config {
        endpoint: required(
            "MMORPG_CHECKPOINT_S3_ENDPOINT",
            &settings.checkpoint_s3_endpoint,
        )?,
        bucket: required(
            "MMORPG_CHECKPOINT_S3_BUCKET",
            &settings.checkpoint_s3_bucket,
        )?,
        region: settings.checkpoint_s3_region.clone(),
        allow_http: settings.checkpoint_allow_http,
    })
}
fn checkpoint_limits(settings: &DurableSettings) -> Result<CheckpointLimits> {
    Ok(CheckpointLimits {
        max_compressed_bytes: settings.checkpoint_max_compressed_bytes,
        max_decoded_bytes: settings.checkpoint_max_decoded_bytes,
        timeout: millis(
            "MMORPG_CHECKPOINT_TIMEOUT_MS",
            settings.checkpoint_timeout_ms,
        )?,
    })
}
fn journal_limits(settings: &DurableSettings) -> Result<JournalLimits> {
    Ok(JournalLimits {
        max_batch_bytes: settings.journal_max_batch_bytes,
        max_retained_bytes: settings.journal_max_retained_bytes,
        max_retained_batches: settings.journal_max_batches,
        max_replay_ticks: settings.journal_max_replay_ticks,
    })
}
/// Reward bookkeeping bounds; defaults derive from the zone's player capacity (#1112).
fn reward_limits(settings: &DurableSettings) -> Result<(u32, u16)> {
    Ok((settings.max_reward_receipts, settings.max_tick_grants))
}
fn genesis(
    zone: ZoneId,
    grace: u64,
    known: u32,
    grants: u16,
) -> Result<game_server::RecoveryImage> {
    // A new world draws its secret seed (#1111) here; its canonical baseline and every later
    // checkpoint carry it, so recovery onto a fresh adapter takes it from there.
    let mut adapter = ZoneGameServerAdapter::with_world_seed(
        zone,
        mmorpg_greyhaven::content_for_zone(zone),
        crate::world_seed::fresh()?,
    )?;
    adapter.zone_mut().enable_reward_tracking(known, grants)?;
    Ok(MatchRuntime::new_with_replay_capture(adapter, grace).checkpoint_replay()?)
}

/// Cross-zone handoff for a durable host (#1139).
pub struct HandoffSettings {
    /// Where this host's transfer link listens, `host:port`.
    pub link_address: String,
    /// How to reach the hosts of other zones.
    pub routes: BTreeMap<ZoneId, ZoneRoute>,
    /// Bounds every handoff-record statement and link request.
    pub timeout: Duration,
    /// How long an emptied Redbrand Depths run stays resumable (#404).
    pub depths_grace: Duration,
}

/// How zones start: production names it (`bootstrap`/`recover`); the trusted-LAN
/// host bootstraps a new zone and recovers it afterwards.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum StartupKind {
    Bootstrap,
    Recover,
    Resume,
}

/// Everything a durable host is composed from.
pub(crate) struct DurableHost {
    pub zones: Vec<ZoneId>,
    pub grace: u64,
    pub host_id: mmorpg_control_plane::HostId,
    pub backend: BackendConfig,
    pub own_grant: OwnGrant,
    pub ttl: Duration,
    pub renew: Duration,
    /// The zones' journals and characters.
    pub zone_primary: String,
    /// `Some`: production's standby confirms every commit; `None`: one PostgreSQL.
    pub zone_standby: Option<String>,
    pub checkpoints: Checkpoints,
    pub startup: StartupKind,
    pub handoff: Option<HandoffSettings>,
    /// `Some`: guests join through the dedicated world's invitation (#1353).
    pub invites: Option<crate::hosted_access::ManagedWorld>,
    /// `Some`: players authenticate with this OpenID Connect issuer and claim only
    /// their account's characters (#1354, ADR 0017).
    pub accounts: Option<crate::accounts::OidcSettings>,
    /// The storage limits and pacing the host was configured with.
    pub settings: DurableSettings,
}

/// Where a durable host's checkpoints live.
#[derive(Clone)]
pub(crate) enum Checkpoints {
    S3(S3Config),
    Directory(PathBuf),
}
impl Checkpoints {
    fn store(&self, zone: ZoneId) -> CheckpointStore {
        match self {
            Self::S3(s3) => CheckpointStore::S3(s3.clone()),
            Self::Directory(path) => {
                CheckpointStore::Directory(path.join(format!("zone-{}", zone.get())))
            }
        }
    }
    fn validate(&self, limits: CheckpointLimits) -> Result<()> {
        match self {
            Self::S3(s3) => drop(CheckpointObjects::s3(s3.clone(), limits)?),
            Self::Directory(path) => drop(CheckpointObjects::directory(path, limits)?),
        }
        Ok(())
    }
}

struct Stores(BTreeMap<MatchId, Arc<HostedPersistence>>);
impl SnapshotCommitter for Stores {
    fn commit<'a>(&'a self, batch: &'a SnapshotCommitBatch) -> SnapshotCommitFuture<'a> {
        Box::pin(async move {
            self.0
                .get(&batch.match_id)
                .ok_or_else(|| game_server::PersistenceError::new("zone has no persistence owner"))?
                .commit(batch)
                .await
        })
    }
}

/// The durable zones' workers as a handoff host's characters (#1139): every
/// transfer step commits through the zone's worker, with its ticks and under
/// its grant.
pub(crate) struct DurableCharacters {
    stores: BTreeMap<ZoneId, Arc<HostedPersistence>>,
    runtime: tokio::runtime::Handle,
}
impl DurableCharacters {
    fn store(&self, zone: ZoneId) -> std::result::Result<&Arc<HostedPersistence>, String> {
        self.stores
            .get(&zone)
            .ok_or_else(|| format!("zone {} has no persistence owner", zone.get()))
    }
}
impl HostCharacters for DurableCharacters {
    fn with_store<T>(
        &mut self,
        zone: ZoneId,
        step: impl FnOnce(&mut dyn HandoffStore) -> T,
    ) -> std::result::Result<T, String> {
        let mut handoffs = HostedHandoffs {
            service: Arc::clone(self.store(zone)?),
            runtime: self.runtime.clone(),
        };
        Ok(step(&mut handoffs))
    }

    fn session_lease(
        &mut self,
        id: &MatchId,
        player: PlayerId,
    ) -> std::result::Result<Option<CharacterLease>, String> {
        let store = self.store(crate::match_zone(id)?)?;
        self.runtime
            .block_on(store.session_lease(player))
            .map_err(message)
    }

    fn adopt_arrival(
        &mut self,
        id: &MatchId,
        player: PlayerId,
        lease: &CharacterLease,
    ) -> std::result::Result<Vec<Vec<u8>>, String> {
        let store = self.store(crate::match_zone(id)?)?;
        let claimed = self
            .runtime
            .block_on(store.claim(lease.character_id.clone(), player))
            .map_err(message)?
            .map_err(message)?;
        claimed
            .receipts
            .into_iter()
            .map(|key| ZoneGameServerAdapter::reward_receipt_input(key).map_err(message))
            .collect()
    }

    fn return_arrival(
        &mut self,
        id: &MatchId,
        player: PlayerId,
        lease: &CharacterLease,
    ) -> std::result::Result<(), String> {
        let store = self.store(crate::match_zone(id)?)?;
        self.runtime
            .block_on(store.return_arrival(lease.character_id.clone(), player))
            .map_err(message)?
            .map(|_| ())
            .map_err(message)
    }

    fn release_arrival(
        &mut self,
        zone: ZoneId,
        lease: &CharacterLease,
    ) -> std::result::Result<(), StoreError> {
        let store = self.store(zone).map_err(StoreError::Backend)?;
        self.runtime
            .block_on(store.release_arrival(lease.character_id.clone()))
            .map_err(|cause| StoreError::Backend(cause.to_string()))?
    }
}

type Handoffs = HandoffHost<DurableCharacters>;

#[derive(Clone)]
struct Characters {
    host: LiveMatchHost<ZoneGameServerAdapter>,
    stores: Arc<Stores>,
    /// One claim or logout at a time per player and zone, durability wait included
    /// (#1449). Different players' requests run at once: the runtime lock orders their
    /// inputs, the zone's storage worker its leases (claims queued together share one
    /// commit), and the handoff characters' lock arrivals. Many joins and logouts thus
    /// wait for the same group commit.
    turns: Arc<BTreeMap<MatchId, PlayerTurns>>,
    runtime: tokio::runtime::Handle,
    timeout: Duration,
    /// Cross-zone handoff (#1139), with the characters it shares with claims.
    handoffs: Option<(Arc<Handoffs>, Arc<Mutex<DurableCharacters>>)>,
}
impl Characters {
    async fn current(
        &self,
        id: &MatchId,
        player: u32,
    ) -> std::result::Result<Option<crate::character_admission::StoredCharacter>, String> {
        self.host
            .inspect(id, |runtime| {
                runtime.simulation().capture_stored_character(player)
            })
            .await
            .map_err(message)?
            .map_err(message)
    }
    async fn wait(
        &self,
        store: &HostedPersistence,
        player: u32,
        character: Option<CharacterId>,
    ) -> std::result::Result<(), String> {
        tokio::time::timeout(self.timeout, async {
            loop {
                let done = match &character {
                    Some(id) => store.admitted(player, id.clone()).await,
                    None => store.released(player).await,
                }
                .map_err(message)?;
                if done {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(|_| "character durable commit timed out".to_string())?
    }
    async fn clear_pending(
        &self,
        id: &MatchId,
        context: ControlContext,
        store: &HostedPersistence,
    ) -> std::result::Result<(), String> {
        if store
            .pending_character(context.player_id)
            .await
            .map_err(message)?
            .is_some()
        {
            self.host
                .submit_host_input(id, context.player_id, context.connection_epoch, &[1, 4])
                .await
                .map_err(message)?;
            store
                .cancel_pending(context.player_id)
                .await
                .map_err(message)?;
        }
        Ok(())
    }
    /// Claims `character` for the session. Runs on a blocking worker: the
    /// handoff steps block on the zone's worker themselves.
    fn claim(
        &self,
        id: &MatchId,
        context: ControlContext,
        payload: &[u8],
    ) -> std::result::Result<Vec<u8>, String> {
        let (class, character) = crate::decode_character_claim(payload)?;
        let zone = crate::match_zone(id)?;
        let store = self.stores.0.get(id).ok_or("unknown zone persistence")?;
        let runtime = &self.runtime;
        if let Some(current) = runtime.block_on(self.current(id, context.player_id))?
            && !current.parked
        {
            if current.record.character_id != character || current.record.class != class {
                return Err("session already has a different character".into());
            }
            runtime.block_on(self.wait(store, context.player_id, Some(character)))?;
            return Ok(vec![1, 1]);
        }
        if runtime
            .block_on(store.pending_character(context.player_id))
            .map_err(message)?
            .is_some_and(|pending| pending != character)
        {
            runtime.block_on(self.clear_pending(id, context, store))?;
        }
        if let Some((handoffs, characters)) = &self.handoffs {
            let mut characters = characters.lock().map_err(message)?;
            // An accepted arrival goes live for the session that claims it.
            if handoffs.claim_arrival(&mut characters, id, context, &character, class)? {
                drop(characters);
                runtime.block_on(self.wait(store, context.player_id, Some(character)))?;
                return Ok(vec![1, 1]);
            }
            if mmorpg_greyhaven::redbrand_depths::is_depths_zone(zone) {
                return Err("the depths admit characters only through their threshold".into());
            }
        }
        let claimed = match self
            .runtime
            .block_on(store.claim(character.clone(), context.player_id))
            .map_err(message)?
        {
            Err(StoreError::HandoffPending(_)) if self.handoffs.is_some() => {
                // A transfer the character was in when a host stopped: settled first.
                if let Some((handoffs, characters)) = &self.handoffs {
                    let mut characters = characters.lock().map_err(message)?;
                    handoffs.resolve_pending(&mut characters, zone, &character)?;
                }
                self.runtime
                    .block_on(store.claim(character.clone(), context.player_id))
                    .map_err(message)?
            }
            claimed => claimed,
        }
        .map_err(|error| match error {
            StoreError::Leased(_) => "the character is in another zone".to_string(),
            error => error.to_string(),
        })?;
        let admission = self.runtime.block_on(async {
            let record = if let Some(record) = claimed.acquired.record {
                if record.class != class {
                    return Err("stored character does not match selected class/sex".into());
                }
                record
            } else {
                crate::fresh_characters::fresh_record(zone, class, character.clone())
                    .map_err(message)?
            };
            for key in claimed.receipts {
                let input = ZoneGameServerAdapter::reward_receipt_input(key).map_err(message)?;
                self.host
                    .submit_host_input(id, context.player_id, context.connection_epoch, &input)
                    .await
                    .map_err(message)?;
            }
            let input =
                ZoneGameServerAdapter::character_admission_input(&record).map_err(message)?;
            self.host
                .submit_host_input(id, context.player_id, context.connection_epoch, &input)
                .await
                .map_err(message)?;
            self.wait(store, context.player_id, Some(character)).await?;
            Ok(vec![1, 1])
        });
        if admission.is_err() {
            let _ = runtime.block_on(self.clear_pending(id, context, store));
        }
        admission
    }
    async fn log_out(
        &self,
        id: &MatchId,
        context: ControlContext,
    ) -> std::result::Result<Vec<u8>, String> {
        let store = self.stores.0.get(id).ok_or("unknown zone persistence")?;
        if self
            .current(id, context.player_id)
            .await?
            .is_some_and(|stored| !stored.parked)
        {
            self.host
                .submit_host_input(id, context.player_id, context.connection_epoch, &[1, 2])
                .await
                .map_err(message)?;
            self.wait(store, context.player_id, None).await?;
        } else {
            self.clear_pending(id, context, store).await?;
        }
        Ok(vec![1, 2])
    }
}
impl MatchControlService for Characters {
    fn handle(
        &self,
        id: &MatchId,
        context: ControlContext,
        payload: &[u8],
    ) -> std::result::Result<Vec<u8>, ControlServiceError> {
        let result = (|| -> std::result::Result<Vec<u8>, String> {
            if payload == [1, 0] {
                return Ok(vec![1, 1]);
            }
            if let Some((handoffs, _)) = &self.handoffs {
                handoffs.track_session(id, context);
            }
            let _turn = self
                .turns
                .get(id)
                .ok_or("unknown zone")?
                .take(context.player_id)?;
            match payload {
                [1, 1, claim @ ..] => self.claim(id, context, claim),
                [1, 2] => self.runtime.block_on(self.log_out(id, context)),
                _ => Err("unsupported character control request".into()),
            }
        })();
        result.map_err(ControlServiceError::new)
    }
}

/// A dedicated world's invitation serves one persistent Greyhaven zone (#1353): invited
/// clients play zone 1, and a guest admitted over WebRTC cannot follow a redirect to a
/// peer host's WebTransport route, so the host hands no characters to other hosts.
fn invitation_scope(zones: &[ZoneId], handoff: Option<&HandoffSettings>) -> Result<()> {
    if zones != [ZoneId::new(1)] {
        return Err("world invitations serve exactly zone 1 (MMORPG_ZONE_IDS=1)".into());
    }
    if handoff.is_some_and(|settings| !settings.routes.is_empty()) {
        return Err(
            "world invitations serve one zone host: invited guests cannot follow MMORPG_ZONE_ROUTES to peer hosts"
                .into(),
        );
    }
    Ok(())
}

/// The repair step for the shared party and instance directories
/// (`MMORPG_PERSISTENCE_MODE=repair-directories`, #1146) through
/// `MMORPG_MIGRATION_DATABASE_URL`: a directory the build cannot decode gets its previous
/// encoding back; `MMORPG_DIRECTORY_RESET=1` empties one whose previous encoding does not
/// decode either. A directory written by a newer build is left for that build.
pub async fn repair_postgres_directories(settings: &HostSettings) -> Result<()> {
    let url = required(
        "MMORPG_MIGRATION_DATABASE_URL",
        &settings.migration_database_url,
    )?;
    let reset = settings.directory_reset;
    let report = tokio::task::spawn_blocking(move || -> std::result::Result<_, String> {
        let mut client = mmorpg_postgres::connect(&url).map_err(message)?;
        mmorpg_postgres::require_schema(
            &mut client,
            "mmorpg_coordination",
            mmorpg_control_plane::postgres::SCHEMA_VERSION,
        )
        .map_err(message)?;
        mmorpg_control_plane::postgres::repair_directories(&mut client, reset).map_err(message)
    })
    .await??;
    for line in report {
        eprintln!("{line}");
    }
    Ok(())
}

/// The explicit migration step (`MMORPG_PERSISTENCE_MODE=migrate`, #1142): applies
/// every schema a PostgreSQL host reads (zone directory, characters, journal)
/// through `MMORPG_MIGRATION_DATABASE_URL`, a login allowed to change schemas.
/// Serving hosts never migrate; they refuse a database at another version.
pub async fn migrate_postgres_schemas(settings: &HostSettings) -> Result<()> {
    let url = required(
        "MMORPG_MIGRATION_DATABASE_URL",
        &settings.migration_database_url,
    )?;
    tokio::task::spawn_blocking(move || -> std::result::Result<(), String> {
        let mut client = mmorpg_postgres::connect(&url).map_err(message)?;
        super::postgres::migrate(&mut client).map_err(message)
    })
    .await??;
    eprintln!("PostgreSQL migrations applied (zone directory, characters, journal).");
    Ok(())
}

/// The upgrade step (`MMORPG_PERSISTENCE_MODE=upgrade`, #1357, ADR 0015): converts each
/// stopped zone's checkpoint, written by an earlier release, to this release's protocol and
/// content, through `MMORPG_MIGRATION_DATABASE_URL` and the checkpoint store
/// (`MMORPG_CHECKPOINT_S3_*`, else `MMORPG_CHECKPOINT_DIR`). Run between `migrate` and the
/// first start of the new release; it never serves. Repeating it is safe.
pub async fn upgrade_postgres_world(settings: &HostSettings) -> Result<()> {
    let zones = settings.zone_ids.clone();
    let unique: BTreeSet<_> = zones.iter().copied().collect();
    if zones.is_empty() || unique.len() != zones.len() {
        return Err("the upgrade step requires unique configured zones".into());
    }
    let config = BackendConfig {
        coordinator_primary_url: required(
            "MMORPG_MIGRATION_DATABASE_URL",
            &settings.migration_database_url,
        )?,
        standby: None,
        timeout: millis(
            "MMORPG_PERSISTENCE_TIMEOUT_MS",
            settings.durable.persistence_timeout_ms,
        )?,
    };
    let limits = checkpoint_limits(&settings.durable)?;
    let store = match (
        &settings.durable.checkpoint_s3_endpoint,
        settings.upgrade_checkpoint_dir(),
    ) {
        (Some(_), _) => Checkpoints::S3(s3_config(&settings.durable)?),
        (None, Some(directory)) => Checkpoints::Directory(directory),
        (None, None) => {
            return Err(
                "the upgrade step reads checkpoints from MMORPG_CHECKPOINT_S3_* or MMORPG_CHECKPOINT_DIR"
                    .into(),
            );
        }
    };
    let lines = tokio::task::spawn_blocking(move || -> std::result::Result<Vec<String>, String> {
        let mut backend = GlobalBackend::connect(config).map_err(message)?;
        let objects = match store {
            Checkpoints::S3(s3) => CheckpointObjects::s3(s3, limits),
            Checkpoints::Directory(path) => CheckpointObjects::directory(&path, limits),
        }
        .map_err(message)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(message)?;
        zones
            .into_iter()
            .map(|zone| {
                let content = mmorpg_greyhaven::content_for_zone(zone);
                super::upgrade::upgrade_zone(&mut backend, &objects, &runtime, zone, &content)
                    .map(|outcome| format!("zone {}: {outcome}", zone.get()))
            })
            .collect()
    })
    .await??;
    for line in lines {
        eprintln!("{line}");
    }
    Ok(())
}

/// Production's composition (`MMORPG_PERSISTENCE_MODE`). The storage roles/standby
/// and S3 destination come from environment configuration; there is no local
/// fallback. With `handoff` the host also hands characters to its peers (#1139);
/// with `invites`, guests join through the dedicated world's invitation (#1353); with
/// `accounts`, players authenticate with an OpenID Connect issuer (#1354, ADR 0017).
#[allow(clippy::too_many_arguments)]
pub async fn serve_postgres_character_host(
    settings: &HostSettings,
    zones: Vec<ZoneId>,
    grace: u64,
    handoff: Option<HandoffSettings>,
    invites: Option<crate::hosted_access::ManagedWorld>,
    accounts: Option<crate::accounts::OidcSettings>,
    transport: MatchHostWebTransportConfig,
    status: MatchHostStatusConfig,
    shutdown: mpsc::Receiver<()>,
) -> Result<()> {
    let mode = required("MMORPG_PERSISTENCE_MODE", &settings.persistence_mode)?;
    let unique: BTreeSet<_> = zones.iter().copied().collect();
    if zones.is_empty() || unique.len() != zones.len() {
        return Err("persistence host requires unique configured zones".into());
    }
    let backend = backend_config(settings)?;
    if mode == "profile" {
        let id = CharacterId::new(required(
            "MMORPG_PROFILE_CHARACTER",
            &settings.profile_character,
        )?)?;
        let profile = tokio::task::spawn_blocking(move || -> std::result::Result<_, String> {
            let mut backend = GlobalBackend::connect(backend).map_err(message)?;
            backend.committed_character(&id).map_err(message)
        })
        .await??;
        let value=profile.map(|profile|serde_json::json!({"character":profile.record.character_id.as_str(),"revision":profile.revision,"level":profile.record.level,"experience":profile.record.experience,"copper":profile.record.copper}));
        println!("{}", serde_json::to_string(&value)?);
        return Ok(());
    }
    if mode == "retire" {
        if zones.len() != 1 || !settings.confirm_source_stopped {
            return Err("retire requires one zone and MMORPG_CONFIRM_SOURCE_STOPPED=1 after stopping its old host".into());
        }
        let epoch = required("MMORPG_EXPECTED_ZONE_EPOCH", &settings.expected_zone_epoch)?
            .parse::<u64>()?;
        let zone = zones[0];
        tokio::task::spawn_blocking(move || -> std::result::Result<(), String> {
            GlobalBackend::connect(backend)
                .map_err(message)?
                .confirm_stopped_assignment(zone, epoch)
                .map_err(message)
        })
        .await??;
        eprintln!("Stopped zone assignment retired.");
        return Ok(());
    }
    if !matches!(mode.as_str(), "bootstrap" | "recover" | "reset") {
        return Err(
            "MMORPG_PERSISTENCE_MODE must be bootstrap, recover, reset, migrate, upgrade, profile or retire"
                .into(),
        );
    }
    let durable = &settings.durable;
    let (known, tick_grants) = reward_limits(durable)?;
    let object_limits = checkpoint_limits(durable)?;
    if mode == "reset" {
        if !settings.confirm_source_stopped {
            return Err(
                "reset requires MMORPG_CONFIRM_SOURCE_STOPPED=1 and previously retired assignments"
                    .into(),
            );
        }
        let mut baselines = Vec::new();
        for zone in &zones {
            baselines.push((*zone, genesis(*zone, grace, known, tick_grants)?));
        }
        let backend = backend.clone();
        let s3 = s3_config(durable)?;
        tokio::task::spawn_blocking(move || -> std::result::Result<(), String> {
            let mut backend = GlobalBackend::connect(backend).map_err(message)?;
            let objects = CheckpointObjects::s3(s3, object_limits).map_err(message)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(message)?;
            for (zone, image) in baselines {
                let previous = backend.retired_fence(zone, None).map_err(message)?;
                let prepared = objects
                    .prepare_world_reset(
                        &previous,
                        mmorpg_greyhaven::content_for_zone(zone),
                        &image,
                    )
                    .map_err(message)?;
                let verified = runtime
                    .block_on(objects.upload_world_reset(&prepared))
                    .map_err(message)?;
                backend
                    .reset_retired(&previous, &verified)
                    .map_err(message)?;
            }
            Ok(())
        })
        .await??;
    }
    let host = DurableHost {
        zones,
        grace,
        host_id: mmorpg_control_plane::HostId::new(required("MMORPG_HOST_ID", &settings.host_id)?)?,
        backend,
        own_grant: OwnGrant::Refuse,
        ttl: millis("MMORPG_GRANT_TTL_MS", settings.grant_ttl_ms)?,
        renew: millis("MMORPG_GRANT_RENEW_MS", settings.grant_renew_ms)?,
        zone_primary: required("MMORPG_ZONE_DATABASE_URL", &settings.zone_database_url)?,
        zone_standby: Some(required(
            "MMORPG_ZONE_STANDBY_URL",
            &settings.zone_standby_url,
        )?),
        checkpoints: Checkpoints::S3(s3_config(durable)?),
        startup: if mode == "bootstrap" {
            StartupKind::Bootstrap
        } else {
            StartupKind::Recover
        },
        handoff,
        invites,
        accounts,
        settings: durable.clone(),
    };
    serve_durable(host, transport, status, shutdown).await
}

/// The trusted-LAN durable host (#145, #1139): one PostgreSQL holds the zone
/// grants, journals, characters and handoff records it shares with its peers;
/// checkpoints go to `checkpoints` (or S3 when `MMORPG_CHECKPOINT_S3_ENDPOINT` is
/// set). A restart takes its own expired grant back and recovers its zones.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn serve_trusted_lan_host(
    database_url: String,
    host_id: mmorpg_control_plane::HostId,
    zones: Vec<ZoneId>,
    grace: u64,
    grant_ttl: Duration,
    confirmed_stopped: bool,
    checkpoints: Option<PathBuf>,
    handoff: HandoffSettings,
    invites: Option<crate::hosted_access::ManagedWorld>,
    settings: DurableSettings,
    transport: MatchHostWebTransportConfig,
    status: MatchHostStatusConfig,
    shutdown: mpsc::Receiver<()>,
) -> Result<()> {
    let checkpoints = match (&settings.checkpoint_s3_endpoint, checkpoints) {
        (Some(_), _) => Checkpoints::S3(s3_config(&settings)?),
        (None, Some(directory)) => Checkpoints::Directory(directory),
        (None, None) => {
            return Err(
                "the handoff host keeps zone checkpoints in MMORPG_CHECKPOINT_DIR (or S3); configure one"
                    .into(),
            );
        }
    };
    let host = DurableHost {
        zones,
        grace,
        host_id,
        backend: BackendConfig {
            coordinator_primary_url: database_url.clone(),
            standby: None,
            timeout: handoff.timeout,
        },
        own_grant: OwnGrant::TakeBack { confirmed_stopped },
        ttl: grant_ttl,
        renew: grant_ttl / 3,
        zone_primary: database_url,
        zone_standby: None,
        checkpoints,
        startup: StartupKind::Resume,
        handoff: Some(handoff),
        invites,
        accounts: None,
        settings,
    };
    serve_durable(host, transport, status, shutdown).await
}

/// Serves `config`'s zones until shutdown or until storage or ownership fails.
async fn serve_durable(
    config: DurableHost,
    transport: MatchHostWebTransportConfig,
    status: MatchHostStatusConfig,
    mut shutdown: mpsc::Receiver<()>,
) -> Result<()> {
    let DurableHost {
        zones,
        grace,
        host_id,
        backend,
        own_grant,
        ttl,
        renew,
        zone_primary,
        zone_standby,
        checkpoints,
        startup,
        handoff,
        invites,
        accounts,
        settings,
    } = config;
    let unique: BTreeSet<_> = zones.iter().copied().collect();
    if zones.is_empty() || unique.len() != zones.len() {
        return Err("a durable host requires unique configured zones".into());
    }
    if invites.is_some() {
        invitation_scope(&zones, handoff.as_ref())?;
    }
    if accounts.is_some() && invites.is_some() {
        return Err("account authentication and world invitations are separate host modes".into());
    }
    let (known, tick_grants) = reward_limits(&settings)?;
    let object_limits = checkpoint_limits(&settings)?;
    let limits = journal_limits(&settings)?;
    let database_timeout = millis(
        "MMORPG_PERSISTENCE_TIMEOUT_MS",
        settings.persistence_timeout_ms,
    )?;
    let commit_timeout = millis("MMORPG_COMMIT_TIMEOUT_MS", settings.commit_timeout_ms)?;
    let (uncommitted_window, checkpoint_snapshot_bytes) = commit_pacing(&settings)?;
    let (crash_loss, wal) = crash_loss(&settings)?;
    // Account rosters live beside the characters (#1354). The guard drops their blocking
    // PostgreSQL client off the runtime on every return.
    let accounts = OffRuntime::new(match accounts {
        Some(oidc) => Some(Arc::new(
            crate::accounts::connect(oidc, zone_primary.clone(), database_timeout).await?,
        )),
        None => None,
    });
    let interval = settings.checkpoint_interval_ticks;
    // A handoff host keeps its zones loaded, as its peers may hand characters to them at
    // any time, and so does an invitation host, whose guests attach to the live zone; a
    // host with neither suspends empty zones.
    let suspension = if handoff.is_none() && invites.is_none() {
        let policy = crate::lifecycle::SuspensionPolicy::new(
            Duration::from_secs(1),
            Duration::from_secs(30),
            Duration::from_secs(300),
        )
        .ok_or("invalid zone suspension policy")?;
        let proposed_grace = settings.empty_zone_grace_ms.map(Duration::from_millis);
        Some((policy, proposed_grace))
    } else {
        None
    };
    // Validate the checkpoint destination before granting any ownership.
    checkpoints.validate(object_limits)?;
    // The operator's control (#1358): its directory is taken before any grant, so a
    // second host on the same directory refuses to start instead of hiding the first.
    let mut operator_control = match &settings.operator_dir {
        Some(directory) => Some(crate::operations::OperatorControl::acquire(
            std::path::Path::new(directory),
        )?),
        None => None,
    };
    // Opt-in playtest diagnostics (#1496): a worker thread samples the host and writes
    // bounded incident bundles on a mark or a sustained anomaly.
    let diagnostics = match settings.diagnostics.clone() {
        Some(config) => {
            eprintln!(
                "Playtest diagnostics on: incidents go to {} (mark: mmorpg-zone-host --operator DIR mark).",
                config.directory.display()
            );
            Some(crate::diagnostics::incident::Diagnostics::start(config)?)
        }
        None => None,
    };
    // Replay slices need the zones' accepted inputs, which only the storage workers see and
    // the store no longer keeps (ADR 0023): they record them for diagnostics only (#1583).
    let replay_recording = settings
        .diagnostics
        .as_ref()
        .is_some_and(|config| config.replay);
    let operator_backend = backend.clone();
    let startup_name = match startup {
        StartupKind::Bootstrap => "bootstrap",
        StartupKind::Recover => "recover",
        StartupKind::Resume => "resume",
    };
    let host_name = host_id.as_str().to_owned();
    let coordinator_url = backend.coordinator_primary_url.clone();
    // Global routing (#1356, ADR 0018): the configured zones are this host's static
    // placement, claimed before any grant; a zone placed on another host refuses the start.
    let routing = route_settings(&transport.route_prefix, &settings)?;
    if let Some(settings) = &routing {
        if invites.is_some() {
            return Err("an invitation world is joined through its link, not routed; do not set MMORPG_PUBLIC_URL with MMORPG_WORLD_INVITES".into());
        }
        for zone in &zones {
            settings.session_url(*zone)?;
        }
        let (url, host, configured) = (coordinator_url.clone(), host_id.clone(), zones.clone());
        tokio::task::spawn_blocking(move || {
            crate::routing::publisher::claim_placements(&url, database_timeout, &host, &configured)
        })
        .await
        .map_err(message)??;
    }
    let route_host = host_id.clone();
    let (mut backend, grants) =
        BackendWorker::start(backend, zones, host_id, ttl, renew, own_grant).await?;
    let mut workers = Vec::<PersistenceWorker>::new();
    let mut stores = BTreeMap::new();
    let mut matches = MatchHost::new(grants.len())?;
    let mut party_zones = BTreeMap::new();
    let mut local_zones = Vec::new();
    let mut instance_zones = BTreeMap::new();
    let mut permits = Vec::new();
    let mut operator_zones = Vec::new();
    let mut services = BTreeMap::new();
    let prepared = async {
        for grant in grants {
            let zone = grant.fence.lease.zone_id;
            let lease = grant.fence.lease.clone();
            let id = zone_match_id(zone)?;
            let ops = Arc::new(crate::operations::ZoneOps::new(zone.get(), lease.epoch));
            let zone_services = ZoneServices::default();
            let startup = match startup {
                StartupKind::Bootstrap => {
                    Startup::Bootstrap(genesis(zone, grace, known, tick_grants)?)
                }
                StartupKind::Recover => Startup::Recover,
                StartupKind::Resume => Startup::Resume(genesis(zone, grace, known, tick_grants)?),
            };
            let (store, image, worker) = HostedPersistence::start(HostedPersistenceConfig {
                primary_url: zone_primary.clone(),
                durability: match &zone_standby {
                    Some(standby) => Durability::Production {
                        standby_url: standby.clone(),
                    },
                    None => Durability::Fenced,
                },
                database_timeout,
                fence: grant.fence,
                journal_limits: limits,
                objects: checkpoints.store(zone),
                checkpoint_limits: object_limits,
                checkpoint_interval_ticks: interval,
                content: mmorpg_greyhaven::content_for_zone(zone),
                match_id: id.clone(),
                startup,
                authority: Some(Arc::clone(&grant.permit)),
                handoffs: handoff.is_some(),
                ops: Some(Arc::clone(&ops)),
                crash_loss,
                wal: wal.clone(),
                replay_recording,
            })
            .await?;
            workers.push(worker);
            let zone_ops = Arc::clone(&ops);
            operator_zones.push(super::operator::OperatorZone {
                match_id: id.clone(),
                zone,
                ops,
                permit: Arc::clone(&grant.permit),
                releases: Arc::clone(&zone_services.releases),
                store: Arc::clone(&store),
            });
            let recovered = store.recovered().clone();
            stores.insert(id.clone(), store);
            let mut adapter = ZoneGameServerAdapter::with_content(
                zone,
                mmorpg_greyhaven::content_for_zone(zone),
            )?
            .with_authority(Arc::clone(&grant.permit))?;
            adapter.require_durable_character_claims();
            zone_services.attach(&mut adapter);
            if handoff.is_some() {
                let handoffs = HandoffChannel::default();
                adapter.attach_handoffs(handoffs.clone());
                let instances = InstanceChannel::default();
                adapter.attach_instances(instances.clone());
                local_zones.push(LocalZone {
                    match_id: id.clone(),
                    lease: lease.clone(),
                    channel: handoffs,
                });
                instance_zones.insert(
                    id.clone(),
                    InstanceZone {
                        zone,
                        lease: Some(lease.clone()),
                        channel: instances,
                    },
                );
            }
            party_zones.insert(
                id.clone(),
                crate::party::PartyZone {
                    zone,
                    lease: handoff.as_ref().map(|_| lease),
                    channel: zone_services.parties.clone(),
                },
            );
            services.insert(id.clone(), zone_services);
            let measurements = diagnostics
                .as_ref()
                .map(|diagnostics| diagnostics.instrument(zone, &mut adapter, Some(zone_ops)));
            adapter.end_sessions_on_recovery(&recovered.departures);
            let mut runtime = MatchRuntime::restore_from_recovery(adapter, image)?;
            recovered.load_world_receipts(&mut runtime)?;
            if let Some(measurements) = measurements {
                runtime = runtime.with_measurements(measurements);
            }
            matches.insert(id, runtime)?;
            permits.push(grant.permit);
        }
        Ok::<(), Box<dyn Error + Send + Sync>>(())
    }
    .await;
    if let Err(cause) = prepared {
        for worker in workers {
            let _ = worker.shutdown().await;
        }
        let _ = backend.shutdown().await;
        return Err(cause);
    }
    let stores = Arc::new(Stores(stores));
    let persistence = SnapshotPersistence::new(
        stores.clone(),
        commit_timeout,
        usize::try_from(limits.max_batch_bytes)?,
    )?
    .with_max_uncommitted(uncommitted_window)
    .with_max_checkpoint_snapshot_bytes(checkpoint_snapshot_bytes)?
    // Hot zone state (ADR 0023, game-server ADR 0018): ticks and acknowledgements never
    // wait for storage; batches still reach the workers in order, one in flight.
    .with_publication(DurablePublication::Immediate);
    let mut host = LiveMatchHost::with_persistence(matches, persistence)?;
    let lifecycle = match suspension {
        Some((policy, proposed_grace)) => {
            let lifecycle = Arc::new(
                ZoneLifecycle::new(
                    stores.0.clone(),
                    permits
                        .iter()
                        .map(|permit| {
                            zone_match_id(permit.lease().zone_id).map(|id| (id, Arc::clone(permit)))
                        })
                        .collect::<std::result::Result<BTreeMap<_, _>, _>>()?,
                    services,
                    policy,
                    proposed_grace,
                    commit_timeout,
                )
                .with_diagnostics(diagnostics.clone()),
            );
            host = host.with_cold_admission(lifecycle.clone(), commit_timeout)?;
            Some(lifecycle)
        }
        None => None,
    };
    // Replay slices (#1496): at the end of a capture the diagnostics worker asks each zone's
    // persistence worker for the replay it holds in memory (#1583: its record of accepted
    // inputs under MMORPG_DIAGNOSTICS_REPLAY=1); the tick never waits on it.
    if let Some(diagnostics) = &diagnostics {
        let journals = stores.0.clone();
        let runtime = tokio::runtime::Handle::current();
        diagnostics.attach_journals(Box::new(move |zone| {
            let id = zone_match_id(zone).map_err(|cause| cause.to_string())?;
            let Some(store) = journals.get(&id).cloned() else {
                return Ok(None);
            };
            // The read is read-only: three tries.
            for attempt in 1..=3 {
                // The timer is made inside the runtime: this runs on the diagnostics thread.
                let read = runtime
                    .block_on(async {
                        tokio::time::timeout(Duration::from_secs(30), store.replay_journal()).await
                    })
                    .map_err(|_| "the zone's journal read timed out".to_string())?;
                match read {
                    Ok(journal) => return Ok(Some(journal)),
                    Err(cause) if attempt == 3 => return Err(cause.to_string()),
                    Err(_) => std::thread::sleep(Duration::from_secs(1)),
                }
            }
            Ok(None)
        }));
    }
    let upkeep_host = host.clone();
    let upkeep = async move {
        let Some(lifecycle) = lifecycle else {
            return std::future::pending().await;
        };
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            lifecycle.maintain(&upkeep_host).await;
        }
    };
    tokio::pin!(upkeep);
    let turns = Arc::new(
        stores
            .0
            .keys()
            .cloned()
            .map(|id| (id, PlayerTurns::default()))
            .collect(),
    );

    // Parties: shared with the peer hosts through the coordinator database when this host
    // hands characters over, local otherwise.
    let handoff_databases = match &handoff {
        Some(settings) => {
            let url = coordinator_url.clone();
            let timeout = settings.timeout;
            Some(
                tokio::task::spawn_blocking(move || -> std::result::Result<_, String> {
                    Ok((
                        PostgresHandoffs::connect(&url, timeout).map_err(message)?,
                        PostgresHandoffs::connect(&url, timeout).map_err(message)?,
                        PostgresParties::connect(&url, timeout).map_err(message)?,
                        PostgresInstances::connect(&url, timeout).map_err(message)?,
                    ))
                })
                .await
                .map_err(message)
                .and_then(|connected| connected),
            )
        }
        None => None,
    };
    let handoff_databases = match handoff_databases.transpose() {
        Ok(connected) => connected,
        Err(cause) => {
            for worker in workers {
                let _ = worker.shutdown().await;
            }
            let _ = backend.shutdown().await;
            return Err(cause.into());
        }
    };
    let (party_authority, handoff_parts): (Box<dyn DirectoryAuthority<PartyDirectory> + Send>, _) =
        match handoff_databases {
            Some((records, purger, parties, instances)) => {
                (Box::new(parties), Some((records, purger, instances)))
            }
            None => (Box::new(LocalParties::new()), None),
        };
    let parties = crate::party::PartyService::new(host.clone(), party_authority, party_zones);
    spawn_dropping_off_runtime(Arc::clone(&parties).run());

    let (handoffs, links) = match (handoff, handoff_parts) {
        (Some(settings), Some((records, purger, instances))) => {
            let listener = match tokio::net::TcpListener::bind(settings.link_address.as_str()).await
            {
                Ok(listener) => listener,
                Err(cause) => {
                    for worker in workers {
                        let _ = worker.shutdown().await;
                    }
                    let _ = backend.shutdown().await;
                    return Err(cause.into());
                }
            };
            let characters = Arc::new(Mutex::new(DurableCharacters {
                stores: stores
                    .0
                    .iter()
                    .map(|(id, store)| crate::match_zone(id).map(|zone| (zone, Arc::clone(store))))
                    .collect::<std::result::Result<_, _>>()?,
                runtime: tokio::runtime::Handle::current(),
            }));
            let instances = InstanceService::new(
                host.clone(),
                Box::new(instances),
                instance_zones,
                settings.depths_grace,
            );
            let handoffs = Arc::new(HandoffHost::new(
                host.clone(),
                crate::transfer_link::TcpLinks,
                Arc::clone(&characters),
                Box::new(records),
                local_zones,
                settings.routes,
                settings.timeout,
                Some(instances),
            ));
            let links = spawn_dropping_off_runtime({
                let handoffs = Arc::clone(&handoffs);
                async move {
                    tokio::select! {
                        result = handoffs.run(listener) => result,
                        () = crate::handoff_host::purge_settled_handoffs(purger) => Ok(()),
                    }
                }
            });
            (Some((handoffs, characters)), Some(links))
        }
        _ => (None, None),
    };
    // Only the counters: the handoff host owns blocking PostgreSQL clients, which must
    // never be dropped on the runtime the operator control runs on.
    let transfer_report = handoffs.as_ref().map(|(handoffs, _)| {
        let counters = handoffs.transfer_counters();
        Box::new(move || counters.report()) as Box<dyn Fn() -> serde_json::Value + Send + Sync>
    });
    let controls = Characters {
        host: host.clone(),
        stores: Arc::clone(&stores),
        turns,
        runtime: tokio::runtime::Handle::current(),
        timeout: commit_timeout,
        handoffs,
    };
    // On an invitation host, WebTransport claims need the owner's capability and WebRTC
    // guests claim only the character their admitted key is entitled to (#1353).
    let control = Arc::new(crate::hosted_access::ScopedControl::new(
        crate::party::PartyControl {
            inner: crate::accounts::AccountControl::new(controls, (*accounts).clone()),
            parties,
        },
        invites.clone(),
    ));
    let mut sharing = invites.map(|invites| {
        let host = host.clone();
        let control = Arc::clone(&control);
        spawn_dropping_off_runtime(async move { invites.run(host, control).await })
    });
    let sharing_abort = sharing.as_ref().map(tokio::task::JoinHandle::abort_handle);
    let sharing = async move {
        match &mut sharing {
            Some(task) => drop(task.await),
            None => std::future::pending().await,
        }
    };
    tokio::pin!(sharing);
    // The operator's status and audited interventions (#1358), over loopback with the
    // per-run capability in MMORPG_OPERATOR_DIR.
    let phase = Arc::new(std::sync::atomic::AtomicU8::new(
        super::operator::Phase::Starting as u8,
    ));
    let (drain, mut drained) = mpsc::channel(1);
    let watched = host.clone();
    if let Some(control) = &mut operator_control {
        let context = Arc::new(super::operator::OperatorContext {
            host: host.clone(),
            host_id: host_name.clone(),
            startup: startup_name,
            phase: Arc::clone(&phase),
            zones: operator_zones,
            transfers: transfer_report,
            backend: operator_backend,
            drain,
            diagnostics: diagnostics.clone(),
        });
        control.serve(Arc::new(move |request| {
            let context = Arc::clone(&context);
            Box::pin(async move { context.handle(request).await })
        }))?;
    } else {
        drop((operator_zones, transfer_report, operator_backend, drain));
    }
    // Registers this process and keeps its heartbeat; publishes the zones once they serve.
    let publisher = match &routing {
        Some(settings) => Some(crate::routing::publisher::Publisher::start(
            coordinator_url.clone(),
            database_timeout,
            route_host,
            permits
                .iter()
                .map(|permit| permit.lease().clone())
                .collect(),
            settings,
        )?),
        None => None,
    };
    let (stop, requests) = mpsc::channel(1);
    let serving = game_server::MatchHostServer::new(host, transport)
        .control((*control).clone())
        .status(status)
        .shutdown(requests)
        .serve();
    tokio::pin!(serving);
    let link_abort = links.as_ref().map(tokio::task::JoinHandle::abort_handle);
    let link_stopped = async move {
        match links {
            Some(links) => match links.await {
                Ok(Ok(())) => "the transfer link stopped".to_string(),
                Ok(Err(cause)) => format!("the transfer link stopped: {cause}"),
                Err(cause) => format!("the transfer link stopped: {cause}"),
            },
            None => std::future::pending().await,
        }
    };
    tokio::pin!(link_stopped);
    let mut health = tokio::time::interval(Duration::from_millis(100));
    health.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut stopping = false;
    let mut failure = None;
    loop {
        tokio::select! {
            ()=&mut upkeep=>{failure=Some("zone lifecycle worker stopped".into());stopping=true;let _=stop.try_send(());},
            ()=&mut sharing, if !stopping=>{failure=Some("the world invitation worker stopped".into());stopping=true;let _=stop.try_send(());},
            cause=&mut link_stopped, if !stopping=>{failure=Some(cause);stopping=true;let _=stop.try_send(());},
            result=&mut serving=>{if let Err(cause)=result{failure.get_or_insert_with(||cause.to_string());}break;},
            _=shutdown.recv(),if !stopping=>{stopping=true;let _=stop.try_send(());},
            // An operator's audited drain (#1358): the same graceful stop.
            Some(())=drained.recv(),if !stopping=>{stopping=true;let _=stop.try_send(());},
            result=backend.faults.changed(),if !stopping=>{failure=Some(if result.is_err(){"global backend worker stopped".into()}else{backend.faults.borrow().clone().unwrap_or_else(||"global backend failed".into())});stopping=true;let _=stop.try_send(());},
            _=health.tick(),if !stopping=>{
                if stores.0.values().any(|store|store.is_fenced())||permits.iter().any(|permit|permit.ensure_current(permit.lease().zone_id).is_err()){
                    failure=Some("zone persistence or ownership stopped; recovering the last committed boundary is required".into());stopping=true;let _=stop.try_send(());
                } else if watched.is_serving() && phase.compare_exchange(super::operator::Phase::Starting as u8, super::operator::Phase::Serving as u8, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire).is_ok() {
                    let epochs: Vec<_> = permits.iter().map(|permit| format!("{}@{}", permit.lease().zone_id.get(), permit.lease().epoch)).collect();
                    eprintln!("ops event=host-serving host={host_name} startup={startup_name} zones={}", epochs.join(","));
                    if let Some(publisher) = &publisher {
                        publisher.serving();
                    }
                }
            }
        }
        if stopping {
            phase.store(
                super::operator::Phase::Draining as u8,
                std::sync::atomic::Ordering::Release,
            );
            // A stopping host takes no new players: its routes go first.
            if let Some(publisher) = &publisher {
                publisher.withdraw();
            }
            // A playtest capture in progress keeps its zones' replay slices (#1496).
            if let Some(diagnostics) = &diagnostics {
                diagnostics.begin_stop();
            }
        }
    }
    if let Some(publisher) = publisher {
        let _ = tokio::task::spawn_blocking(move || publisher.stop()).await;
    }
    // A playtest capture still in its post-trigger period is finished and written (#1496).
    if let Some(diagnostics) = &diagnostics {
        diagnostics.shutdown().await;
    }
    if let Some(cause) = &failure {
        eprintln!("ops event=host-stopping host={host_name} failure={cause}");
    } else {
        eprintln!("ops event=host-stopping host={host_name} graceful=true");
    }
    drop(operator_control);
    // Serving has stopped: no new guest attaches. Character control owns blocking
    // PostgreSQL clients.
    if let Some(sharing) = sharing_abort {
        sharing.abort();
    }
    drop(OffRuntime::new(control));
    if let Some(links) = link_abort {
        links.abort();
    }
    // Transport/tick writers have stopped. Final capture uses only the worker's
    // last committed image; uncertain private state is never saved over it.
    for store in stores.0.values() {
        if !store.is_fenced()
            && let Err(cause) = store.checkpoint().await
        {
            failure.get_or_insert_with(|| cause.to_string());
        }
    }
    for worker in workers {
        if let Err(cause) = worker.shutdown().await {
            failure.get_or_insert_with(|| cause.to_string());
        }
    }
    if let Err(cause) = backend.shutdown().await {
        failure.get_or_insert(cause);
    }
    if let Some(cause) = failure {
        return Err(cause.into());
    }
    Ok(())
}

#[cfg(test)]
mod invitation_scope_tests {
    use super::*;

    #[test]
    fn invitations_need_one_greyhaven_zone_without_peer_routes() {
        let settings = |routes: BTreeMap<ZoneId, crate::handoff_host::ZoneRoute>| HandoffSettings {
            link_address: "127.0.0.1:0".into(),
            routes,
            timeout: Duration::from_secs(1),
            depths_grace: Duration::from_secs(1),
        };
        assert!(invitation_scope(&[ZoneId::new(1)], None).is_ok());
        assert!(invitation_scope(&[ZoneId::new(1)], Some(&settings(BTreeMap::new()))).is_ok());
        assert!(invitation_scope(&[ZoneId::new(2)], None).is_err());
        assert!(invitation_scope(&[ZoneId::new(1), ZoneId::new(2)], None).is_err());
        let peer = BTreeMap::from([(
            ZoneId::new(2),
            crate::handoff_host::ZoneRoute {
                link: "127.0.0.1:4501".into(),
                session: "https://127.0.0.1:4434/game/matches/zone-2".into(),
            },
        )]);
        assert!(invitation_scope(&[ZoneId::new(1)], Some(&settings(peer))).is_err());
    }
}
