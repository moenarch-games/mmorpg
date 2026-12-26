//! A transfer between two durable zones, crashed at each phase (#1139).
//!
//! Seam Test West (901) and East (902) each run as a match runtime whose
//! ticks commit through its own storage worker: one PostgreSQL, the zone
//! grant checked in every transaction (`ensure_writer_in`), checkpoints in
//! memory. The handoff steps run against the workers through the
//! `HandoffStore` seam and the durable handoff records (`PostgresHandoffs`).
//! A crash drops a zone's worker and its runtime; the coordinator retires the
//! grant and grants the next epoch, whose worker recovers the zone.
//!
//! Needs `MMORPG_CHARACTERS_POSTGRES_URL`, a URL-form login that may create
//! databases, for example
//! `docker run -d --rm -e POSTGRES_PASSWORD=test -p 55432:5432 postgres:17` and
//! `MMORPG_CHARACTERS_POSTGRES_URL=postgres://postgres:test@127.0.0.1:55432/postgres`.
//! Each test runs in a database of its own; without the variable they do nothing.

use super::checkpoints::CheckpointLimits;
use super::hosted::{
    CheckpointStore, Durability, HostedHandoffs, HostedPersistence, HostedPersistenceConfig,
    PersistenceWorker, Startup,
};
use super::postgres::{
    JournalLimits, StreamFence, install_writer_in, migrate, record_retirement_in,
};
use crate::departures::{freeze_input, take_back_input};
use crate::handoff::{
    HandoffError, HandoffStore, OutboundOutcome, OutboundRequest, Resolution, TransferZone,
    accept_inbound, activate_inbound, begin_outbound, handoff_id, holder, reconcile_outbound,
    resolve_pending_handoff, retire_outbound, source_retired,
};
use crate::{HandoffChannel, Redirect, ZoneGameServerAdapter, arrival_input, zone_match_id};
use game_server::{MatchId, MatchRuntime, ReconnectToken, SnapshotCommitBatch, SnapshotCommitter};
use mmorpg_characters::{
    Acquired, CharacterLease, LeaseHolder, PendingHandoff, PostgresEntries, StoreError,
};
use mmorpg_control_plane::postgres::{self as directory, PostgresHandoffs};
use mmorpg_control_plane::{ControlPlaneError, HandoffAuthority, HostId, LocalZonePermit};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterTransfer, ClassChoice, PlayerId, TransferId,
    WaystoneSet, ZoneCommand, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::{
    GREYHAVEN_OUTPOST, SEAM_TEST_EAST, SEAM_TEST_WEST, content_for_zone, seam_test,
};
use object_store::memory::InMemory;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);
const WEST: ZoneId = seam_test::WEST_ZONE;
const EAST: ZoneId = seam_test::EAST_ZONE;

/// A database of the test's own, dropped afterwards.
pub(super) struct Database {
    admin: String,
    name: String,
    pub(super) url: String,
}

impl Database {
    pub(super) fn create() -> Option<Self> {
        let admin = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL").ok()?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let name = format!(
            "mmorpg_transfer_{}_{}_{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut client = mmorpg_postgres::connect(&admin).unwrap();
        // Migrations create cluster-wide roles: one test database at a time.
        client
            .batch_execute("SELECT pg_advisory_lock(1139)")
            .unwrap();
        client
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .unwrap();
        let (base, query) = admin.split_once('?').unwrap_or((&admin, ""));
        let (server, _) = base.rsplit_once('/').unwrap();
        let url = if query.is_empty() {
            format!("{server}/{name}")
        } else {
            format!("{server}/{name}?{query}")
        };
        migrate(&mut mmorpg_postgres::connect(&url).unwrap()).unwrap();
        client
            .batch_execute("SELECT pg_advisory_unlock(1139)")
            .unwrap();
        Some(Self { admin, name, url })
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        if let Ok(mut client) = mmorpg_postgres::connect(&self.admin) {
            let _ = client.batch_execute(&format!(
                "DROP DATABASE IF EXISTS {} WITH (FORCE)",
                self.name
            ));
        }
    }
}

/// The coordinator: zone grants and their journal fences, granted and
/// retired together.
struct Coordinator(postgres::Client);

impl Coordinator {
    fn grant(&mut self, zone: ZoneId, host: &str, expected_epoch: u64) -> StreamFence {
        let mut transaction = self.0.transaction().unwrap();
        let grant = directory::acquire_in(
            &mut transaction,
            zone,
            HostId::new(host).unwrap(),
            expected_epoch,
            Duration::from_secs(600),
            Instant::now(),
        )
        .unwrap();
        let fence =
            install_writer_in(&mut transaction, grant.lease().clone(), expected_epoch).unwrap();
        transaction.commit().unwrap();
        fence
    }

    fn retire(&mut self, fence: &StreamFence) {
        let mut transaction = self.0.transaction().unwrap();
        directory::retire_in(&mut transaction, &fence.lease).unwrap();
        record_retirement_in(&mut transaction, fence).unwrap();
        transaction.commit().unwrap();
    }
}

/// One durable zone: its runtime, the worker its ticks commit through, and
/// the host-phase state a crash loses (frozen and staged transfers).
struct Zone {
    match_id: MatchId,
    fence: StreamFence,
    objects: Arc<InMemory>,
    runtime: Mutex<MatchRuntime<ZoneGameServerAdapter>>,
    channel: HandoffChannel,
    service: Arc<HostedPersistence>,
    worker: Option<PersistenceWorker>,
    staged: Mutex<BTreeMap<TransferId, CharacterTransfer>>,
    handle: tokio::runtime::Handle,
    /// The zone's local write-ahead log: `selective` when set, `snapshot` otherwise.
    wal: Option<std::path::PathBuf>,
}

fn adapter(zone: ZoneId, channel: &HandoffChannel) -> ZoneGameServerAdapter {
    let mut adapter = ZoneGameServerAdapter::with_content(zone, content_for_zone(zone)).unwrap();
    adapter.zone_mut().enable_reward_tracking(256, 64).unwrap();
    adapter.attach_handoffs(channel.clone());
    adapter
}

fn config(
    url: &str,
    fence: StreamFence,
    objects: &Arc<InMemory>,
    startup: Startup,
    wal: Option<&std::path::Path>,
) -> HostedPersistenceConfig {
    let zone = fence.lease.zone_id;
    let permit = LocalZonePermit::from_confirmed_lease(
        fence.lease.clone(),
        Instant::now(),
        Duration::from_secs(600),
    )
    .unwrap();
    HostedPersistenceConfig {
        primary_url: url.to_owned(),
        durability: Durability::Fenced,
        database_timeout: TIMEOUT,
        fence,
        journal_limits: JournalLimits {
            max_batch_bytes: 1024 * 1024,
            max_retained_bytes: 4 * 1024 * 1024,
            max_retained_batches: 100,
            max_replay_ticks: 100,
        },
        objects: CheckpointStore::Memory(objects.clone()),
        checkpoint_limits: CheckpointLimits {
            max_compressed_bytes: 1024 * 1024,
            max_decoded_bytes: 4 * 1024 * 1024,
            timeout: TIMEOUT,
        },
        // Every committed tick is checkpointed (`snapshot`), so a recovering worker
        // starts from the crashed one's last committed tick; `selective` snapshots only on
        // startup and recovers from its log.
        checkpoint_interval_ticks: if wal.is_some() { 1_000_000 } else { 1 },
        content: content_for_zone(zone),
        match_id: zone_match_id(zone).unwrap(),
        startup,
        authority: Some(Arc::new(permit)),
        handoffs: true,
        ops: None,
        crash_loss: if wal.is_some() {
            super::hosted::CrashLoss::Selective
        } else {
            super::hosted::CrashLoss::Snapshot
        },
        wal: wal.map(|dir| super::wal::WalSettings {
            dir: dir.to_owned(),
            sync: Duration::from_millis(10),
            transient_ticks: 1,
        }),
        replay_recording: false,
    }
}

impl Zone {
    async fn bootstrap(url: &str, fence: StreamFence, wal: Option<std::path::PathBuf>) -> Self {
        let zone = fence.lease.zone_id;
        let channel = HandoffChannel::default();
        let mut runtime = MatchRuntime::new_with_replay_capture(adapter(zone, &channel), 30);
        let image = runtime.checkpoint_replay().unwrap();
        let objects = Arc::new(InMemory::new());
        let (service, ready, worker) = HostedPersistence::start(config(
            url,
            fence.clone(),
            &objects,
            Startup::Bootstrap(image.clone()),
            wal.as_deref(),
        ))
        .await
        .unwrap();
        assert_eq!(ready, image);
        Self {
            match_id: zone_match_id(zone).unwrap(),
            fence,
            objects,
            runtime: Mutex::new(runtime),
            channel,
            service,
            worker: Some(worker),
            staged: Mutex::default(),
            handle: tokio::runtime::Handle::current(),
            wal,
        }
    }

    /// The zone's host dies: its worker, runtime and host-phase state go.
    /// The next epoch's worker recovers it from the checkpoint and journal.
    fn crash_and_recover(&mut self, url: &str, coordinator: &mut Coordinator, host: &str) {
        drop(self.worker.take());
        coordinator.retire(&self.fence);
        let fence = coordinator.grant(self.fence.lease.zone_id, host, self.fence.lease.epoch);
        let channel = HandoffChannel::default();
        let (service, image, worker) = self
            .handle
            .block_on(HostedPersistence::start(config(
                url,
                fence.clone(),
                &self.objects,
                Startup::Recover,
                self.wal.as_deref(),
            )))
            .unwrap();
        let runtime =
            MatchRuntime::restore_from_recovery(adapter(fence.lease.zone_id, &channel), image)
                .unwrap();
        self.fence = fence;
        self.channel = channel;
        self.runtime = Mutex::new(runtime);
        self.service = service;
        self.worker = Some(worker);
        self.staged = Mutex::default();
    }

    /// Runs one tick and commits it as the publication gate does.
    async fn tick(&self) {
        let batch = {
            let mut runtime = self.runtime.lock().unwrap();
            let snapshot = runtime.advance_tick().unwrap();
            let journal = runtime.replay_log().unwrap().clone();
            let checkpoint = runtime.checkpoint_replay().unwrap();
            SnapshotCommitBatch {
                match_id: self.match_id.clone(),
                snapshot,
                journal,
                checkpoint,
            }
        };
        self.service.commit(&batch).await.unwrap();
    }

    /// One tick whose batch is captured after `late` ran, as game-server starts the batch
    /// of a commit that landed between ticks (`start_pending`): the journal carries what
    /// `late` applied, the snapshot is still the tick's.
    fn tick_with_late(&self, late: impl FnOnce()) {
        let snapshot = self.runtime.lock().unwrap().advance_tick().unwrap();
        late();
        let batch = {
            let mut runtime = self.runtime.lock().unwrap();
            SnapshotCommitBatch {
                match_id: self.match_id.clone(),
                snapshot,
                journal: runtime.replay_log().unwrap().clone(),
                checkpoint: runtime.checkpoint_replay().unwrap(),
            }
        };
        self.handle.block_on(self.service.commit(&batch)).unwrap();
    }

    fn ticks(&self, count: usize) {
        for _ in 0..count {
            self.handle.block_on(self.tick());
        }
    }

    fn lease(&self) -> mmorpg_control_plane::ZoneLease {
        self.fence.lease.clone()
    }

    fn holder(&self) -> LeaseHolder {
        holder(&self.fence.lease)
    }

    fn store(&self) -> HostedHandoffs {
        HostedHandoffs {
            service: Arc::clone(&self.service),
            runtime: self.handle.clone(),
        }
    }

    /// The store seam as the source uses it: a freeze or take-back commits
    /// with the zone's next tick, which runs beside the step.
    fn ticking(&self) -> Ticking<'_> {
        Ticking(self)
    }

    fn live(&self, session: Option<PlayerId>) -> Live<'_> {
        Live {
            zone: self,
            session,
        }
    }

    /// A new session, as a client connecting to the zone.
    fn session(&self, token: u8) -> (PlayerId, u32) {
        let lease = self
            .runtime
            .lock()
            .unwrap()
            .admit(ReconnectToken([token; 16]))
            .unwrap();
        (lease.player_id, lease.connection_epoch)
    }

    fn claim(&self, character: &CharacterId, player: PlayerId) -> Result<Acquired, String> {
        self.handle
            .block_on(self.service.claim(character.clone(), player))
            .map_err(|error| error.to_string())?
            .map(|claimed| claimed.acquired)
            .map_err(|error| error.to_string())
    }

    /// Whether the zone holds no character any more (it could be suspended).
    fn holds_none(&self) -> bool {
        self.handle.block_on(self.service.can_suspend()).unwrap()
    }
}

struct Ticking<'a>(&'a Zone);

impl Ticking<'_> {
    fn with_tick<T>(
        &self,
        step: impl Future<Output = Result<Result<T, StoreError>, game_server::PersistenceError>>,
    ) -> Result<T, StoreError> {
        let (result, ()) = self
            .0
            .handle
            .block_on(async { tokio::join!(step, self.0.tick()) });
        result.map_err(|cause| StoreError::Backend(cause.to_string()))?
    }
}

impl HandoffStore for Ticking<'_> {
    fn begin_handoff(
        &mut self,
        lease: &CharacterLease,
        transfer: &CharacterTransfer,
        to: LeaseHolder,
    ) -> Result<(), StoreError> {
        let service = &self.0.service;
        self.with_tick(service.begin_handoff(lease.clone(), transfer.clone(), to))
    }

    fn complete_handoff(
        &mut self,
        id: &CharacterId,
        transfer_id: TransferId,
    ) -> Result<Acquired, StoreError> {
        self.0.store().complete_handoff(id, transfer_id)
    }

    fn cancel_handoff(
        &mut self,
        id: &CharacterId,
        transfer_id: TransferId,
    ) -> Result<bool, StoreError> {
        let service = &self.0.service;
        self.with_tick(service.cancel_handoff(id.clone(), transfer_id))
    }

    fn pending_handoff(&mut self, id: &CharacterId) -> Result<Option<PendingHandoff>, StoreError> {
        self.0.store().pending_handoff(id)
    }

    fn retire_handoff(
        &mut self,
        id: &CharacterId,
        transfer_id: TransferId,
    ) -> Result<(), StoreError> {
        self.0.store().retire_handoff(id, transfer_id)
    }
}

/// A zone's side of the transfer through trusted host inputs, as the
/// handoff host drives a live zone.
struct Live<'a> {
    zone: &'a Zone,
    session: Option<PlayerId>,
}

impl Live<'_> {
    fn submit(&self, payload: &[u8]) -> Result<(), HandoffError> {
        let player = self
            .session
            .ok_or_else(|| HandoffError::Host("no session".into()))?;
        self.zone
            .runtime
            .lock()
            .unwrap()
            .submit_host_input(player, payload)
            .map_err(|error| HandoffError::Host(error.to_string()))
    }
}

impl TransferZone for Live<'_> {
    fn zone_id(&self) -> ZoneId {
        self.zone.fence.lease.zone_id
    }

    fn freeze(
        &mut self,
        _player: PlayerId,
        _character: CharacterId,
        transfer_id: TransferId,
        _arrival: CharacterLocation,
    ) -> Result<CharacterTransfer, HandoffError> {
        self.submit(&freeze_input(transfer_id))?;
        self.zone
            .channel
            .frozen(transfer_id)
            .ok_or_else(|| HandoffError::Host("the zone froze no transfer".into()))
    }

    fn has_frozen(&self, transfer_id: TransferId) -> bool {
        self.zone.channel.frozen(transfer_id).is_some()
    }

    fn abort(&mut self, transfer_id: TransferId) -> Result<PlayerId, HandoffError> {
        self.submit(&take_back_input(transfer_id))?;
        self.session
            .ok_or_else(|| HandoffError::Host("no session".into()))
    }

    fn retire(&mut self, transfer_id: TransferId) {
        self.zone.channel.retire(
            transfer_id,
            Redirect {
                destination: EAST,
                route: "east".into(),
            },
        );
    }

    fn stage(&mut self, transfer: CharacterTransfer) -> Result<(), HandoffError> {
        let zone = self.zone_id();
        ZoneSimulation::with_content(zone, content_for_zone(zone))?
            .stage_transfer(transfer.clone())?;
        self.zone
            .staged
            .lock()
            .unwrap()
            .insert(transfer.transfer_id, transfer);
        Ok(())
    }

    fn has_staged(&self, transfer_id: TransferId) -> bool {
        self.zone.staged.lock().unwrap().contains_key(&transfer_id)
    }

    fn discard(&mut self, transfer_id: TransferId) {
        self.zone.staged.lock().unwrap().remove(&transfer_id);
    }

    fn activate(&mut self, transfer_id: TransferId, _player: PlayerId) -> Result<(), HandoffError> {
        let transfer = self
            .zone
            .staged
            .lock()
            .unwrap()
            .get(&transfer_id)
            .cloned()
            .ok_or(HandoffError::Invalid("not staged"))?;
        self.submit(
            &arrival_input(&transfer).map_err(|error| HandoffError::Host(error.to_string()))?,
        )
    }
}

/// A character of West's, claimed and due to travel to East's waystone.
struct Traveller {
    character: CharacterId,
    player: PlayerId,
    lease: CharacterLease,
    arrival: CharacterLocation,
}

/// Fields drop in order: the zones' workers first, the database last.
struct World {
    west: Zone,
    east: Zone,
    authority: PostgresHandoffs,
    coordinator: Coordinator,
    /// Runs the zones' commits; the zones hold its handle.
    _runtime: tokio::runtime::Runtime,
    database: Database,
}

fn transfer_id() -> TransferId {
    TransferId::new(0x1139).unwrap()
}

impl World {
    fn new() -> Option<Self> {
        Self::with_logs(None)
    }

    /// Both zones under `selective`, each with its own local log under a fresh directory
    /// named after `name`.
    fn selective(name: &str) -> Option<Self> {
        Self::with_logs(Some(
            std::env::temp_dir().join(format!("mmorpg-transfer-{name}-{}", std::process::id())),
        ))
    }

    fn with_logs(logs: Option<std::path::PathBuf>) -> Option<Self> {
        if let Some(logs) = &logs {
            let _ = std::fs::remove_dir_all(logs);
        }
        let wal = |zone: &str| logs.as_ref().map(|logs| logs.join(zone));
        let database = Database::create()?;
        let mut coordinator = Coordinator(mmorpg_postgres::connect(&database.url).unwrap());
        let west = coordinator.grant(WEST, "west", 0);
        let east = coordinator.grant(EAST, "east", 0);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (west, east) = runtime.block_on(async {
            (
                Zone::bootstrap(&database.url, west, wal("west")).await,
                Zone::bootstrap(&database.url, east, wal("east")).await,
            )
        });
        Some(Self {
            authority: PostgresHandoffs::connect(&database.url, TIMEOUT).unwrap(),
            database,
            coordinator,
            west,
            east,
            _runtime: runtime,
        })
    }

    fn crash_west(&mut self) {
        self.west
            .crash_and_recover(&self.database.url, &mut self.coordinator, "west");
    }

    fn crash_east(&mut self) {
        self.east
            .crash_and_recover(&self.database.url, &mut self.coordinator, "east");
    }

    /// Claims a fresh character in West beside its waystone and sends it to
    /// East's; it is due to leave once the zone ticked.
    fn traveller(&self, name: &str) -> Traveller {
        let west = &self.west;
        let (player, epoch) = west.session(1);
        let character = CharacterId::new(name).unwrap();
        let lease = west.claim(&character, player).unwrap().lease;
        let content = content_for_zone(WEST);
        let mut scratch = ZoneSimulation::with_content(WEST, Arc::clone(&content)).unwrap();
        scratch
            .create_character(player, ClassChoice::from_appearance(4).unwrap())
            .unwrap();
        let mut state = scratch.snapshot().unwrap();
        let body = state
            .players
            .iter_mut()
            .find(|body| body.player_id == player)
            .unwrap();
        body.position = [
            seam_test::STONE[0] as f32,
            90.0,
            seam_test::STONE[1] as f32 + 300.0,
        ];
        let scratch = ZoneSimulation::from_snapshot(state, content).unwrap();
        let mut record = scratch
            .capture_character(player, character.clone())
            .unwrap();
        record.waystones =
            WaystoneSet::from_ids([GREYHAVEN_OUTPOST, SEAM_TEST_WEST, SEAM_TEST_EAST]).unwrap();
        {
            let mut runtime = west.runtime.lock().unwrap();
            runtime
                .submit_host_input(
                    player,
                    &ZoneGameServerAdapter::character_admission_input(&record).unwrap(),
                )
                .unwrap();
            let travel = mmorpg_protocol::encode_command(ZoneCommand::UseWaystone {
                waystone: SEAM_TEST_EAST,
            });
            runtime.submit_command(player, epoch, 1, &travel).unwrap();
        }
        west.ticks(3);
        let due = west
            .channel
            .departures()
            .into_iter()
            .find(|due| due.player == player)
            .expect("the traveller is due to leave");
        // `selective` writes a new character first when its handoff freezes it.
        assert!(
            self.committed(&character)
                .is_none_or(|record| record.location.zone_id == WEST)
        );
        Traveller {
            character,
            player,
            lease,
            arrival: due.destination,
        }
    }

    /// Source: freeze, the store's pending handoff with West's tick, prepare.
    fn begin(&mut self, traveller: &Traveller) -> Result<CharacterTransfer, HandoffError> {
        begin_outbound(
            &mut self.west.live(Some(traveller.player)),
            &mut self.west.ticking(),
            &mut self.authority,
            &OutboundRequest {
                player: traveller.player,
                character: &traveller.lease,
                source: &self.west.lease(),
                destination: &self.east.lease(),
                transfer_id: transfer_id(),
                arrival: traveller.arrival,
            },
        )
    }

    /// Destination: stage, accept and take the lease under East's grant.
    fn accept(&mut self, transfer: CharacterTransfer) -> Result<Acquired, HandoffError> {
        accept_inbound(
            &mut self.east.live(None),
            &mut self.east.store(),
            &mut self.authority,
            &self.east.lease(),
            transfer,
        )
    }

    fn retire(&mut self, traveller: &Traveller) -> Result<(), HandoffError> {
        retire_outbound(
            &mut self.west.live(Some(traveller.player)),
            &mut self.west.store(),
            &mut self.authority,
            &self.west.lease(),
            &traveller.character,
            transfer_id(),
        )
    }

    /// Destination: the client connects, claims the arrival and goes live
    /// with East's next committed tick.
    fn arrive(&mut self, character: &CharacterId) -> Result<PlayerId, String> {
        let (player, _) = self.east.session(2);
        self.east.claim(character, player)?;
        activate_inbound(
            &mut self.east.live(Some(player)),
            &mut self.authority,
            transfer_id(),
            player,
        )
        .map_err(|error| error.to_string())?;
        self.east.ticks(1);
        Ok(player)
    }

    fn committed(&self, character: &CharacterId) -> Option<mmorpg_core::CharacterRecord> {
        self.entry(character).map(|committed| committed.record)
    }

    fn leased_by(&self, character: &CharacterId) -> Option<LeaseHolder> {
        self.entry(character)
            .and_then(|committed| committed.leased_by)
    }

    fn entry(&self, character: &CharacterId) -> Option<mmorpg_characters::Committed> {
        PostgresEntries::connect(&self.database.url, TIMEOUT)
            .unwrap()
            .transaction(|store| store.committed(character))
            .unwrap()
    }

    fn pending(&self, character: &CharacterId) -> Option<PendingHandoff> {
        PostgresEntries::connect(&self.database.url, TIMEOUT)
            .unwrap()
            .transaction(|store| store.pending_handoff(character))
            .unwrap()
    }
}

/// The whole transfer: each phase commits with its zone's ticks, under its
/// zone's grant, and the character is live in exactly one zone throughout.
#[test]
fn a_transfer_between_durable_zones_commits_each_phase_with_their_ticks() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("durable-walker");
    let transfer = world.begin(&walker).unwrap();
    // The freeze and the store's pending handoff committed with West's tick.
    assert_eq!(
        world
            .pending(&walker.character)
            .map(|pending| pending.transfer),
        Some(transfer.clone())
    );
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.west.holder())
    );
    // West ticks on: the departing character is neither written nor released.
    world.west.ticks(2);
    assert!(world.pending(&walker.character).is_some());
    assert!(!world.west.holds_none());

    let acquired = world.accept(transfer.clone()).unwrap();
    assert_eq!(acquired.lease.holder, world.east.holder());
    assert_eq!(acquired.record.as_ref(), Some(&transfer.record));
    assert_eq!(world.pending(&walker.character), None);
    // A resent offer answers from the store.
    assert_eq!(world.accept(transfer.clone()).unwrap(), acquired);

    world.retire(&walker).unwrap();
    assert!(
        world.west.holds_none(),
        "retirement drops West's binding unwritten"
    );
    world.west.ticks(1);

    world.arrive(&walker.character).unwrap();
    world.east.ticks(2);
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.east.holder())
    );
    assert_eq!(
        world.committed(&walker.character).unwrap().location.zone_id,
        EAST
    );
    assert!(!world.east.holds_none());
}

/// Source crashes after the tick that froze the player, before the store
/// recorded the handoff: nothing left the zone durably, and West's next
/// epoch takes the character back from its last committed record.
#[test]
fn a_source_crash_after_the_freeze_tick_keeps_the_character_at_the_source() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("frozen-walker");
    let before = world.committed(&walker.character).unwrap();
    world
        .west
        .live(Some(walker.player))
        .freeze(
            walker.player,
            walker.character.clone(),
            transfer_id(),
            walker.arrival,
        )
        .unwrap();
    world.west.ticks(2);
    assert!(
        world
            .west
            .handle
            .block_on(
                world
                    .west
                    .service
                    .admitted(walker.player, walker.character.clone())
            )
            .unwrap(),
        "the frozen character's binding is held, not released"
    );
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.west.holder())
    );

    world.crash_west();
    assert_eq!(world.pending(&walker.character), None);
    let (player, _) = world.west.session(3);
    let acquired = world.west.claim(&walker.character, player).unwrap();
    assert_eq!(acquired.lease.holder, world.west.holder());
    assert_eq!(acquired.record, Some(before));
}

/// #1546: the freeze lands in a batch whose snapshot is the tick before it, so the
/// player is still live there and only the next batch has the player gone, with no
/// freeze in its journal. The worker holds the frozen binding through that batch (it
/// took the absence for a lost session and released the character, and the zone
/// fenced itself once the refused handoff put the player back live), and the handoff
/// begins.
#[test]
fn a_freeze_after_its_batch_snapshot_still_holds_the_character() {
    let Some(world) = World::new() else {
        return;
    };
    let walker = world.traveller("late-freeze-walker");
    let mut frozen = None;
    world.west.tick_with_late(|| {
        frozen = Some(
            world
                .west
                .live(Some(walker.player))
                .freeze(
                    walker.player,
                    walker.character.clone(),
                    transfer_id(),
                    walker.arrival,
                )
                .unwrap(),
        );
    });
    world.west.ticks(2);
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.west.holder()),
        "the frozen character is held, not released"
    );
    assert!(!world.west.holds_none());
    let transfer = frozen.unwrap();
    world
        .west
        .ticking()
        .begin_handoff(&walker.lease, &transfer, world.east.holder())
        .unwrap();
    assert_eq!(
        world
            .pending(&walker.character)
            .map(|pending| pending.transfer),
        Some(transfer)
    );
}

/// Source crashes after the store recorded the handoff with its tick, before
/// any handoff record existed: a late offer is refused, and West's next
/// epoch cancels the handoff and keeps the character.
#[test]
fn a_source_crash_after_the_handoff_began_is_cancelled_by_its_next_epoch() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("begun-walker");
    let transfer = world
        .west
        .live(Some(walker.player))
        .freeze(
            walker.player,
            walker.character.clone(),
            transfer_id(),
            walker.arrival,
        )
        .unwrap();
    world
        .west
        .ticking()
        .begin_handoff(&walker.lease, &transfer, world.east.holder())
        .unwrap();
    assert!(world.pending(&walker.character).is_some());

    world.crash_west();
    assert!(
        world.accept(transfer.clone()).is_err(),
        "no handoff record: nothing to accept"
    );
    assert!(!world.east.live(None).has_staged(transfer_id()));
    let lease = world.west.lease();
    assert!(matches!(
        resolve_pending_handoff(
            &mut world.west.store(),
            &mut world.authority,
            &lease,
            &walker.character
        ),
        Ok(Resolution::Cancelled(_))
    ));
    let (player, _) = world.west.session(3);
    assert_eq!(
        world
            .west
            .claim(&walker.character, player)
            .unwrap()
            .lease
            .holder,
        world.west.holder()
    );
}

/// Source crashes after preparing, before the destination accepted: West's
/// next epoch aborts the handoff, and the destination's acceptance loses.
#[test]
fn a_source_crash_before_acceptance_aborts_the_transfer() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("prepared-walker");
    let transfer = world.begin(&walker).unwrap();

    world.crash_west();
    let lease = world.west.lease();
    assert!(matches!(
        resolve_pending_handoff(
            &mut world.west.store(),
            &mut world.authority,
            &lease,
            &walker.character
        ),
        Ok(Resolution::Cancelled(_))
    ));
    assert_eq!(
        world.accept(transfer),
        Err(HandoffError::ControlPlane(
            ControlPlaneError::TransferAborted(handoff_id(transfer_id()))
        ))
    );
    let (player, _) = world.west.session(3);
    let acquired = world.west.claim(&walker.character, player).unwrap();
    assert_eq!(acquired.lease.holder, world.west.holder());
    assert_eq!(acquired.record.unwrap().location.zone_id, WEST);
}

/// Destination crashes after staging, before accepting: the source takes the
/// transfer back with its next tick, and its player is live and written again.
#[test]
fn a_destination_crash_before_acceptance_puts_the_player_back_at_the_source() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("returning-walker");
    let transfer = world.begin(&walker).unwrap();
    world.east.live(None).stage(transfer.clone()).unwrap();

    world.crash_east();
    let lease = world.west.lease();
    let outcome = reconcile_outbound(
        &mut world.west.live(Some(walker.player)),
        &mut world.west.ticking(),
        &mut world.authority,
        &lease,
        &walker.character,
        transfer_id(),
    );
    assert_eq!(outcome, Ok(OutboundOutcome::Restored(Some(walker.player))));
    assert_eq!(world.pending(&walker.character), None);
    world.west.ticks(2);
    assert!(
        world
            .west
            .handle
            .block_on(
                world
                    .west
                    .service
                    .admitted(walker.player, walker.character.clone())
            )
            .unwrap()
    );
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.west.holder())
    );
    assert_eq!(
        world.accept(transfer),
        Err(HandoffError::ControlPlane(
            ControlPlaneError::TransferAborted(handoff_id(transfer_id()))
        ))
    );
}

/// Destination crashes after its acceptance was recorded, before the store
/// moved the lease: the source retires, and the destination's next epoch
/// completes the handoff and takes the character from the transfer's record.
#[test]
fn a_destination_crash_after_acceptance_completes_with_its_next_epoch() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("accepted-walker");
    let transfer = world.begin(&walker).unwrap();
    world.east.live(None).stage(transfer.clone()).unwrap();
    world
        .authority
        .accept(handoff_id(transfer_id()), &world.east.lease())
        .unwrap();

    world.crash_east();
    assert!(world.pending(&walker.character).is_some());
    let lease = world.west.lease();
    let outcome = reconcile_outbound(
        &mut world.west.live(Some(walker.player)),
        &mut world.west.ticking(),
        &mut world.authority,
        &lease,
        &walker.character,
        transfer_id(),
    );
    assert_eq!(outcome, Ok(OutboundOutcome::Retired));
    assert!(world.west.holds_none());

    let lease = world.east.lease();
    assert!(matches!(
        resolve_pending_handoff(
            &mut world.east.store(),
            &mut world.authority,
            &lease,
            &walker.character
        ),
        Ok(Resolution::Completed(_))
    ));
    let (player, _) = world.east.session(3);
    let acquired = world.east.claim(&walker.character, player).unwrap();
    assert_eq!(acquired.lease.holder, world.east.holder());
    assert_eq!(acquired.record, Some(transfer.record));
}

/// Destination crashes after taking the lease, before its client claimed the
/// arrival: the source retires, and the destination's next epoch supersedes
/// the lease with the transfer's record.
#[test]
fn a_destination_crash_before_activation_keeps_the_transferred_record() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("arriving-walker");
    let transfer = world.begin(&walker).unwrap();
    world.accept(transfer.clone()).unwrap();

    world.crash_east();
    world.retire(&walker).unwrap();
    assert!(world.west.holds_none());
    assert_eq!(world.pending(&walker.character), None);
    let (player, _) = world.east.session(3);
    let acquired = world.east.claim(&walker.character, player).unwrap();
    assert_eq!(acquired.lease.holder, world.east.holder());
    assert_eq!(acquired.record, Some(transfer.record));
}

/// An accepted arrival nobody claims goes back to the store under East's
/// grant, with the transfer's record, and logs in afresh.
#[test]
fn an_unclaimed_arrival_returns_to_the_store() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("unclaimed-walker");
    let transfer = world.begin(&walker).unwrap();
    world.accept(transfer.clone()).unwrap();
    world.retire(&walker).unwrap();
    assert!(!world.east.holds_none(), "the arrival waits for its claim");

    world
        .east
        .handle
        .block_on(world.east.service.release_arrival(walker.character.clone()))
        .unwrap()
        .unwrap();
    assert!(world.east.holds_none());
    assert_eq!(world.leased_by(&walker.character), None);
    assert_eq!(world.committed(&walker.character), Some(transfer.record));
    let (player, _) = world.east.session(3);
    assert_eq!(
        world
            .east
            .claim(&walker.character, player)
            .unwrap()
            .lease
            .holder,
        world.east.holder()
    );
}

/// Source crashes after the destination accepted, before it retired: the
/// fenced source counts as retired, the destination activates, and the
/// source's next epoch cannot take the character back.
#[test]
fn a_source_crash_after_acceptance_lets_the_destination_go_live() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("crossing-walker");
    let transfer = world.begin(&walker).unwrap();
    world.accept(transfer).unwrap();

    world.crash_west();
    assert_eq!(
        source_retired(&mut world.authority, transfer_id()),
        Ok(true)
    );
    world.arrive(&walker.character).unwrap();
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.east.holder())
    );
    let (player, _) = world.west.session(3);
    assert!(world.west.claim(&walker.character, player).is_err());
    assert_eq!(
        world.committed(&walker.character).unwrap().location.zone_id,
        EAST
    );
}

/// Destination crashes after the activating tick committed: its next epoch
/// recovers the character live from its own journal and the store.
#[test]
fn a_destination_crash_after_activation_recovers_the_arrived_character() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("arrived-walker");
    let transfer = world.begin(&walker).unwrap();
    world.accept(transfer).unwrap();
    world.retire(&walker).unwrap();
    world.arrive(&walker.character).unwrap();

    world.crash_east();
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.east.holder())
    );
    assert!(
        !world.east.holds_none(),
        "the recovered zone holds the arrived character"
    );
    assert_eq!(
        world.committed(&walker.character).unwrap().location.zone_id,
        EAST
    );
    // The source took part in none of it after retiring.
    assert!(world.west.holds_none());
}

impl World {
    /// Destination: `player`'s claim binds the arrival, then its activation runs.
    fn claim_and_activate(
        &mut self,
        character: &CharacterId,
        player: PlayerId,
    ) -> Result<(), HandoffError> {
        self.east.claim(character, player).unwrap();
        activate_inbound(
            &mut self.east.live(Some(player)),
            &mut self.authority,
            transfer_id(),
            player,
        )
    }

    /// The handoff host's undo of a failed activation.
    fn return_arrival(&self, character: &CharacterId, player: PlayerId) -> bool {
        self.east
            .handle
            .block_on(self.east.service.return_arrival(character.clone(), player))
            .unwrap()
            .unwrap()
    }
}

/// Review of #1366: the session that claimed an arrival closed before its arrival
/// input. Until the binding is returned, another session's claim is refused; once
/// returned, the next session claims the arrival and goes live with it.
#[test]
fn an_arrival_whose_session_closed_before_activation_waits_for_the_next_claim() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("closed-walker");
    let transfer = world.begin(&walker).unwrap();
    world.accept(transfer.clone()).unwrap();
    world.retire(&walker).unwrap();

    // A session that is gone: the binding is taken, the arrival input fails.
    let gone: PlayerId = 77;
    assert!(matches!(
        world.claim_and_activate(&walker.character, gone),
        Err(HandoffError::Host(_))
    ));
    let (next, _) = world.east.session(3);
    assert!(
        world.east.claim(&walker.character, next).is_err(),
        "bound to the closed session"
    );
    assert!(world.return_arrival(&walker.character, gone));
    assert!(
        !world.return_arrival(&walker.character, gone),
        "returned once"
    );

    let player = world.arrive(&walker.character).unwrap();
    assert!(
        world
            .east
            .handle
            .block_on(
                world
                    .east
                    .service
                    .admitted(player, walker.character.clone())
            )
            .unwrap()
    );
    assert_eq!(world.committed(&walker.character), Some(transfer.record));
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.east.holder())
    );
}

/// Review of #1366: activation is refused while the source has not retired. The
/// returned arrival waits; once the source retired, a new session claims it.
#[test]
fn an_arrival_refused_before_its_source_retired_is_claimed_by_a_new_session() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("early-walker");
    let transfer = world.begin(&walker).unwrap();
    world.accept(transfer).unwrap();

    let (early, _) = world.east.session(4);
    assert_eq!(
        world.claim_and_activate(&walker.character, early),
        Err(HandoffError::NotCommitted(transfer_id()))
    );
    assert!(world.return_arrival(&walker.character, early));
    world.east.ticks(2);
    assert!(!world.east.holds_none(), "the arrival waits for its claim");

    world.retire(&walker).unwrap();
    world.arrive(&walker.character).unwrap();
    assert_eq!(
        world.leased_by(&walker.character),
        Some(world.east.holder())
    );
}

/// Review of #1366: a returned arrival nobody claims again still expires: its
/// release returns the character to the store.
#[test]
fn a_returned_arrival_still_expires() {
    let Some(mut world) = World::new() else {
        return;
    };
    let walker = world.traveller("expiring-walker");
    let transfer = world.begin(&walker).unwrap();
    world.accept(transfer.clone()).unwrap();
    world.retire(&walker).unwrap();
    assert!(world.claim_and_activate(&walker.character, 77).is_err());
    assert!(world.return_arrival(&walker.character, 77));

    world
        .east
        .handle
        .block_on(world.east.service.release_arrival(walker.character.clone()))
        .unwrap()
        .unwrap();
    assert!(world.east.holds_none());
    assert_eq!(world.leased_by(&walker.character), None);
    assert_eq!(world.committed(&walker.character), Some(transfer.record));
}

/// `selective`: the source crashes after the handoff began. Its local log holds the
/// traveller's earlier outcome (its creation), but the freeze wrote the frozen record and the
/// handoff is pending in the store: recovery drops the outcome and writes nothing, the next
/// epoch cancels the handoff, and the character exists once, at the source, with exactly its
/// frozen record.
#[test]
fn selective_a_source_crash_mid_handoff_keeps_one_copy() {
    let Some(mut world) = World::selective("mid-handoff") else {
        return;
    };
    let walker = world.traveller("selective-walker");
    let transfer = world
        .west
        .live(Some(walker.player))
        .freeze(
            walker.player,
            walker.character.clone(),
            transfer_id(),
            walker.arrival,
        )
        .unwrap();
    // The freeze's batch writes the new character's frozen record; the begin follows it.
    world.west.ticks(1);
    world
        .west
        .ticking()
        .begin_handoff(&walker.lease, &transfer, world.east.holder())
        .unwrap();
    assert!(world.pending(&walker.character).is_some());
    let frozen = world.entry(&walker.character).unwrap();

    world.crash_west();
    let after = world.entry(&walker.character).unwrap();
    assert_eq!(
        (after.revision, &after.record),
        (frozen.revision, &frozen.record),
        "recovery wrote nothing over the frozen record"
    );
    let lease = world.west.lease();
    assert!(matches!(
        resolve_pending_handoff(
            &mut world.west.store(),
            &mut world.authority,
            &lease,
            &walker.character
        ),
        Ok(Resolution::Cancelled(_))
    ));
    assert!(
        world.accept(transfer).is_err(),
        "the destination never gets a copy"
    );
    let (player, _) = world.west.session(3);
    let claimed = world.west.claim(&walker.character, player).unwrap();
    assert_eq!(claimed.lease.holder, world.west.holder());
    assert_eq!(claimed.record, Some(frozen.record));
}

/// A character whose stored receipts exceed the zone's bound (256 here) is refused alone: the
/// zone goes on admitting others, and the refused character's lease is free again, so it
/// enters once it fits.
#[test]
fn a_character_over_the_receipt_bound_is_refused_alone() {
    let Some(mut world) = World::new() else {
        return;
    };
    let hoarder = CharacterId::new("receipt-hoarder").unwrap();
    let (player, _) = world.east.session(1);
    world.east.claim(&hoarder, player).unwrap();
    let cancel = |world: &World| {
        let service = &world.east.service;
        world.east.handle.block_on(service.cancel_pending(player))
    };
    cancel(&world).unwrap();
    world
        .coordinator
        .0
        .execute(
            "INSERT INTO mmorpg_persistence.grants (grant_id,character_id,zone_id,world_id,timeline,journal_position,record_revision,reward_key) SELECT 'hoard-'||quest,$1,902,gen_random_uuid(),0,0,1,'\\x0100'::bytea FROM generate_series(1,257) AS quest",
            &[&hoarder.as_str()],
        )
        .unwrap();

    for _ in 0..2 {
        let refused = world.east.claim(&hoarder, player).unwrap_err();
        assert!(refused.contains("admission refused"), "{refused}");
    }
    let (other, _) = world.east.session(2);
    let visitor = CharacterId::new("receipt-visitor").unwrap();
    world.east.claim(&visitor, other).unwrap();
    world.east.ticks(1);

    world
        .coordinator
        .0
        .execute("DELETE FROM mmorpg_persistence.grants", &[])
        .unwrap();
    world.east.claim(&hoarder, player).unwrap();
}
