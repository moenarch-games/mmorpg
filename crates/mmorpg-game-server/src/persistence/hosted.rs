//! Bounded storage worker behind game-server's commit pipeline. The worker owns
//! PostgreSQL clients for their entire lifetime, including destruction. It never
//! holds a simulation/runtime lock or computes gameplay outcomes.
//!
//! Hot state in memory, the database for cold state (ADR 0023): every batch the
//! zone hands over updates the worker's bindings, each in-zone character's latest
//! record and its unpersisted grants, without a database round trip. The database
//! receives only claims (the lease, a cold read), logouts and session ends (final
//! record, grants, release), handoff steps, a snapshot every checkpoint interval
//! (the checkpoint object, then its reference with every in-zone character's record
//! and grants in one transaction) and, under [`CrashLoss::Events`], the records of
//! characters a batch granted rewards to. A crash rolls the zone back to its last
//! snapshot; recovery reconciles each character with the store before serving.
//!
//! Cross-zone transfers (#1139, ADR 0007): the worker is a
//! [`HandoffStore`](crate::handoff::HandoffStore) through [`HostedHandoffs`].
//! A freeze is journalled with the zone's tick: the batch whose journal applies
//! the freeze holds the character's binding ([`crate::transit`]) and writes its
//! frozen record, and the store's pending handoff commits with the next batch,
//! never on its own. A take-back cancels it the same way, before the restored
//! player's next record write. The destination's acceptance commits the
//! transfer's record and lease under the destination's grant; the arriving
//! character becomes a binding its claim takes. Retirement drops the source's
//! binding without a write.
use super::{
    CharacterWrite, GrantId, HandoffBegin, TickTransfers,
    checkpoints::{CheckpointError, CheckpointLimits, CheckpointObjects, S3Config},
    postgres::{JournalLimits, PostgresJournal, StreamFence},
    wal::{self, WalCharacter, WalSettings, WalWriter},
};
use crate::ZoneGameServerAdapter;
use crate::diagnostics::replay::{HeldReplay, RECORDER_BYTES, RecorderWork, ReplayRecorder};
use crate::durable_commit::{self, CommitWork, CommittedTick, StoredCharacter};
use crate::transit::{self, Action, Presence, Transit, TransitWork};
use game_server::{
    MatchId, MatchRuntime, PersistenceError, RecoveryImage, SnapshotCommitBatch,
    SnapshotCommitFuture, SnapshotCommitter,
};
use mmorpg_characters::{Acquired, CharacterLease, LeaseHolder, PendingHandoff, StoreError};
use mmorpg_core::{CharacterId, CharacterRecord, CharacterTransfer, TransferId, ZoneContent};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc as blocking,
    },
    thread,
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

type Reply<T> = oneshot::Sender<Result<T, PersistenceError>>;
/// A transfer step's reply: the store's own error, typed, inside the worker's.
type StoreReply<T> = Reply<Result<T, StoreError>>;
/// How many committed ticks a begun handoff waits for its freeze to commit
/// before it is refused (#1139): the live host freezes the player through a
/// host input, which a tick already captured does not have yet.
const BEGIN_WAIT_TICKS: u32 = 64;
/// At most this many queued claims share one lease transaction (#1449), which keeps
/// the transaction short.
const MAX_CLAIM_GROUP: usize = 64;

pub(crate) struct ClaimedCharacter {
    pub acquired: Acquired,
    pub receipts: Vec<mmorpg_core::RewardKey>,
}

/// How much progress a crash may lose (`MMORPG_CRASH_LOSS`, ADR 0023).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum CrashLoss {
    /// The default (#1548): important outcomes (progress, items, copper, rewards) are
    /// appended to the local write-ahead log ([`super::wal`]) with the batch that made them,
    /// and transient state (position, health, resources) once per transient interval.
    /// Recovery restores the last snapshot, writes each character's latest logged outcome to
    /// the store once and continues its session from it; nothing is replayed.
    #[default]
    Selective,
    /// A crash rolls the zone and its in-zone characters back to the last snapshot.
    Snapshot,
    /// As `Snapshot`, and a batch that grants a character rewards writes its record and
    /// grants at once, so rewards that reached the store stand after a crash.
    Events,
    /// A diagnostic baseline (#1548): as `Snapshot`, and every batch's accepted inputs are
    /// appended to the local write-ahead log ([`super::wal`]), which recovery replays after
    /// the snapshot, to the last whole tick it holds.
    Wal,
}

impl CrashLoss {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "selective" => Ok(Self::Selective),
            "snapshot" => Ok(Self::Snapshot),
            "events" => Ok(Self::Events),
            "wal" => Ok(Self::Wal),
            other => Err(format!(
                "MMORPG_CRASH_LOSS must be selective, snapshot, events or wal, not {other:?}"
            )),
        }
    }
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Selective => "selective",
            Self::Snapshot => "snapshot",
            Self::Events => "events",
            Self::Wal => "wal",
        }
    }
    /// Whether the policy keeps a local write-ahead log (`MMORPG_WAL_DIR`).
    pub(crate) const fn logs(self) -> bool {
        matches!(self, Self::Selective | Self::Wal)
    }
}

/// What a recovered zone does before its first tick (ADR 0023): the store's view of each
/// character the snapshot held decides whether its session continues.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Recovered {
    /// Sessions whose character moved on in the store after the snapshot (logged out,
    /// handed off, or written again): they end through the zone's ordinary departure path,
    /// without a write. See [`ZoneGameServerAdapter::end_sessions_on_recovery`].
    pub departures: Vec<game_server::PlayerId>,
    /// World loot the store holds receipts for, loaded on a continuing session so the
    /// rolled-back zone never pays it again: a character that logged out after the
    /// snapshot may have taken it.
    pub world_receipts: Option<(game_server::PlayerId, Vec<mmorpg_core::RewardKey>)>,
}

impl Recovered {
    /// Loads the world receipts into a zone restored from the snapshot, as recorded host
    /// inputs before its first tick.
    pub(crate) fn load_world_receipts(
        &self,
        runtime: &mut MatchRuntime<ZoneGameServerAdapter>,
    ) -> Result<(), PersistenceError> {
        if let Some((player, keys)) = &self.world_receipts {
            for key in keys {
                let input = ZoneGameServerAdapter::reward_receipt_input(*key).map_err(error)?;
                runtime.submit_host_input(*player, &input).map_err(error)?;
            }
        }
        Ok(())
    }
}

/// `selective` recovery's readmissions: by continuing session, the record recovery wrote for
/// its character and the personal receipts the store holds for it after that write.
type Readmissions = Vec<(
    game_server::PlayerId,
    CharacterRecord,
    Vec<mmorpg_core::RewardKey>,
)>;

pub(crate) enum Durability {
    #[cfg(test)]
    Replicated {
        standby_url: String,
    },
    Production {
        standby_url: String,
    },
    /// Production's zone-grant fencing (`ensure_writer_in` in every
    /// transaction) on one PostgreSQL without a standby: the trusted-LAN host
    /// (#1139). A commit is as durable as that one database.
    Fenced,
}
/// Where verified checkpoints live.
pub(crate) enum CheckpointStore {
    S3(S3Config),
    /// A local directory (the trusted-LAN host, #1139).
    Directory(std::path::PathBuf),
    #[cfg(test)]
    Memory(Arc<dyn object_store::ObjectStore>),
}
pub(crate) enum Startup {
    Bootstrap(RecoveryImage),
    Recover,
    /// Bootstraps from the image while the zone's journal is new, otherwise
    /// recovers (the trusted-LAN host, #1139: no separate bootstrap step).
    Resume(RecoveryImage),
}
pub(crate) struct HostedPersistenceConfig {
    pub primary_url: String,
    pub durability: Durability,
    pub database_timeout: Duration,
    pub fence: StreamFence,
    pub journal_limits: JournalLimits,
    pub objects: CheckpointStore,
    pub checkpoint_limits: CheckpointLimits,
    pub checkpoint_interval_ticks: u64,
    pub content: Arc<ZoneContent>,
    pub match_id: MatchId,
    pub startup: Startup,
    pub authority: Option<Arc<mmorpg_control_plane::LocalZonePermit>>,
    /// The zone takes part in cross-zone handoff: its journal may hold
    /// waystone departures, which recovery replays as the live zone ran them.
    pub handoffs: bool,
    /// Where the worker records operator metrics (#1358).
    pub ops: Option<Arc<crate::operations::ZoneOps>>,
    /// How much a crash may lose (ADR 0023).
    pub crash_loss: CrashLoss,
    /// The local write-ahead log, which [`CrashLoss::Selective`] and [`CrashLoss::Wal`] require.
    pub wal: Option<WalSettings>,
    /// `MMORPG_DIAGNOSTICS_REPLAY=1` (#1583): the worker keeps a bounded in-memory record of
    /// the zone's accepted inputs for replay slices, whatever the crash-loss policy.
    pub replay_recording: bool,
}

pub(crate) struct HostedPersistence {
    requests: mpsc::Sender<Request>,
    cancelled: Arc<AtomicBool>,
    cancellation: blocking::SyncSender<Cancel>,
    recovered: Recovered,
}
pub(crate) struct PersistenceWorker {
    requests: mpsc::Sender<Request>,
    cancelled: Arc<AtomicBool>,
    cancellation: blocking::SyncSender<Cancel>,
    thread: Option<thread::JoinHandle<()>>,
}
enum Cancel {
    Query,
    Stop,
}
enum Request {
    Tick {
        batch: SnapshotCommitBatch,
        reply: Reply<()>,
    },
    Claim {
        id: CharacterId,
        player: game_server::PlayerId,
        reply: StoreReply<ClaimedCharacter>,
    },
    SessionLease {
        player: game_server::PlayerId,
        reply: Reply<Option<CharacterLease>>,
    },
    Checkpoint {
        reply: Reply<()>,
    },
    Suspend {
        image: RecoveryImage,
        reply: Reply<()>,
    },
    ColdRestore {
        reply: Reply<RecoveryImage>,
    },
    /// The committed checkpoint and journal suffix as recovery reads them, without sessions (#1496).
    ReplayJournal {
        reply: Reply<HeldReplay>,
    },
    CanSuspend {
        reply: Reply<bool>,
    },
    AdmissionState {
        player: game_server::PlayerId,
        character: CharacterId,
        reply: Reply<bool>,
    },
    ReleasedState {
        player: game_server::PlayerId,
        reply: Reply<bool>,
    },
    PendingCharacter {
        player: game_server::PlayerId,
        reply: Reply<Option<CharacterId>>,
    },
    CancelPending {
        player: game_server::PlayerId,
        reply: Reply<()>,
    },
    BeginHandoff {
        begin: Box<HandoffBegin>,
        reply: StoreReply<()>,
    },
    CompleteHandoff {
        id: CharacterId,
        transfer_id: TransferId,
        reply: StoreReply<Acquired>,
    },
    CancelHandoff {
        id: CharacterId,
        transfer_id: TransferId,
        reply: StoreReply<bool>,
    },
    PendingHandoff {
        id: CharacterId,
        reply: StoreReply<Option<PendingHandoff>>,
    },
    RetireHandoff {
        id: CharacterId,
        transfer_id: TransferId,
        reply: StoreReply<()>,
    },
    ReleaseArrival {
        id: CharacterId,
        reply: StoreReply<()>,
    },
    ReturnArrival {
        id: CharacterId,
        player: game_server::PlayerId,
        reply: StoreReply<bool>,
    },
    /// Operator reads and the audit (#1358).
    Operator {
        query: OperatorQuery,
        reply: Reply<serde_json::Value>,
    },
    Audit {
        entry: super::postgres::AuditEntry,
        reply: Reply<super::postgres::AuditRecorded>,
    },
    FinishAudit {
        operation: String,
        outcome: String,
        reply: Reply<()>,
    },
    Stop,
}
/// What an operator reads through a zone's storage worker (#1358).
pub(crate) enum OperatorQuery {
    /// The character's binding here: its player, whether its session claimed it, and
    /// where it stands in a transfer.
    Binding(CharacterId),
    /// Committed facts from the store.
    Character(CharacterId),
    Audit(u32),
    Ledger,
}

/// Dropping any in-flight persistence request permanently fences this worker.
/// Cancellation is sent to a separately owned blocking canceller, never executed
/// on an async executor thread. PostgreSQL may already have committed: recovery,
/// rather than another live tick, resolves that uncertainty.
struct Pending<'a> {
    service: &'a HostedPersistence,
    complete: bool,
    mutating: bool,
}
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if !self.complete && self.mutating {
            self.service.cancel();
        }
    }
}
impl HostedPersistence {
    pub(crate) async fn start(
        config: HostedPersistenceConfig,
    ) -> Result<(Arc<Self>, RecoveryImage, PersistenceWorker), PersistenceError> {
        if config.authority.is_none() {
            return Err(error(
                "replicated zone persistence requires a confirmed local authority permit",
            ));
        }
        if let Some(permit) = &config.authority {
            if !permit.lease().same_authority(&config.fence.lease) {
                return Err(error("storage permit differs from journal authority"));
            }
            permit
                .ensure_current(config.fence.lease.zone_id)
                .map_err(error)?;
        }
        if config.checkpoint_interval_ticks == 0 {
            return Err(error("checkpoint interval must be positive"));
        }
        if config.crash_loss.logs() != config.wal.is_some() {
            return Err(error(
                "MMORPG_CRASH_LOSS=selective and wal need MMORPG_WAL_DIR, and only they use one (ADR 0023)",
            ));
        }
        let (requests, receiver) = mpsc::channel(1);
        let (cancellation, cancellations) = blocking::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let (ready, startup) = oneshot::channel();
        let worker_cancellation = cancellation.clone();
        let thread = thread::Builder::new()
            .name("mmorpg-zone-persistence".into())
            .spawn(move || {
                run(
                    config,
                    receiver,
                    worker_cancelled,
                    cancellations,
                    worker_cancellation,
                    ready,
                );
            })
            .map_err(error)?;
        let driver = PersistenceWorker {
            requests: requests.clone(),
            cancelled: Arc::clone(&cancelled),
            cancellation: cancellation.clone(),
            thread: Some(thread),
        };
        let (image, recovered) = startup.await.map_err(error)??;
        let service = Arc::new(Self {
            requests,
            cancelled,
            cancellation,
            recovered,
        });
        Ok((service, image, driver))
    }
    /// What the zone does before its first tick after this worker's recovery (ADR 0023):
    /// sessions to end and world receipts to load. Empty after a bootstrap.
    pub(crate) fn recovered(&self) -> &Recovered {
        &self.recovered
    }
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.cancellation.try_send(Cancel::Query);
        let _ = self.requests.try_send(Request::Stop);
    }
    async fn request<T>(
        &self,
        make: impl FnOnce(Reply<T>) -> Request,
    ) -> Result<T, PersistenceError> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(error("zone persistence is fenced"));
        }
        let (reply, response) = oneshot::channel();
        let request = make(reply);
        let mutating = match &request {
            Request::AdmissionState { .. }
            | Request::SessionLease { .. }
            | Request::ReleasedState { .. }
            | Request::PendingCharacter { .. }
            | Request::ColdRestore { .. }
            | Request::ReplayJournal { .. }
            | Request::CanSuspend { .. }
            | Request::PendingHandoff { .. }
            | Request::Operator { .. } => false,
            Request::Tick { .. }
            | Request::Audit { .. }
            | Request::FinishAudit { .. }
            | Request::Claim { .. }
            | Request::Checkpoint { .. }
            | Request::Suspend { .. }
            | Request::CancelPending { .. }
            | Request::BeginHandoff { .. }
            | Request::CompleteHandoff { .. }
            | Request::CancelHandoff { .. }
            | Request::RetireHandoff { .. }
            | Request::ReleaseArrival { .. }
            | Request::ReturnArrival { .. }
            | Request::Stop => true,
        };
        let mut pending = Pending {
            service: self,
            complete: false,
            mutating,
        };
        self.requests.send(request).await.map_err(error)?;
        let result = response.await.map_err(error)?;
        pending.complete = true;
        result
    }
    /// Binds `id` to `player`: the store's lease, an arrival a completed
    /// handoff left here, or the binding the player already has. The store's
    /// own refusal (another holder, a pending handoff) comes back typed.
    pub(crate) async fn claim(
        &self,
        id: CharacterId,
        player: game_server::PlayerId,
    ) -> Result<Result<ClaimedCharacter, StoreError>, PersistenceError> {
        self.request(|reply| Request::Claim { id, player, reply })
            .await
    }
    /// The lease of the character `player` plays here, while it is resident
    /// (#1139): what a departure hands over.
    pub(crate) async fn session_lease(
        &self,
        player: game_server::PlayerId,
    ) -> Result<Option<CharacterLease>, PersistenceError> {
        self.request(|reply| Request::SessionLease { player, reply })
            .await
    }
    /// An operator read (#1358); never mutates storage.
    pub(crate) async fn operator_query(
        &self,
        query: OperatorQuery,
    ) -> Result<serde_json::Value, PersistenceError> {
        self.request(|reply| Request::Operator { query, reply })
            .await
    }
    /// Records an operator intervention under this zone writer's fence before it runs.
    pub(crate) async fn record_operation(
        &self,
        entry: super::postgres::AuditEntry,
    ) -> Result<super::postgres::AuditRecorded, PersistenceError> {
        self.request(|reply| Request::Audit { entry, reply }).await
    }
    pub(crate) async fn finish_operation(
        &self,
        operation: String,
        outcome: String,
    ) -> Result<(), PersistenceError> {
        self.request(|reply| Request::FinishAudit {
            operation,
            outcome,
            reply,
        })
        .await
    }
    pub(crate) fn is_fenced(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub(crate) async fn admitted(
        &self,
        player: game_server::PlayerId,
        character: CharacterId,
    ) -> Result<bool, PersistenceError> {
        self.request(|reply| Request::AdmissionState {
            player,
            character,
            reply,
        })
        .await
    }
    pub(crate) async fn released(
        &self,
        player: game_server::PlayerId,
    ) -> Result<bool, PersistenceError> {
        self.request(|reply| Request::ReleasedState { player, reply })
            .await
    }
    pub(crate) async fn pending_character(
        &self,
        player: game_server::PlayerId,
    ) -> Result<Option<CharacterId>, PersistenceError> {
        self.request(|reply| Request::PendingCharacter { player, reply })
            .await
    }
    pub(crate) async fn cancel_pending(
        &self,
        player: game_server::PlayerId,
    ) -> Result<(), PersistenceError> {
        self.request(|reply| Request::CancelPending { player, reply })
            .await
    }

    pub(crate) async fn can_suspend(&self) -> Result<bool, PersistenceError> {
        self.request(|reply| Request::CanSuspend { reply }).await
    }

    /// Confirm the exact completed empty boundary before the runtime is released.
    pub(crate) async fn confirm_suspension(
        &self,
        image: RecoveryImage,
    ) -> Result<(), PersistenceError> {
        self.request(|reply| Request::Suspend { image, reply })
            .await
    }

    /// The zone's replay as the worker holds it in memory, for a playtest incident's replay
    /// slice (#1496): its diagnostics record of accepted inputs (#1583), or the last batch's
    /// baseline alone. Sessions and reconnect tokens stay behind. Read-only.
    pub(crate) async fn replay_journal(&self) -> Result<HeldReplay, PersistenceError> {
        self.request(|reply| Request::ReplayJournal { reply }).await
    }

    /// Read actual object-store and journal evidence, never a fresh-world fallback.
    pub(crate) async fn cold_restore(&self) -> Result<RecoveryImage, PersistenceError> {
        self.request(|reply| Request::ColdRestore { reply }).await
    }

    /// Lifecycle capture uses the last committed immutable image. The caller
    /// drains/stops the live host before requesting its final checkpoint.
    pub(crate) async fn checkpoint(&self) -> Result<(), PersistenceError> {
        self.request(|reply| Request::Checkpoint { reply }).await
    }
}

/// Transfer steps (#1139), which the durable handoff host drives through
/// [`HostedHandoffs`].
impl HostedPersistence {
    /// Source: the zone froze the character held under `lease`. Returns once
    /// the pending handoff committed with a tick that has the player frozen,
    /// so it waits for the zone's next committed tick.
    pub(crate) async fn begin_handoff(
        &self,
        lease: CharacterLease,
        transfer: CharacterTransfer,
        to: LeaseHolder,
    ) -> Result<Result<(), StoreError>, PersistenceError> {
        let begin = Box::new(HandoffBegin {
            lease,
            transfer,
            to,
        });
        self.request(|reply| Request::BeginHandoff { begin, reply })
            .await
    }
    /// Destination: commits the accepted transfer's record and lease under
    /// this zone's grant; a lease of this zone becomes an arrival to claim.
    pub(crate) async fn complete_handoff(
        &self,
        id: CharacterId,
        transfer_id: TransferId,
    ) -> Result<Result<Acquired, StoreError>, PersistenceError> {
        self.request(|reply| Request::CompleteHandoff {
            id,
            transfer_id,
            reply,
        })
        .await
    }
    /// Takes a handoff back. One this zone's departing character is in
    /// commits with the zone's next tick, before its next record write.
    pub(crate) async fn cancel_handoff(
        &self,
        id: CharacterId,
        transfer_id: TransferId,
    ) -> Result<Result<bool, StoreError>, PersistenceError> {
        self.request(|reply| Request::CancelHandoff {
            id,
            transfer_id,
            reply,
        })
        .await
    }
    pub(crate) async fn pending_handoff(
        &self,
        id: CharacterId,
    ) -> Result<Result<Option<PendingHandoff>, StoreError>, PersistenceError> {
        self.request(|reply| Request::PendingHandoff { id, reply })
            .await
    }
    /// Source: the destination holds the character; its binding goes, unwritten.
    pub(crate) async fn retire_handoff(
        &self,
        id: CharacterId,
        transfer_id: TransferId,
    ) -> Result<Result<(), StoreError>, PersistenceError> {
        self.request(|reply| Request::RetireHandoff {
            id,
            transfer_id,
            reply,
        })
        .await
    }
    /// Destination: the session that claimed the arrival `id` never made it live
    /// (its connection closed, or the source has not retired yet). The binding
    /// becomes an arrival again, for another session's claim or its expiry.
    /// `false` when there was nothing to return: no such binding, another
    /// session's, or one already live.
    pub(crate) async fn return_arrival(
        &self,
        id: CharacterId,
        player: game_server::PlayerId,
    ) -> Result<Result<bool, StoreError>, PersistenceError> {
        self.request(|reply| Request::ReturnArrival { id, player, reply })
            .await
    }
    /// Destination: returns an arrival nobody claimed to the store.
    pub(crate) async fn release_arrival(
        &self,
        id: CharacterId,
    ) -> Result<Result<(), StoreError>, PersistenceError> {
        self.request(|reply| Request::ReleaseArrival { id, reply })
            .await
    }
}

/// The worker as the handoff steps' store (#1139): each step blocks on the
/// worker's answer, so it runs off the async executor, as the handoff steps
/// always do. A worker that is fenced or gone answers with a backend error.
pub(crate) struct HostedHandoffs {
    pub service: Arc<HostedPersistence>,
    pub runtime: tokio::runtime::Handle,
}

impl HostedHandoffs {
    fn wait<T>(
        &self,
        step: impl Future<Output = Result<Result<T, StoreError>, PersistenceError>>,
    ) -> Result<T, StoreError> {
        self.runtime
            .block_on(step)
            .map_err(|cause| StoreError::Backend(cause.to_string()))?
    }
}

impl crate::handoff::HandoffStore for HostedHandoffs {
    fn begin_handoff(
        &mut self,
        lease: &CharacterLease,
        transfer: &CharacterTransfer,
        to: LeaseHolder,
    ) -> Result<(), StoreError> {
        self.wait(
            self.service
                .begin_handoff(lease.clone(), transfer.clone(), to),
        )
    }

    fn complete_handoff(
        &mut self,
        id: &CharacterId,
        transfer_id: TransferId,
    ) -> Result<Acquired, StoreError> {
        self.wait(self.service.complete_handoff(id.clone(), transfer_id))
    }

    fn cancel_handoff(
        &mut self,
        id: &CharacterId,
        transfer_id: TransferId,
    ) -> Result<bool, StoreError> {
        self.wait(self.service.cancel_handoff(id.clone(), transfer_id))
    }

    fn pending_handoff(&mut self, id: &CharacterId) -> Result<Option<PendingHandoff>, StoreError> {
        self.wait(self.service.pending_handoff(id.clone()))
    }

    fn retire_handoff(
        &mut self,
        id: &CharacterId,
        transfer_id: TransferId,
    ) -> Result<(), StoreError> {
        self.wait(self.service.retire_handoff(id.clone(), transfer_id))
    }
}
impl SnapshotCommitter for HostedPersistence {
    fn commit<'a>(&'a self, batch: &'a SnapshotCommitBatch) -> SnapshotCommitFuture<'a> {
        Box::pin(async move {
            self.request(|reply| Request::Tick {
                batch: SnapshotCommitBatch {
                    match_id: batch.match_id.clone(),
                    snapshot: batch.snapshot.clone(),
                    journal: batch.journal.clone(),
                    checkpoint: batch.checkpoint.clone(),
                },
                reply,
            })
            .await
        })
    }
}
impl PersistenceWorker {
    pub(crate) async fn shutdown(mut self) -> Result<(), PersistenceError> {
        let _ = self.requests.send(Request::Stop).await;
        if let Some(worker) = self.thread.take() {
            tokio::task::spawn_blocking(move || {
                worker
                    .join()
                    .map_err(|_| error("persistence worker panicked"))
            })
            .await
            .map_err(error)??;
        }
        Ok(())
    }

    /// A test's crash: the worker goes as [`Drop`] lets it (cancelled, no final snapshot),
    /// and the test waits until its thread has stopped. Its WAL writer drains and joins with
    /// it, so the files the crash left are settled before the test reads them or the next
    /// writer recovers from them.
    #[cfg(test)]
    pub(crate) fn crash(mut self) {
        let thread = self.thread.take();
        drop(self);
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}
impl Drop for PersistenceWorker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.cancellation.try_send(Cancel::Query);
        let _ = self.requests.try_send(Request::Stop);
    }
}

struct Binding {
    player: game_server::PlayerId,
    /// The lease and what the store holds for the character: the revision and record
    /// this zone last wrote, or found at the claim.
    acquired: Acquired,
    seen: bool,
    transit: Transit,
    /// Hot state (ADR 0023): the character's record as the zone's last batch had it.
    latest: Option<CharacterRecord>,
    /// Grants the zone paid the character that no write has carried yet; each write of
    /// its record carries all of them.
    unpersisted: BTreeSet<GrantId>,
    /// `selective`: the record the local log last carried for it since the store's (`None`:
    /// the store's is the last), and how many of `unpersisted` that entry carried.
    logged: Option<CharacterRecord>,
    logged_grants: usize,
}

impl Binding {
    fn new(player: game_server::PlayerId, acquired: Acquired) -> Self {
        Self {
            player,
            acquired,
            seen: false,
            transit: Transit::Resident,
            latest: None,
            unpersisted: BTreeSet::new(),
            logged: None,
            logged_grants: 0,
        }
    }
    /// The unpersisted grants as the local log keeps them: encoded reward receipts.
    fn encoded_grants(&self) -> Result<Vec<Vec<u8>>, PersistenceError> {
        self.unpersisted
            .iter()
            .map(|grant| {
                let key = grant
                    .reward_key()
                    .ok_or_else(|| error("an unpersisted grant has no reward"))?;
                mmorpg_protocol::encode_reward_receipt(key).map_err(error)
            })
            .collect()
    }
    /// A write of `record` carrying every unpersisted grant (and its creation, for a
    /// character the store has no record of yet), or `None` when the store already holds
    /// exactly that.
    fn write(
        &self,
        record: &CharacterRecord,
        release: bool,
        work: &mut CommitWork,
    ) -> Result<Option<CharacterWrite>, PersistenceError> {
        let mut grants = self.unpersisted.clone();
        if self.acquired.record.is_none() {
            let id = &self.acquired.lease.character_id;
            grants.insert(
                GrantId::new(format!("character/{}/creation", id.as_str())).map_err(error)?,
            );
        }
        Ok(durable_commit::needs_write(
            self.acquired.record.as_ref(),
            record,
            release,
            !grants.is_empty(),
            work,
        )
        .then(|| CharacterWrite {
            lease: self.acquired.lease.clone(),
            expected_revision: self.acquired.revision,
            record: record.clone(),
            grants,
            release,
        }))
    }
    /// Whether the snapshot's zone holds the character live, as recovery will find it.
    fn in_zone(&self) -> bool {
        self.seen && self.transit == Transit::Resident && self.latest.is_some()
    }
}
/// A transfer step that commits with the zone's next tick.
enum Queued {
    Begin {
        begin: Box<HandoffBegin>,
        reply: StoreReply<()>,
        /// Committed ticks that did not have the freeze yet.
        waited: u32,
    },
    Cancel {
        id: CharacterId,
        transfer_id: TransferId,
        reply: StoreReply<bool>,
    },
}
struct State {
    journal: PostgresJournal,
    objects: CheckpointObjects,
    runtime: tokio::runtime::Runtime,
    fence: StreamFence,
    content: Arc<ZoneContent>,
    match_id: MatchId,
    position: u64,
    reward_lives: BTreeMap<mmorpg_core::CreatureId, u64>,
    reward_floors: mmorpg_core::IncidentFloors,
    receipt_limit: Option<u32>,
    /// The zone's last batch, as a recovery image: hot, not yet in the store.
    last_image: RecoveryImage,
    checkpoint_interval: u64,
    last_attempt_tick: u64,
    /// The tick of the last committed snapshot, at the stream's `position`.
    snapshot_tick: u64,
    crash_loss: CrashLoss,
    /// The open segment of the local write-ahead log under [`CrashLoss::logs`].
    wal: Option<WalWriter>,
    /// Diagnostics replay only (#1583): the accepted inputs since a recent baseline.
    replay: Option<ReplayRecorder>,
    /// `selective`: ticks between logs of transient state, and the tick the next is due.
    transient_ticks: u64,
    next_transient: u64,
    /// Sessions recovery ends without a write (ADR 0023), by character, until a batch
    /// no longer holds them: their records and grants are not this zone's to store.
    leaving: BTreeMap<CharacterId, game_server::PlayerId>,
    /// Freezes the last batch's journal applied to players its snapshot still had live:
    /// they count with the next batch ([`transit::carry`], #1546).
    carried_freezes: BTreeMap<game_server::PlayerId, TransferId>,
    /// Handed to the host once, at startup.
    recovered: Recovered,
    bindings: BTreeMap<CharacterId, Binding>,
    /// Characters a completed handoff leased to this zone, until claimed.
    arrivals: BTreeMap<CharacterId, Acquired>,
    /// Transfer steps waiting for the zone's next tick.
    queued: Vec<Queued>,
    cancelled: Arc<AtomicBool>,
    authority: Option<Arc<mmorpg_control_plane::LocalZonePermit>>,
    ops: Option<Arc<crate::operations::ZoneOps>>,
    ops_work: crate::operations::OpsWork,
}
impl State {
    fn holder(&self) -> LeaseHolder {
        LeaseHolder {
            zone_id: self.fence.lease.zone_id,
            zone_epoch: self.fence.lease.epoch,
        }
    }
    /// Whether the zone holds or awaits any character: no suspension or cold
    /// restore while it does.
    fn holds_characters(&self) -> bool {
        !self.bindings.is_empty() || !self.arrivals.is_empty() || !self.queued.is_empty()
    }
    /// One character-store step in its own transaction, fenced by the zone's
    /// grant (`ensure_writer_in` with production durability) and the local
    /// permit before and after.
    fn authorized<T>(
        &mut self,
        step: impl FnOnce(
            &mut mmorpg_characters::CharacterStore<
                mmorpg_characters::postgres::PostgresTransactionEntries<'_>,
            >,
        ) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let backend = |cause: PersistenceError| StoreError::Backend(cause.to_string());
        self.ensure_authority().map_err(backend)?;
        let result = self.journal.characters(step)?;
        self.ensure_authority().map_err(backend)?;
        Ok(result)
    }
    /// Source: queues the handoff of a frozen character for the next tick, or
    /// answers at once when it already began or cannot.
    fn begin_handoff(&mut self, begin: Box<HandoffBegin>, reply: StoreReply<()>) {
        let transfer_id = begin.transfer.transfer_id;
        let answer = match self.bindings.get(&begin.lease.character_id) {
            Some(binding) if binding.acquired.lease != begin.lease => {
                Some(Err(StoreError::StaleLease))
            }
            Some(binding) => match binding.transit {
                Transit::Departing(transfer) if transfer == transfer_id => Some(Ok(())),
                Transit::Resident => None,
                Transit::Frozen(transfer) if transfer == transfer_id => None,
                Transit::Frozen(other) | Transit::Departing(other) | Transit::Returning(other) => {
                    Some(Err(StoreError::HandoffPending(other)))
                }
            },
            None => Some(Err(StoreError::StaleLease)),
        };
        match answer {
            Some(answer) => {
                let _ = reply.send(Ok(answer));
            }
            None => self.queued.push(Queued::Begin {
                begin,
                reply,
                waited: 0,
            }),
        }
    }
    /// A departing character's take-back commits with the next tick; any
    /// other cancellation (a resolver's) commits now.
    fn cancel_handoff(
        &mut self,
        id: CharacterId,
        transfer_id: TransferId,
    ) -> Option<Result<bool, StoreError>> {
        if self.bindings.get(&id).is_some_and(|binding| {
            matches!(binding.transit, Transit::Frozen(transfer) | Transit::Departing(transfer) if transfer == transfer_id)
        }) {
            return None;
        }
        Some(self.authorized(|store| store.cancel_handoff(&id, transfer_id)))
    }
    /// Destination: the accepted transfer's record and lease, committed under
    /// this zone's grant. A lease of this zone waits for its claim.
    fn complete_handoff(
        &mut self,
        id: CharacterId,
        transfer_id: TransferId,
    ) -> Result<Acquired, StoreError> {
        let acquired = self.authorized(|store| store.complete_handoff(&id, transfer_id))?;
        if acquired.lease.holder == self.holder() && !self.bindings.contains_key(&id) {
            self.arrivals.insert(id, acquired.clone());
        }
        Ok(acquired)
    }
    fn pending_handoff(&mut self, id: &CharacterId) -> Result<Option<PendingHandoff>, StoreError> {
        self.journal.characters(|store| store.pending_handoff(id))
    }
    /// Source: the destination holds the character now. Its binding goes,
    /// unwritten; the store already moved the lease.
    fn retire_handoff(&mut self, id: &CharacterId, transfer_id: TransferId) {
        if self
            .bindings
            .get(id)
            .is_some_and(|binding| binding.transit == Transit::Departing(transfer_id))
        {
            self.bindings.remove(id);
        }
    }
    /// A claimed arrival whose session never went live becomes an arrival
    /// again. Only an unseen, resident binding of `player` qualifies: once a
    /// tick had the character live, its session's own end releases it. The
    /// store is not written: its lease was this zone's all along, and a tick
    /// that wrote the binding meanwhile left its revision in `acquired`. Checked
    /// against the zone's grant and permit before and after, as every step.
    fn return_arrival(
        &mut self,
        id: &CharacterId,
        player: game_server::PlayerId,
    ) -> Result<bool, StoreError> {
        let backend = |cause: PersistenceError| StoreError::Backend(cause.to_string());
        self.ensure_authority().map_err(backend)?;
        let Some(holder) = self
            .bindings
            .get(id)
            .filter(|binding| {
                binding.player == player && !binding.seen && binding.transit == Transit::Resident
            })
            .map(|binding| binding.acquired.lease.holder)
        else {
            return Ok(false);
        };
        // Read under the zone's fence: the store must still lease it here.
        let leased = self
            .journal
            .characters(|store| store.committed(id))?
            .and_then(|committed| committed.leased_by);
        let Some(binding) = self.bindings.remove(id) else {
            return Ok(false);
        };
        if leased != Some(holder) {
            // Not this zone's any more: nothing to return, nor to keep bound.
            return Ok(false);
        }
        self.arrivals.insert(id.clone(), binding.acquired);
        self.ensure_authority().map_err(backend)?;
        Ok(true)
    }
    fn release_arrival(&mut self, id: &CharacterId) -> Result<(), StoreError> {
        let Some(acquired) = self.arrivals.get(id).cloned() else {
            return Ok(());
        };
        self.authorized(|store| store.release(&acquired.lease, None))?;
        self.arrivals.remove(id);
        Ok(())
    }
    fn ensure_authority(&self) -> Result<(), PersistenceError> {
        if let Some(permit) = &self.authority {
            permit
                .ensure_current(self.fence.lease.zone_id)
                .map_err(error)?;
        }
        Ok(())
    }
    fn claim(
        &mut self,
        id: CharacterId,
        player: game_server::PlayerId,
    ) -> Result<ClaimedCharacter, StoreError> {
        let acquired = match self.bound(&id, player)? {
            Some(acquired) => acquired,
            None => {
                let holder = self.holder();
                self.journal
                    .characters(|store| store.acquire(&id, holder))?
            }
        };
        self.admit(id, player, acquired)
    }
    /// What `claim` finds before the store: the lease the player already holds, or
    /// the one a completed handoff left here (`Some`), or `None` when the store must
    /// grant it. Refuses a character or player bound to someone else, or in transit.
    fn bound(
        &self,
        id: &CharacterId,
        player: game_server::PlayerId,
    ) -> Result<Option<Acquired>, StoreError> {
        self.ensure_authority()
            .map_err(|cause| StoreError::Backend(cause.to_string()))?;
        if self
            .bindings
            .get(id)
            .is_some_and(|binding| binding.player != player)
            || self.bindings.values().any(|binding| {
                binding.player == player && binding.acquired.lease.character_id != *id
            })
        {
            return Err(StoreError::Leased(self.holder()));
        }
        // A character between zones is nobody's to admit until its handoff settles.
        if let Some(transfer) = self
            .bindings
            .get(id)
            .and_then(|binding| binding.transit.transfer())
        {
            return Err(StoreError::HandoffPending(transfer));
        }
        Ok(if let Some(binding) = self.bindings.get(id) {
            Some(binding.acquired.clone())
        } else {
            // The completed handoff already leased it here, with the transfer's record.
            self.arrivals.get(id).cloned()
        })
    }
    /// Claims that arrived together (#1449): the leases the store must grant are
    /// acquired in one fenced transaction with one standby confirmation, so a wave of
    /// joins shares a durable commit instead of taking one each. Each claim gets the
    /// answer `claim` would have given it in order: claims of the same character or
    /// player, and a group the store refuses as a whole, go one at a time.
    fn claims(
        &mut self,
        claims: Vec<(CharacterId, game_server::PlayerId)>,
    ) -> Vec<Result<ClaimedCharacter, StoreError>> {
        let characters: BTreeSet<_> = claims.iter().map(|(id, _)| id).collect();
        let players: BTreeSet<_> = claims.iter().map(|(_, player)| player).collect();
        if claims.len() < 2 || characters.len() != claims.len() || players.len() != claims.len() {
            return claims
                .into_iter()
                .map(|(id, player)| self.claim(id, player))
                .collect();
        }
        // Distinct characters and players: no claim's binding changes another's checks.
        let found: Vec<_> = claims
            .iter()
            .map(|(id, player)| self.bound(id, *player))
            .collect();
        let fresh: Vec<CharacterId> = claims
            .iter()
            .zip(&found)
            .filter(|(_, found)| matches!(found, Ok(None)))
            .map(|((id, _), _)| id.clone())
            .collect();
        let holder = self.holder();
        let mut granted = BTreeMap::new();
        if fresh.len() > 1 {
            // In character order, like the tick's writes.
            let ordered: BTreeSet<CharacterId> = fresh.iter().cloned().collect();
            match self.journal.characters(|store| {
                ordered
                    .iter()
                    .map(|id| Ok((id.clone(), store.acquire(id, holder)?)))
                    .collect::<Result<BTreeMap<_, _>, StoreError>>()
            }) {
                Ok(acquired) => granted = acquired,
                // The commit's outcome is unknown, or the worker is fenced: every claim fails.
                Err(error @ (StoreError::Backend(_) | StoreError::Corrupt(_))) => {
                    return claims.iter().map(|_| Err(error.clone())).collect();
                }
                // One lease is refused: rolled back, so each claim asks on its own below.
                Err(_) => {}
            }
        }
        claims
            .into_iter()
            .zip(found)
            .map(|((id, player), found)| {
                let acquired = match found? {
                    Some(acquired) => acquired,
                    None => match granted.remove(&id) {
                        Some(acquired) => acquired,
                        None => self
                            .journal
                            .characters(|store| store.acquire(&id, holder))?,
                    },
                };
                self.admit(id, player, acquired)
            })
            .collect()
    }
    /// Binds a claimed lease to the player, with the reward receipts its admission replays.
    fn admit(
        &mut self,
        id: CharacterId,
        player: game_server::PlayerId,
        acquired: Acquired,
    ) -> Result<ClaimedCharacter, StoreError> {
        self.ensure_authority()
            .map_err(|cause| StoreError::Backend(cause.to_string()))?;
        let receipts = if let Some(maximum) = self.receipt_limit {
            let loaded =
                self.journal
                    .reward_receipts(&id, &self.reward_lives, self.reward_floors, maximum);
            // A lease this claim just took goes back, or the character could enter nowhere.
            if matches!(loaded, Err(StoreError::AdmissionRefused(_)))
                && !self.bindings.contains_key(&id)
                && !self.arrivals.contains_key(&id)
            {
                self.journal
                    .characters(|store| store.release(&acquired.lease, None))?;
            }
            loaded?
        } else {
            Vec::new()
        };
        self.ensure_authority()
            .map_err(|cause| StoreError::Backend(cause.to_string()))?;
        self.arrivals.remove(&id);
        self.bindings
            .entry(id)
            .or_insert_with(|| Binding::new(player, acquired.clone()));
        Ok(ClaimedCharacter { acquired, receipts })
    }
    fn cancel_pending(&mut self, player: game_server::PlayerId) -> Result<(), StoreError> {
        let found = self
            .bindings
            .iter()
            .find(|(_, binding)| binding.player == player);
        let Some((id, binding)) = found else {
            return Ok(());
        };
        if binding.seen {
            return Err(StoreError::StaleLease);
        }
        self.journal
            .characters(|store| store.release(&binding.acquired.lease, None))?;
        let id = id.clone();
        self.bindings.remove(&id);
        Ok(())
    }
    /// `selective` recovery (ADR 0023, #1548): writes each character's latest logged outcome
    /// to the store once, under this epoch's fence, before the zone is reconciled.
    ///
    /// An outcome applies when the store still leases the character to an earlier epoch of
    /// this zone, no handoff is pending, and the store holds exactly the revision the outcome
    /// follows (or, for a character never written, nothing yet). Anything else means the
    /// store moved on after the outcome (a logout, a handoff or a later snapshot wrote a
    /// newer record, which carries everything the outcome did), and the outcome is dropped.
    /// The revision makes the write idempotent: a recovery that crashes after it finds the
    /// store one revision on, holding exactly the outcome's record, and takes it as written.
    ///
    /// The record commits with every grant the outcome carries, like any write. A character
    /// the restored zone holds live in the outcome's session keeps its lease, passed to this
    /// epoch, and is returned with what the store now holds; its session is readmitted from
    /// that record ([`ZoneGameServerAdapter::readmission_input`]) with every personal receipt
    /// the store holds for it that the restored zone could pay again. Any other outcome is
    /// written as a logout: the lease is released, and the next login is admitted from it.
    fn apply_outcomes(
        &mut self,
        outcomes: wal::Outcomes,
        live: &[StoredCharacter],
    ) -> Result<(BTreeMap<CharacterId, Acquired>, Readmissions), PersistenceError> {
        enum Step {
            Write,
            Written,
            Skip,
        }
        self.ensure_authority()?;
        let holder = self.holder();
        let ours = |held: Option<LeaseHolder>| {
            held.is_some_and(|held| {
                held.zone_id == holder.zone_id && held.zone_epoch < holder.zone_epoch
            })
        };
        let mut entries = Vec::with_capacity(outcomes.latest.len());
        for (id, outcome) in outcomes.latest {
            let id = CharacterId::new(id).map_err(error)?;
            let keep = live
                .iter()
                .any(|stored| stored.record.character_id == id && stored.player == outcome.player);
            entries.push((id, outcome, keep));
        }
        let decided = self
            .journal
            .characters(|store| {
                entries
                    .iter()
                    .map(|(id, outcome, keep)| {
                        if store.pending_handoff(id)?.is_some() {
                            return Ok((Step::Skip, None));
                        }
                        let step = match store.committed(id)? {
                            Some(committed)
                                if ours(committed.leased_by)
                                    && committed.revision == outcome.revision =>
                            {
                                Step::Write
                            }
                            Some(committed)
                                if *keep
                                    && ours(committed.leased_by)
                                    && Some(committed.revision)
                                        == outcome.revision.checked_add(1)
                                    && committed.record == outcome.record =>
                            {
                                Step::Written
                            }
                            // Created after the snapshot and never written.
                            None if outcome.revision == 0 => Step::Write,
                            _ => Step::Skip,
                        };
                        if matches!(step, Step::Skip) {
                            return Ok((step, None));
                        }
                        match store.acquire(id, holder) {
                            Ok(acquired)
                                if acquired.revision
                                    == match step {
                                        Step::Written => outcome.revision + 1,
                                        _ => outcome.revision,
                                    } =>
                            {
                                Ok((step, Some(acquired)))
                            }
                            Ok(_) => Ok((Step::Skip, None)),
                            Err(error @ (StoreError::Backend(_) | StoreError::Corrupt(_))) => {
                                Err(error)
                            }
                            Err(_) => Ok((Step::Skip, None)),
                        }
                    })
                    .collect::<Result<Vec<_>, StoreError>>()
            })
            .map_err(error)?;
        let mut writes = Vec::new();
        let mut applied = BTreeMap::new();
        let mut readmissions = Vec::new();
        let (mut written, mut skipped) = (0, 0);
        for ((id, outcome, keep), (step, acquired)) in entries.into_iter().zip(decided) {
            let Some(acquired) = acquired else {
                skipped += 1;
                continue;
            };
            let keys = outcome
                .grants
                .iter()
                .map(|receipt| mmorpg_protocol::decode_reward_receipt(receipt).map_err(error))
                .collect::<Result<Vec<_>, _>>()?;
            let mut after = acquired.clone();
            if matches!(step, Step::Write) {
                let mut binding = Binding::new(outcome.player, acquired);
                for &key in &keys {
                    binding.unpersisted.insert(
                        GrantId::for_reward(
                            &self.fence.world_id,
                            self.fence.lease.zone_id,
                            &id,
                            key,
                        )
                        .map_err(error)?,
                    );
                }
                if let Some(write) =
                    binding.write(&outcome.record, !keep, &mut CommitWork::default())?
                {
                    after.revision = write
                        .expected_revision
                        .checked_add(1)
                        .ok_or_else(|| error("character revision exhausted"))?;
                    writes.push(write);
                    written += 1;
                }
                after.record = Some(outcome.record.clone());
            }
            if keep {
                readmissions.push((outcome.player, outcome.record, keys));
                applied.insert(id, after);
            }
        }
        // In character order, like a batch's writes.
        self.journal
            .commit_cold(self.position, &writes, &TickTransfers::default(), None)
            .map_err(error)?;
        // The outcome carries only the grants no write had carried yet: one a mid-session
        // write took after the snapshot (a handoff freeze that was taken back) is in the store
        // alone. A readmitted session loads every personal receipt the store holds that the
        // restored zone could pay again, as an admission does, so none pays twice (#1581).
        // World loot follows with the reconciliation's world receipts.
        if let Some(maximum) = self.receipt_limit {
            for (_, record, keys) in &mut readmissions {
                let stored = self
                    .journal
                    .reward_receipts(
                        &record.character_id,
                        &self.reward_lives,
                        self.reward_floors,
                        maximum,
                    )
                    .map_err(error)?;
                let mut all: BTreeSet<_> = keys.drain(..).collect();
                all.extend(stored.into_iter().filter(|key| !key.world_owned()));
                keys.extend(all);
            }
        }
        if let Some(ops) = &self.ops {
            eprintln!(
                "ops event=wal-applied zone={} epoch={} written={written} continued={} released={} dropped={skipped}",
                ops.zone(),
                ops.epoch(),
                applied.len(),
                writes.iter().filter(|write| write.release).count(),
            );
        }
        self.ensure_authority()?;
        Ok((applied, readmissions))
    }
    /// Recovery's reconciliation with the store (ADR 0023), in one fenced transaction. A
    /// character the restored zone holds live continues when the store still leases it to
    /// this zone (an earlier epoch), with no handoff pending, at exactly the revision and
    /// record the snapshot wrote: its lease passes to this epoch and its session continues
    /// into reconnect grace. A checkpoint written before ADR 0023 names no revisions; its
    /// records must match instead. Any other character moved on after the snapshot (it
    /// logged out, was handed off, or a later write made the store newer): its session
    /// ends without a write, and its next login is admitted from the store.
    ///
    /// After a `wal` replay (`wal`: the worker's facts as of the last replayed frame) the
    /// revisions are the frame's and the zone's records are newer than the store's: the
    /// revision alone decides, a character the store has no record of yet continues at
    /// revision 0, and each continuing binding gets back the grants no write carried.
    ///
    /// After `selective`'s outcomes (`applied`: what the store holds now for each session
    /// [`Self::apply_outcomes`] continued, under this epoch's lease) those characters continue
    /// at once; the zone has just readmitted each from that record.
    fn reconcile(
        &mut self,
        live: Vec<StoredCharacter>,
        expected: &BTreeMap<String, u64>,
        wal: Option<&BTreeMap<String, WalCharacter>>,
        applied: &BTreeMap<CharacterId, Acquired>,
    ) -> Result<(), PersistenceError> {
        self.ensure_authority()?;
        let holder = self.holder();
        let expected: BTreeMap<String, u64> = match wal {
            Some(facts) => facts
                .iter()
                .map(|(id, fact)| (id.clone(), fact.revision))
                .collect(),
            None => expected.clone(),
        };
        let continues =
            |stored: &StoredCharacter, committed: Option<&mmorpg_characters::Committed>| -> bool {
                committed.is_some_and(|committed| {
                    committed.leased_by.is_some_and(|held| {
                        held.zone_id == holder.zone_id && held.zone_epoch < holder.zone_epoch
                    }) && (wal.is_some() || committed.record == stored.record)
                        && match expected.get(stored.record.character_id.as_str()) {
                            Some(revision) => committed.revision == *revision,
                            None => expected.is_empty() && wal.is_none(),
                        }
                })
            };
        let acquired = self
            .journal
            .characters(|store| {
                live.iter()
                    .map(|stored| {
                        let id = &stored.record.character_id;
                        // `selective`: just written from the log under this epoch's lease, and
                        // the zone readmitted its session from that record.
                        if let Some(acquired) = applied.get(id) {
                            return if acquired.record.as_ref() == Some(&stored.record) {
                                Ok(Some(acquired.clone()))
                            } else {
                                Err(StoreError::Corrupt(
                                    "a readmitted session differs from its written outcome".into(),
                                ))
                            };
                        }
                        let committed = store.committed(id)?;
                        // Created after the snapshot and never written: the WAL names it at
                        // revision 0, and only this zone's earlier epoch may hold its lease.
                        let unwritten = wal.is_some()
                            && committed.is_none()
                            && expected.get(id.as_str()) == Some(&0);
                        if store.pending_handoff(id)?.is_some()
                            || !(unwritten || continues(stored, committed.as_ref()))
                        {
                            return Ok(None);
                        }
                        match store.acquire(id, holder) {
                            Ok(acquired)
                                if !unwritten
                                    || (acquired.revision == 0 && acquired.record.is_none()) =>
                            {
                                Ok(Some(acquired))
                            }
                            Ok(_) => Ok(None),
                            Err(error @ (StoreError::Backend(_) | StoreError::Corrupt(_))) => {
                                Err(error)
                            }
                            Err(_) => Ok(None),
                        }
                    })
                    .collect::<Result<Vec<_>, StoreError>>()
            })
            .map_err(error)?;
        let mut continuing = None;
        for (stored, acquired) in live.into_iter().zip(acquired) {
            let id = stored.record.character_id.clone();
            match acquired {
                Some(acquired) => {
                    continuing.get_or_insert((id.clone(), stored.player));
                    let mut binding = Binding::new(stored.player, acquired);
                    binding.seen = true;
                    binding.latest = Some(stored.record);
                    if let Some(fact) = wal.and_then(|facts| facts.get(id.as_str())) {
                        for receipt in &fact.grants {
                            let key =
                                mmorpg_protocol::decode_reward_receipt(receipt).map_err(error)?;
                            binding.unpersisted.insert(
                                GrantId::for_reward(
                                    &self.fence.world_id,
                                    self.fence.lease.zone_id,
                                    &id,
                                    key,
                                )
                                .map_err(error)?,
                            );
                        }
                    }
                    self.bindings.insert(id, binding);
                }
                None => {
                    self.recovered.departures.push(stored.player);
                    self.leaving.insert(id, stored.player);
                }
            }
        }
        // World loot a departed or logged-out character took after the snapshot holds a
        // receipt the restored zone does not know; a continuing session loads them all.
        if let (Some((id, player)), Some(maximum)) = (continuing, self.receipt_limit) {
            let world: Vec<_> = self
                .journal
                .reward_receipts(&id, &self.reward_lives, self.reward_floors, maximum)
                .map_err(error)?
                .into_iter()
                .filter(|key| key.world_owned())
                .collect();
            if !world.is_empty() {
                self.recovered.world_receipts = Some((player, world));
            }
        }
        if let Some(ops) = &self.ops {
            eprintln!(
                "ops event=zone-reconciled zone={} epoch={} continued={} departed={} crash_loss={}",
                ops.zone(),
                ops.epoch(),
                self.bindings.len(),
                self.recovered.departures.len(),
                self.crash_loss.name()
            );
        }
        self.ensure_authority()
    }

    /// One batch from the zone (ADR 0023): its records and grants update the hot bindings,
    /// and only its cold steps reach the database, in one fenced transaction: the sessions
    /// that ended (final record, grants, release), the characters it froze for a transfer
    /// and the handoff steps queued for it, the characters it granted rewards to under
    /// [`CrashLoss::Events`] and, once per checkpoint interval, the snapshot. A batch
    /// without any costs no database round trip.
    fn tick(&mut self, batch: SnapshotCommitBatch) -> Result<(), PersistenceError> {
        self.ensure_authority()?;
        if let Some(wal) = &self.wal {
            wal.failed()?;
        }
        if batch.match_id != self.match_id || batch.snapshot.tick != batch.checkpoint.current_tick {
            return Err(error("commit batch differs from hosted zone/tick"));
        }
        // The tick's records and reward facts, read from its canonical snapshot without
        // restoring the zone (#1449; `durable-commit-tick` in .performance/contract.json).
        let mut commit_work = CommitWork::default();
        let CommittedTick {
            snapshot: zone,
            records,
            outbox,
        } = durable_commit::committed_tick(
            &batch.snapshot.payload,
            &self.content,
            &mut commit_work,
        )
        .map_err(error)?;
        if zone.zone_id != self.fence.lease.zone_id || zone.tick != batch.snapshot.tick {
            return Err(error("canonical commit differs from fenced zone/tick"));
        }
        // A batch carries every tick since the last one (game-server ADR 0016, #1449): the
        // snapshot is its last tick's, and the outbox holds the grants and departures of all
        // of them.
        let committed = self.last_image.current_tick;
        if batch.snapshot.tick.saturating_sub(committed) > crate::outbox::OUTBOX_TICKS {
            return Err(error(
                "commit batch spans more ticks than the durable outbox keeps",
            ));
        }
        // Sessions recovery ends without a write leave within the first batches.
        let leaving = std::mem::take(&mut self.leaving);
        let mut emitted = BTreeMap::<CharacterId, BTreeSet<GrantId>>::new();
        for grant in outbox.grants_after(committed) {
            if leaving.contains_key(&grant.character)
                && !self.bindings.contains_key(&grant.character)
            {
                continue;
            }
            let id = GrantId::for_reward(
                &self.fence.world_id,
                self.fence.lease.zone_id,
                &grant.character,
                grant.key,
            )
            .map_err(error)?;
            emitted
                .entry(grant.character.clone())
                .or_default()
                .insert(id);
        }
        // Sessions that ended in the batch, and characters it froze for a transfer, each
        // with its record as it left (the latest per character).
        let mut ended = BTreeMap::new();
        let mut froze = BTreeMap::new();
        for departure in outbox.departures_after(committed) {
            let left = if departure.transfer {
                &mut froze
            } else {
                &mut ended
            };
            left.insert(&departure.record.character_id, departure);
        }
        for (id, stored) in &records {
            if !stored.parked
                && self
                    .bindings
                    .get(id)
                    .is_none_or(|binding| binding.player != stored.player)
                && leaving.get(id) != Some(&stored.player)
            {
                return Err(error("active character has no storage lease"));
            }
        }
        self.leaving = leaving
            .into_iter()
            .filter(|(id, player)| {
                records
                    .get(id)
                    .is_some_and(|stored| stored.player == *player)
            })
            .collect();
        // Transfer steps that commit with this batch (#1139): take-backs first, then the
        // begun handoffs of the characters an earlier batch froze. Bookkeeping work per
        // batch: one look per journal record, one step per binding, and one look per live
        // player when the batch froze someone (`zone-transit-tick` in
        // .performance/contract.json).
        let mut work = TransitWork::default();
        let journal_frozen = transit::freezes(batch.journal.records(), &mut work);
        let mut frozen = std::mem::take(&mut self.carried_freezes);
        frozen.extend(&journal_frozen);
        self.carried_freezes = transit::carry(
            journal_frozen,
            records
                .values()
                .filter(|stored| !stored.parked)
                .map(|stored| stored.player),
            &mut work,
        );
        let mut transfers = TickTransfers::default();
        let mut cancel_replies = Vec::new();
        let mut begin_requests = Vec::new();
        for queued in std::mem::take(&mut self.queued) {
            match queued {
                Queued::Cancel {
                    id,
                    transfer_id,
                    reply,
                } => {
                    if let Some(binding) = self.bindings.get_mut(&id) {
                        binding.transit = Transit::Returning(transfer_id);
                    }
                    transfers.cancels.push((id, transfer_id));
                    cancel_replies.push(reply);
                }
                Queued::Begin {
                    begin,
                    reply,
                    waited,
                } => begin_requests.push((begin, reply, waited)),
            }
        }
        let mut writes = Vec::new();
        for (id, binding) in &mut self.bindings {
            let stored = records
                .get(id)
                .filter(|stored| stored.player == binding.player);
            // A session that ended within the batch leaves like a parked one, with the
            // record it had as it left (#1449).
            let ended = stored
                .is_none()
                .then(|| ended.get(id).filter(|left| left.player == binding.player))
                .flatten();
            let presence = match (stored, ended) {
                (Some(stored), _) if stored.parked => Presence::Parked,
                (Some(_), _) => Presence::Live,
                (None, Some(_)) => Presence::Parked,
                (None, None) => Presence::Absent,
            };
            let (transit, action) = transit::step(
                binding.transit,
                binding.seen,
                presence,
                frozen.get(&binding.player).copied(),
                &mut work,
            )
            .map_err(error)?;
            binding.transit = transit;
            if action == Action::Hold {
                // Between zones. A character this batch froze leaves with its frozen record
                // and every grant it earned here, written before its handoff begins (a begin
                // waits a batch for it, below). Any other grant is left over and refused
                // below.
                let frozen = froze
                    .get(id)
                    .filter(|left| left.player == binding.player)
                    .filter(|_| matches!(binding.transit, Transit::Frozen(_)));
                if let Some(frozen) = frozen {
                    binding
                        .unpersisted
                        .extend(emitted.remove(id).unwrap_or_default());
                    binding.latest = Some(frozen.record.clone());
                    writes.extend(binding.write(&frozen.record, false, &mut commit_work)?);
                }
                continue;
            }
            let release = action == Action::Release;
            if let Some(record) = stored
                .map(|stored| &stored.record)
                .or(ended.map(|left| &left.record))
            {
                binding.latest = Some(record.clone());
            }
            let mut earned = emitted.remove(id).unwrap_or_default();
            // The waiting payouts paid as it parked (#1153) leave with its parked record.
            let parked = stored
                .filter(|stored| stored.parked)
                .map(|stored| &stored.grants)
                .or(ended.map(|left| &left.grants));
            for &key in parked.into_iter().flatten() {
                earned.insert(
                    GrantId::for_reward(&self.fence.world_id, self.fence.lease.zone_id, id, key)
                        .map_err(error)?,
                );
            }
            let rewarded = !earned.is_empty();
            binding.unpersisted.append(&mut earned);
            let record = binding.latest.as_ref().or(binding.acquired.record.as_ref());
            if let Some(record) = record
                && (release || (rewarded && self.crash_loss == CrashLoss::Events))
            {
                writes.extend(binding.write(record, release, &mut commit_work)?);
            }
            binding.seen |= stored.is_some();
        }
        if !emitted.is_empty() {
            return Err(error("reward recipient has no active storage lease"));
        }
        let mut begin_replies = Vec::new();
        let mut waiting = Vec::new();
        for (begin, reply, waited) in begin_requests {
            let transfer_id = begin.transfer.transfer_id;
            match self.bindings.get(&begin.lease.character_id) {
                // Its frozen record commits with this batch; the store refuses a record
                // write once a handoff is pending, so the begin follows with the next.
                Some(binding)
                    if binding.acquired.lease == begin.lease
                        && binding.transit == Transit::Frozen(transfer_id)
                        && writes
                            .iter()
                            .any(|write| write.lease.character_id == begin.lease.character_id) =>
                {
                    waiting.push(Queued::Begin {
                        begin,
                        reply,
                        waited,
                    });
                }
                Some(binding)
                    if binding.acquired.lease == begin.lease
                        && binding.transit == Transit::Frozen(transfer_id) =>
                {
                    transfers.begins.push(*begin);
                    begin_replies.push(reply);
                }
                Some(binding) if binding.transit == Transit::Departing(transfer_id) => {
                    let _ = reply.send(Ok(Ok(())));
                }
                // The live host froze the player after this batch was captured: the
                // freeze commits with a later batch, which the begin waits for.
                Some(binding)
                    if binding.acquired.lease == begin.lease
                        && binding.transit == Transit::Resident
                        && waited < BEGIN_WAIT_TICKS =>
                {
                    waiting.push(Queued::Begin {
                        begin,
                        reply,
                        waited: waited + 1,
                    });
                }
                _ => {
                    let _ = reply.send(Ok(Err(StoreError::InvalidHandoff(
                        "the character is not frozen in this zone's committed tick",
                    ))));
                }
            }
        }
        self.last_image = batch.checkpoint;
        let started = std::time::Instant::now();
        // Under `wal` a snapshot waits for a batch that ends on its tick's checkpoint: the
        // log's next segment starts right after the snapshot's batch, so the snapshot must
        // hold exactly the inputs that batch carried (see `wal::Frame::clean`).
        let due = self
            .last_image
            .current_tick
            .saturating_sub(self.last_attempt_tick)
            >= self.checkpoint_interval
            && (self.crash_loss != CrashLoss::Wal
                || wal::ends_on_tick(&batch.journal, self.last_image.current_tick));
        let position = self.position;
        let cancelled = if due {
            self.snapshot(writes, &transfers, &mut commit_work, false)
                .map_err(CheckpointFailure::into_error)?
        } else {
            self.commit_writes(writes, &transfers, None)?
        };
        if self.wal.is_some() {
            if self.position != position {
                // The snapshot holds this batch: the next segment starts after it.
                if let Some(wal) = &mut self.wal {
                    wal.rotate(&self.fence, self.position)?;
                }
            } else if self.crash_loss == CrashLoss::Wal {
                // After the batch's cold steps, so the frame names the revisions they left
                // (`zone-wal-frame` in .performance/contract.json).
                let frame = wal::encode_frame(
                    &self.fence,
                    self.position,
                    &batch.journal,
                    &self.last_image,
                    self.wal_characters()?,
                    &mut wal::WalWork::default(),
                )?;
                if let Some(wal) = &mut self.wal {
                    wal.append(frame)?;
                }
            } else {
                // `selective`, after the batch's cold steps for the same reason.
                self.log_outcomes(&mut wal::SelectiveWork::default())?;
            }
        }
        if let Some(recorder) = &mut self.replay {
            // Diagnostics only (#1583): in memory, never stored, never a failure of the zone
            // (`zone-replay-recording` in .performance/contract.json).
            recorder.record(
                &batch.journal,
                &self.last_image,
                &mut RecorderWork::default(),
            );
        }
        if let Some(ops) = &self.ops {
            ops.committed(
                batch.snapshot.tick,
                self.position,
                self.journal.retained(),
                started.elapsed(),
                &mut self.ops_work,
            );
        }
        self.ensure_authority()?;
        for begin in &transfers.begins {
            if let Some(binding) = self.bindings.get_mut(&begin.lease.character_id) {
                binding.transit = Transit::Departing(begin.transfer.transfer_id);
            }
        }
        for reply in begin_replies {
            let _ = reply.send(Ok(Ok(())));
        }
        self.queued.extend(waiting);
        for (index, reply) in cancel_replies.into_iter().enumerate() {
            let _ = reply.send(Ok(Ok(cancelled.get(index).copied().unwrap_or(false))));
        }
        self.reward_lives = zone.creature_lives().collect();
        self.reward_floors = zone.incident_floors(&self.content);
        self.receipt_limit = zone.rewards.as_ref().map(|history| history.max_known_ids);
        self.ensure_authority()
    }

    /// Commits `writes` (sorted by character) and `transfers` with an optional snapshot
    /// reference in one fenced transaction, then brings the bindings up to the store.
    fn commit_writes(
        &mut self,
        writes: Vec<CharacterWrite>,
        transfers: &TickTransfers,
        snapshot: Option<&super::checkpoints::VerifiedCheckpoint>,
    ) -> Result<Vec<bool>, PersistenceError> {
        let cancelled = self
            .journal
            .commit_cold(self.position, &writes, transfers, snapshot)
            .map_err(error)?;
        if let Some(verified) = snapshot {
            self.position = verified.reference().position;
            self.snapshot_tick = verified.reference().tick;
        }
        for write in writes {
            if write.release {
                self.bindings.remove(&write.lease.character_id);
            } else if let Some(binding) = self.bindings.get_mut(&write.lease.character_id) {
                binding.acquired.revision = write
                    .expected_revision
                    .checked_add(1)
                    .ok_or_else(|| error("character revision exhausted"))?;
                binding.acquired.record = Some(write.record);
                binding.unpersisted.clear();
                // The store's record is now the one the log's next entry follows.
                binding.logged = None;
                binding.logged_grants = 0;
            }
        }
        Ok(cancelled)
    }

    /// A snapshot of the zone's last batch (ADR 0023): the immutable checkpoint object is
    /// uploaded first, then its reference commits with `writes` (the batch's cold steps),
    /// `transfers` and the write of every in-zone character whose record or grants the
    /// store lacks, in one fenced transaction. The reference names each in-zone
    /// character's revision after it, which recovery reconciles against. When the object
    /// store is unavailable a `required` snapshot (suspension, a stop) fails and commits
    /// nothing; otherwise the batch's own steps still commit and the snapshot waits for the
    /// next interval. The operator metrics record either outcome.
    fn snapshot(
        &mut self,
        writes: Vec<CharacterWrite>,
        transfers: &TickTransfers,
        work: &mut CommitWork,
        required: bool,
    ) -> Result<Vec<bool>, CheckpointFailure> {
        self.ensure_authority().map_err(CheckpointFailure::Fatal)?;
        self.last_attempt_tick = self.last_image.current_tick;
        let written: BTreeMap<CharacterId, bool> = writes
            .iter()
            .map(|write| (write.lease.character_id.clone(), write.release))
            .collect();
        let mut snapshot_writes = Vec::new();
        let mut characters = BTreeMap::new();
        for (id, binding) in &self.bindings {
            if !binding.in_zone() {
                continue;
            }
            let revision = match written.get(id) {
                Some(true) => continue,
                Some(false) => binding.acquired.revision + 1,
                None => match binding.latest.as_ref() {
                    Some(record) => match binding
                        .write(record, false, work)
                        .map_err(CheckpointFailure::Fatal)?
                    {
                        Some(write) => {
                            snapshot_writes.push(write);
                            binding.acquired.revision + 1
                        }
                        None => binding.acquired.revision,
                    },
                    None => binding.acquired.revision,
                },
            };
            characters.insert(id.as_str().to_owned(), revision);
        }
        let started = std::time::Instant::now();
        let published = self.publish_snapshot(characters);
        let uploaded = started.elapsed();
        let verified = match published {
            Ok(verified) => Some(verified),
            Err(CheckpointFailure::Unavailable(cause)) => {
                if let Some(ops) = &self.ops {
                    ops.checkpoint_unavailable(&cause);
                }
                if required {
                    return Err(CheckpointFailure::Unavailable(cause));
                }
                None
            }
            Err(CheckpointFailure::Fatal(cause)) => {
                if let Some(ops) = &self.ops {
                    ops.fenced(&cause.to_string());
                }
                return Err(CheckpointFailure::Fatal(cause));
            }
        };
        let mut all = writes;
        if verified.is_some() {
            all.extend(snapshot_writes);
            all.sort_by(|left, right| left.lease.character_id.cmp(&right.lease.character_id));
        }
        let cancelled = self
            .commit_writes(all, transfers, verified.as_ref())
            .map_err(CheckpointFailure::Fatal)?;
        if verified.is_some()
            && let Some(ops) = &self.ops
        {
            ops.checkpointed(self.snapshot_tick, self.journal.retained());
            ops.snapshot_took(uploaded, started.elapsed().saturating_sub(uploaded));
        }
        self.ensure_authority().map_err(CheckpointFailure::Fatal)?;
        Ok(cancelled)
    }

    /// Prepares and uploads the checkpoint object of the last batch at the stream's next
    /// position, with the in-zone characters' revisions in its reference.
    fn publish_snapshot(
        &mut self,
        characters: BTreeMap<String, u64>,
    ) -> Result<super::checkpoints::VerifiedCheckpoint, CheckpointFailure> {
        let position = self
            .position
            .checked_add(1)
            .ok_or_else(|| CheckpointFailure::Fatal(error("journal positions exhausted")))?;
        let prepared = self
            .objects
            .prepare(
                &self.fence,
                position,
                self.content.revision(),
                mmorpg_protocol::PROTOCOL_ID,
                &self.last_image,
            )
            .map_err(checkpoint_error)?
            .with_characters(characters);
        let verified = object_io(
            &self.runtime,
            &self.cancelled,
            self.objects.upload(&prepared),
        )
        .map_err(checkpoint_error)?;
        self.ensure_authority().map_err(CheckpointFailure::Fatal)?;
        Ok(verified)
    }
    /// Operator reads (#1358): bounded answers, never a mutation.
    fn operator_query(&mut self, query: OperatorQuery) -> Result<serde_json::Value, StoreError> {
        match query {
            OperatorQuery::Binding(id) => Ok(match self.bindings.get(&id) {
                Some(binding) => serde_json::json!({
                    "player": binding.player,
                    "claimed": binding.seen,
                    "transit": match binding.transit {
                        Transit::Resident => serde_json::Value::Null,
                        Transit::Frozen(transfer) => serde_json::json!({"phase": "frozen", "transfer": transfer.get()}),
                        Transit::Departing(transfer) => serde_json::json!({"phase": "departing", "transfer": transfer.get()}),
                        Transit::Returning(transfer) => serde_json::json!({"phase": "returning", "transfer": transfer.get()}),
                    },
                }),
                None if self.arrivals.contains_key(&id) => {
                    serde_json::json!({"arrival": "accepted here, waiting for its claim"})
                }
                None => serde_json::Value::Null,
            }),
            OperatorQuery::Character(id) => Ok(self
                .journal
                .inspect_character(&id)?
                .unwrap_or(serde_json::Value::Null)),
            OperatorQuery::Audit(limit) => self.journal.operations(limit.clamp(1, 200)),
            OperatorQuery::Ledger => self.journal.ledger(self.receipt_limit),
        }
    }
    /// The zone's replay through its last whole tick, as the worker holds it in memory
    /// (ADR 0023: the database keeps no journal): the diagnostics record of accepted inputs
    /// under `MMORPG_DIAGNOSTICS_REPLAY=1` (#1583), otherwise the last batch's baseline alone,
    /// which carries no replayable inputs, with why. Read-only, no storage I/O.
    fn replay_journal(&mut self) -> Result<HeldReplay, PersistenceError> {
        self.ensure_authority()?;
        let recorder = self.replay.as_ref();
        Ok(HeldReplay {
            journal: recorder
                .and_then(ReplayRecorder::journal)
                .unwrap_or(&self.last_image.replay)
                .clone(),
            gap: recorder.map_or_else(
                || Some("the host records inputs only with MMORPG_DIAGNOSTICS_REPLAY=1".into()),
                ReplayRecorder::gap,
            ),
        })
    }

    fn cold_restore(&mut self) -> Result<RecoveryImage, PersistenceError> {
        self.ensure_authority()?;
        if self.holds_characters() {
            return Err(error("cold restore requires released character leases"));
        }
        let reference = self.journal.checkpoint_reference().map_err(error)?;
        let image = object_io(
            &self.runtime,
            &self.cancelled,
            self.objects.load(
                &self.fence,
                &reference,
                self.content.revision(),
                mmorpg_protocol::PROTOCOL_ID,
            ),
        )
        .map_err(error)?;
        let (position, image) = self
            .journal
            .recover_suffix(&reference, image)
            .map_err(error)?;
        if position != self.position || image != self.last_image {
            return Err(error(
                "cold recovery differs from the committed suspension boundary",
            ));
        }
        self.ensure_authority()?;
        Ok(image)
    }

    /// A snapshot outside a batch (suspension, a lifecycle capture, a graceful stop): the
    /// last batch's checkpoint with every in-zone character's record and grants. Nothing is
    /// written when the store already holds exactly that.
    fn checkpoint(&mut self) -> Result<(), CheckpointFailure> {
        self.ensure_authority().map_err(CheckpointFailure::Fatal)?;
        let current = self.snapshot_tick == self.last_image.current_tick
            && self.bindings.values().all(|binding| {
                !binding.in_zone()
                    || (binding.unpersisted.is_empty() && binding.acquired.record == binding.latest)
            });
        if current {
            return Ok(());
        }
        self.snapshot(
            Vec::new(),
            &TickTransfers::default(),
            &mut CommitWork::default(),
            true,
        )?;
        self.rotate_wal().map_err(CheckpointFailure::Fatal)
    }
    /// Starts the WAL segment that follows the snapshot just committed.
    fn rotate_wal(&mut self) -> Result<(), PersistenceError> {
        match &mut self.wal {
            Some(wal) => wal.rotate(&self.fence, self.position),
            None => Ok(()),
        }
    }
    /// What a WAL frame records of every in-zone character after a batch: the store
    /// revision its binding holds and the reward grants no write carried yet.
    fn wal_characters(&self) -> Result<BTreeMap<String, WalCharacter>, PersistenceError> {
        self.bindings
            .iter()
            .filter(|(_, binding)| binding.in_zone())
            .map(|(id, binding)| {
                Ok((
                    id.as_str().to_owned(),
                    WalCharacter {
                        revision: binding.acquired.revision,
                        grants: binding.encoded_grants()?,
                        player: None,
                    },
                ))
            })
            .collect()
    }
    /// `selective` (ADR 0023, #1548): after the batch's cold steps, appends one outcome frame
    /// with the latest record of every in-zone character whose durable progress changed or
    /// that earned a grant since the log or the store last carried it, and, once the
    /// transient interval has come round, of every one whose record changed at all. Each
    /// entry names its session, the store revision it follows and every grant no write
    /// carried. A batch without any appends nothing (`zone-selective-frame` in
    /// .performance/contract.json).
    fn log_outcomes(&mut self, work: &mut wal::SelectiveWork) -> Result<(), PersistenceError> {
        let tick = self.last_image.current_tick;
        let transient_due = tick >= self.next_transient;
        if transient_due {
            self.next_transient = tick.saturating_add(self.transient_ticks);
        }
        let before = *work;
        let mut entries = BTreeMap::new();
        for (id, binding) in &self.bindings {
            let Some(latest) = binding.latest.as_ref().filter(|_| binding.in_zone()) else {
                continue;
            };
            let logged = binding.logged.as_ref().or(binding.acquired.record.as_ref());
            let new_grants = binding.unpersisted.len() > binding.logged_grants;
            if wal::classify(logged, latest, new_grants, transient_due, work).is_none() {
                continue;
            }
            let entry = WalCharacter {
                revision: binding.acquired.revision,
                grants: binding.encoded_grants()?,
                player: Some(binding.player),
            };
            entries.insert(id.as_str().to_owned(), (entry, latest));
        }
        if entries.is_empty() {
            return Ok(());
        }
        let logged: Vec<CharacterId> = entries
            .keys()
            .map(|id| CharacterId::new(id.clone()).map_err(error))
            .collect::<Result<_, _>>()?;
        let frame = wal::encode_outcomes(&self.fence, self.position, tick, entries, work)?;
        if let Some(wal) = &mut self.wal {
            wal.append(frame)?;
        }
        for id in logged {
            if let Some(binding) = self.bindings.get_mut(&id) {
                binding.logged = binding.latest.clone();
                binding.logged_grants = binding.unpersisted.len();
            }
        }
        if let Some(ops) = &self.ops {
            ops.wal_logged(
                work.important_logged - before.important_logged,
                work.transient_logged - before.transient_logged,
            );
        }
        Ok(())
    }
    /// A new zone's first checkpoint, at position 0; the operator metrics (#1358) record
    /// the outcome.
    fn bootstrap_checkpoint(&mut self) -> Result<(), CheckpointFailure> {
        let result = self.publish_bootstrap();
        if let Some(ops) = &self.ops {
            match &result {
                Ok(()) => ops.checkpointed(self.last_image.current_tick, self.journal.retained()),
                Err(CheckpointFailure::Unavailable(cause)) => ops.checkpoint_unavailable(cause),
                Err(CheckpointFailure::Fatal(cause)) => ops.fenced(&cause.to_string()),
            }
        }
        result
    }
    fn publish_bootstrap(&mut self) -> Result<(), CheckpointFailure> {
        self.ensure_authority().map_err(CheckpointFailure::Fatal)?;
        self.last_attempt_tick = self.last_image.current_tick;
        self.snapshot_tick = self.last_image.current_tick;
        let prepared = self
            .objects
            .prepare(
                &self.fence,
                self.position,
                self.content.revision(),
                mmorpg_protocol::PROTOCOL_ID,
                &self.last_image,
            )
            .map_err(checkpoint_error)?;
        let verified = object_io(
            &self.runtime,
            &self.cancelled,
            self.objects.upload(&prepared),
        )
        .map_err(checkpoint_error)?;
        self.ensure_authority().map_err(CheckpointFailure::Fatal)?;
        self.journal
            .publish_checkpoint(&verified)
            .map_err(|cause| CheckpointFailure::Fatal(error(cause)))?;
        self.journal
            .prune()
            .map_err(|cause| CheckpointFailure::Fatal(error(cause)))?;
        self.ensure_authority().map_err(CheckpointFailure::Fatal)
    }
}
enum CheckpointFailure {
    Unavailable(String),
    Fatal(PersistenceError),
}
impl CheckpointFailure {
    fn into_error(self) -> PersistenceError {
        match self {
            Self::Unavailable(cause) => error(cause),
            Self::Fatal(cause) => cause,
        }
    }
}
fn checkpoint_error(cause: CheckpointError) -> CheckpointFailure {
    match cause {
        CheckpointError::Unavailable(message) => CheckpointFailure::Unavailable(message),
        CheckpointError::Invalid(_) => CheckpointFailure::Fatal(error(cause)),
    }
}
fn error(cause: impl std::fmt::Display) -> PersistenceError {
    PersistenceError::new(cause.to_string())
}
/// A store failure whose outcome is unknown or whose data is bad fences the worker.
fn store_fatal<T>(result: &Result<T, StoreError>) -> bool {
    matches!(result, Err(StoreError::Backend(_) | StoreError::Corrupt(_)))
}

fn run(
    config: HostedPersistenceConfig,
    mut requests: mpsc::Receiver<Request>,
    cancelled: Arc<AtomicBool>,
    cancellations: blocking::Receiver<Cancel>,
    cancellation: blocking::SyncSender<Cancel>,
    ready: Reply<(RecoveryImage, Recovered)>,
) {
    let journal = match &config.durability {
        #[cfg(test)]
        Durability::Replicated { standby_url } => PostgresJournal::connect_replicated(
            &config.primary_url,
            standby_url,
            config.fence.clone(),
            config.database_timeout,
            config.journal_limits,
        ),
        Durability::Production { standby_url } => PostgresJournal::connect_production(
            &config.primary_url,
            standby_url,
            config.fence.clone(),
            config.database_timeout,
            config.journal_limits,
        ),
        Durability::Fenced => PostgresJournal::connect_fenced(
            &config.primary_url,
            config.fence.clone(),
            config.database_timeout,
            config.journal_limits,
        ),
    };
    let mut journal = match journal {
        Ok(journal) => journal,
        Err(cause) => {
            let _ = ready.send(Err(error(cause)));
            return;
        }
    };
    journal.set_cancellation(Arc::clone(&cancelled));
    let tokens = journal.cancellers();
    let canceller = match thread::Builder::new()
        .name("mmorpg-persistence-cancel".into())
        .spawn(move || {
            while let Ok(command) = cancellations.recv() {
                match command {
                    Cancel::Query => {
                        for token in &tokens {
                            let _ = token.cancel();
                        }
                    }
                    Cancel::Stop => break,
                }
            }
        }) {
        Ok(thread) => thread,
        Err(cause) => {
            let _ = ready.send(Err(error(cause)));
            return;
        }
    };
    let result = initialize(config, journal, Arc::clone(&cancelled));
    match result {
        Err(cause) => {
            let _ = ready.send(Err(cause));
        }
        Ok(mut state) => {
            if ready
                .send(Ok((
                    state.last_image.clone(),
                    std::mem::take(&mut state.recovered),
                )))
                .is_ok()
            {
                // A request read past the end of a group of claims, handled next.
                let mut carried = None;
                while !cancelled.load(Ordering::Acquire) {
                    let Some(request) = carried.take().or_else(|| requests.blocking_recv()) else {
                        break;
                    };
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    let fatal = match request {
                        Request::Stop => break,
                        Request::Tick { batch, reply } => {
                            let result = state.tick(batch);
                            let failed = result.is_err();
                            if let (Err(cause), Some(ops)) = (&result, &state.ops) {
                                ops.fenced(&cause.to_string());
                            }
                            let _ = reply.send(result);
                            failed
                        }
                        Request::Operator { query, reply } => {
                            let _ = reply.send(state.operator_query(query).map_err(error));
                            false
                        }
                        Request::Audit { entry, reply } => {
                            let result = state
                                .ensure_authority()
                                .map_err(|cause| StoreError::Backend(cause.to_string()))
                                .and_then(|()| state.journal.record_operation(&entry));
                            // The audit is not gameplay: a refused or failed record stops the
                            // intervention, never the zone. A stale writer fails its next tick.
                            let _ = reply.send(result.map_err(error));
                            false
                        }
                        Request::FinishAudit {
                            operation,
                            outcome,
                            reply,
                        } => {
                            let result = state.journal.finish_operation(&operation, &outcome);
                            // As for the record: the intervention's outcome is not gameplay.
                            let _ = reply.send(result.map_err(error));
                            false
                        }
                        Request::Claim { id, player, reply } => {
                            // Claims already queued behind this one share its commit (#1449).
                            let mut claims = vec![(id, player)];
                            let mut replies = vec![reply];
                            while claims.len() < MAX_CLAIM_GROUP {
                                match requests.try_recv() {
                                    Ok(Request::Claim { id, player, reply }) => {
                                        claims.push((id, player));
                                        replies.push(reply);
                                    }
                                    Ok(other) => {
                                        carried = Some(other);
                                        break;
                                    }
                                    Err(_) => break,
                                }
                            }
                            let mut failed = false;
                            for (result, reply) in state.claims(claims).into_iter().zip(replies) {
                                failed |= store_fatal(&result);
                                let _ = reply.send(Ok(result));
                            }
                            failed
                        }
                        Request::SessionLease { player, reply } => {
                            let lease = state
                                .bindings
                                .values()
                                .find(|binding| {
                                    binding.player == player && binding.transit == Transit::Resident
                                })
                                .map(|binding| binding.acquired.lease.clone());
                            let _ = reply.send(Ok(lease));
                            false
                        }
                        Request::AdmissionState {
                            player,
                            character,
                            reply,
                        } => {
                            let result = state
                                .bindings
                                .get(&character)
                                .filter(|binding| binding.player == player)
                                .map(|binding| binding.seen)
                                .ok_or_else(|| {
                                    error("character admission no longer owns its lease")
                                });
                            let _ = reply.send(result);
                            false
                        }
                        Request::ReleasedState { player, reply } => {
                            let _ = reply.send(Ok(!state
                                .bindings
                                .values()
                                .any(|binding| binding.player == player)));
                            false
                        }
                        Request::PendingCharacter { player, reply } => {
                            let id = state
                                .bindings
                                .iter()
                                .find(|(_, binding)| binding.player == player && !binding.seen)
                                .map(|(id, _)| id.clone());
                            let _ = reply.send(Ok(id));
                            false
                        }
                        Request::CancelPending { player, reply } => {
                            let result = state.cancel_pending(player);
                            let failed = matches!(
                                &result,
                                Err(StoreError::Backend(_) | StoreError::Corrupt(_))
                            );
                            let _ = reply.send(result.map_err(error));
                            failed
                        }
                        Request::CanSuspend { reply } => {
                            let _ = reply
                                .send(state.ensure_authority().map(|()| !state.holds_characters()));
                            false
                        }
                        Request::BeginHandoff { begin, reply } => {
                            state.begin_handoff(begin, reply);
                            false
                        }
                        Request::CancelHandoff {
                            id,
                            transfer_id,
                            reply,
                        } => {
                            let (fatal, reply) = match state.cancel_handoff(id.clone(), transfer_id)
                            {
                                None => {
                                    state.queued.push(Queued::Cancel {
                                        id,
                                        transfer_id,
                                        reply,
                                    });
                                    (false, None)
                                }
                                Some(result) => (store_fatal(&result), Some((reply, result))),
                            };
                            if let Some((reply, result)) = reply {
                                let _ = reply.send(Ok(result));
                            }
                            fatal
                        }
                        Request::CompleteHandoff {
                            id,
                            transfer_id,
                            reply,
                        } => {
                            let result = state.complete_handoff(id, transfer_id);
                            let fatal = store_fatal(&result);
                            let _ = reply.send(Ok(result));
                            fatal
                        }
                        Request::PendingHandoff { id, reply } => {
                            let result = state.pending_handoff(&id);
                            let fatal = store_fatal(&result);
                            let _ = reply.send(Ok(result));
                            fatal
                        }
                        Request::RetireHandoff {
                            id,
                            transfer_id,
                            reply,
                        } => {
                            state.retire_handoff(&id, transfer_id);
                            let _ = reply.send(Ok(Ok(())));
                            false
                        }
                        Request::ReleaseArrival { id, reply } => {
                            let result = state.release_arrival(&id);
                            let fatal = store_fatal(&result);
                            let _ = reply.send(Ok(result));
                            fatal
                        }
                        Request::ReturnArrival { id, player, reply } => {
                            let result = state.return_arrival(&id, player);
                            let fatal = store_fatal(&result);
                            let _ = reply.send(Ok(result));
                            fatal
                        }
                        Request::ColdRestore { reply } => {
                            let _ = reply.send(state.cold_restore());
                            false
                        }
                        Request::ReplayJournal { reply } => {
                            let _ = reply.send(state.replay_journal());
                            false
                        }
                        Request::Suspend { image, reply } => {
                            if state.holds_characters() || !image.sessions.sessions.is_empty() {
                                let _ = reply.send(Err(error(
                                    "character claims or sessions still prevent suspension",
                                )));
                                false
                            } else if image != state.last_image {
                                let _ = reply.send(Err(error(
                                    "suspension boundary differs from committed storage",
                                )));
                                true
                            } else {
                                let result = state.checkpoint();
                                let failed = matches!(&result, Err(CheckpointFailure::Fatal(_)));
                                let _ = reply.send(result.map_err(|cause| match cause {
                                    CheckpointFailure::Unavailable(_) => error(
                                        "checkpoint object store unavailable; frozen zone retained",
                                    ),
                                    CheckpointFailure::Fatal(cause) => cause,
                                }));
                                failed
                            }
                        }
                        Request::Checkpoint { reply } => {
                            let result = state.checkpoint();
                            let failed = matches!(&result, Err(CheckpointFailure::Fatal(_)));
                            let _ = reply.send(result.map_err(|cause| match cause {
                                CheckpointFailure::Unavailable(_) => error(
                                    "checkpoint object store unavailable; the last snapshot stands",
                                ),
                                CheckpointFailure::Fatal(cause) => cause,
                            }));
                            failed
                        }
                    };
                    if fatal {
                        break;
                    }
                }
            }
            // State (including synchronous PostgreSQL runtimes) dies here on
            // this storage thread, never on an async executor or request future.
        }
    }
    cancelled.store(true, Ordering::Release);
    let _ = cancellation.send(Cancel::Stop);
    let _ = canceller.join();
}

fn initialize(
    config: HostedPersistenceConfig,
    mut journal: PostgresJournal,
    cancelled: Arc<AtomicBool>,
) -> Result<State, PersistenceError> {
    let objects = match config.objects {
        CheckpointStore::S3(s3) => CheckpointObjects::s3(s3, config.checkpoint_limits),
        CheckpointStore::Directory(path) => {
            CheckpointObjects::directory(&path, config.checkpoint_limits)
        }
        #[cfg(test)]
        CheckpointStore::Memory(store) => CheckpointObjects::new(store, config.checkpoint_limits),
    }
    .map_err(error)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(error)?;
    let genesis = match config.startup {
        Startup::Bootstrap(image) => Some(image),
        Startup::Recover => None,
        Startup::Resume(image) => (!journal.initialized().map_err(error)?).then_some(image),
    };
    let (position, image, reference) = match genesis {
        Some(image) => {
            journal.ensure_uninitialized().map_err(error)?;
            (0, image, None)
        }
        None => {
            let reference = journal.checkpoint_reference().map_err(error)?;
            let image = object_io(
                &runtime,
                &cancelled,
                objects.load(
                    &config.fence,
                    &reference,
                    config.content.revision(),
                    mmorpg_protocol::PROTOCOL_ID,
                ),
            )
            .map_err(error)?;
            // A world written before ADR 0023 may still hold a journal suffix after its
            // checkpoint: it is replayed once, and the first snapshot removes it.
            let (position, image) = journal.recover_suffix(&reference, image).map_err(error)?;
            (position, image, Some(reference))
        }
    };
    let bootstrap = reference.is_none();
    if cancelled.load(Ordering::Acquire) {
        return Err(error("persistence startup cancelled"));
    }
    // The shared replay interpreter, not storage, validates the authoritative
    // continuation before this image can be handed to a serving host.
    let (zone_id, zone_content, handoffs) = (
        config.fence.lease.zone_id,
        Arc::clone(&config.content),
        config.handoffs,
    );
    let adapter = move || -> Result<ZoneGameServerAdapter, PersistenceError> {
        let mut adapter = ZoneGameServerAdapter::with_content(zone_id, Arc::clone(&zone_content))
            .map_err(error)?;
        if handoffs {
            // Replays waystone departures and depths thresholds as the live zone, which a
            // handoff host serves, ran them.
            adapter.attach_handoffs(crate::HandoffChannel::default());
            adapter.attach_instances(crate::instance::InstanceChannel::default());
        }
        Ok(adapter)
    };
    // The local log that follows the snapshot. `wal`: replayed after it, to its last whole
    // tick. `selective`: each character's latest outcome, applied below once the snapshot is
    // restored. A log that is absent, refused or does not replay leaves the snapshot alone.
    let mut wal_facts = None;
    let mut outcomes = None;
    let mut image = image;
    let mut restored = None;
    if let (Some(settings), Some(reference)) = (&config.wal, &reference) {
        let kind = match config.crash_loss {
            CrashLoss::Wal => wal::FrameKind::Inputs,
            _ => wal::FrameKind::Outcomes,
        };
        let found = if position == reference.position {
            wal::find(settings, &config.fence, position, kind)?
        } else {
            wal::Found::Refused("a legacy journal suffix follows the snapshot".into())
        };
        let note = |event: &str, detail: String| {
            if let Some(ops) = &config.ops {
                eprintln!(
                    "ops event={event} zone={} epoch={} snapshot_tick={} {detail}",
                    ops.zone(),
                    ops.epoch(),
                    reference.tick
                );
            }
        };
        match found {
            wal::Found::Absent => note("wal-absent", String::new()),
            wal::Found::Refused(reason) => note("wal-refused", format!("reason={reason:?}")),
            wal::Found::Frames {
                path,
                frames,
                truncated,
            } if kind == wal::FrameKind::Outcomes => match wal::outcomes(frames) {
                Ok(read) => {
                    note(
                        "wal-read",
                        format!(
                            "tick={} frames={} characters={} truncated_bytes={truncated}",
                            read.tick.unwrap_or(reference.tick),
                            read.frames,
                            read.latest.len()
                        ),
                    );
                    outcomes = Some(read);
                }
                Err(cause) => {
                    wal::set_aside(&path);
                    note("wal-refused", format!("reason={:?}", cause.to_string()));
                }
            },
            wal::Found::Frames {
                path,
                frames,
                truncated,
            } => {
                let read = frames.len();
                let replayed = wal::apply(image.clone(), frames).and_then(|applied| {
                    let runtime =
                        MatchRuntime::restore_from_recovery(adapter()?, applied.image.clone())
                            .map_err(error)?;
                    Ok((applied, runtime))
                });
                match replayed {
                    Ok((applied, mut runtime)) if applied.frames > 0 => {
                        note(
                            "wal-replayed",
                            format!(
                                "tick={} frames={}/{read} truncated_bytes={truncated}",
                                applied.image.current_tick, applied.frames
                            ),
                        );
                        // One baseline at the replayed tick: what the host restores and the
                        // startup snapshot below holds.
                        image = runtime.checkpoint_replay().map_err(error)?;
                        restored = Some(runtime);
                        wal_facts = applied.characters;
                    }
                    Ok(_) => note(
                        "wal-replayed",
                        format!(
                            "tick={} frames=0/{read} truncated_bytes={truncated}",
                            reference.tick
                        ),
                    ),
                    Err(cause) => {
                        wal::set_aside(&path);
                        note("wal-refused", format!("reason={:?}", cause.to_string()));
                    }
                }
            }
        }
    }
    let restored = match restored {
        Some(restored) => restored,
        None => MatchRuntime::restore_from_recovery(adapter()?, image.clone()).map_err(error)?,
    };
    let snapshot = restored.snapshot().map_err(error)?;
    let (zone, records) =
        ZoneGameServerAdapter::decode_stored_zone(&snapshot.payload, Arc::clone(&config.content))
            .map_err(error)?;
    if zone.reward_history().is_none() {
        return Err(error(
            "replicated persistence requires canonical reward tracking",
        ));
    }
    let tick = image.current_tick;
    let mut state = State {
        journal,
        objects,
        runtime,
        fence: config.fence,
        content: config.content,
        match_id: config.match_id,
        position,
        reward_lives: zone.creature_lives().collect(),
        reward_floors: zone.incident_floors(),
        receipt_limit: zone.reward_history().map(|history| history.max_known_ids),
        last_image: image,
        checkpoint_interval: config.checkpoint_interval_ticks,
        last_attempt_tick: tick,
        snapshot_tick: reference.as_ref().map_or(tick, |reference| reference.tick),
        crash_loss: config.crash_loss,
        wal: None,
        replay: config
            .replay_recording
            .then(|| ReplayRecorder::new(RECORDER_BYTES)),
        transient_ticks: config
            .wal
            .as_ref()
            .map_or(u64::MAX, |wal| wal.transient_ticks.max(1)),
        next_transient: 0,
        leaving: BTreeMap::new(),
        carried_freezes: BTreeMap::new(),
        recovered: Recovered::default(),
        bindings: BTreeMap::new(),
        arrivals: BTreeMap::new(),
        queued: Vec::new(),
        authority: config.authority,
        ops: config.ops,
        ops_work: Default::default(),
        cancelled,
    };
    if bootstrap && !records.is_empty() {
        return Err(error(
            "bootstrap requires a world without durable character bindings",
        ));
    }
    if let Some(reference) = &reference {
        let mut live: Vec<StoredCharacter> = records
            .into_iter()
            .filter(|stored| !stored.parked)
            .collect();
        // `selective`: the log's outcomes reach the store first. The sessions they continue
        // are readmitted from them through recorded host inputs, which apply at once, and the
        // image is rebased on the result: what the host restores and the startup snapshot
        // below holds.
        let mut applied = BTreeMap::new();
        if let Some(outcomes) = outcomes {
            let readmissions;
            (applied, readmissions) = state.apply_outcomes(outcomes, &live)?;
            if !readmissions.is_empty() {
                let mut runtime =
                    MatchRuntime::restore_from_recovery(adapter()?, state.last_image.clone())
                        .map_err(error)?;
                for (player, record, keys) in &readmissions {
                    let input = ZoneGameServerAdapter::readmission_input(record).map_err(error)?;
                    runtime.submit_host_input(*player, &input).map_err(error)?;
                    for key in keys {
                        let input = ZoneGameServerAdapter::readmission_receipt_input(*key)
                            .map_err(error)?;
                        runtime.submit_host_input(*player, &input).map_err(error)?;
                    }
                }
                state.last_image = runtime.checkpoint_replay().map_err(error)?;
                let snapshot = runtime.snapshot().map_err(error)?;
                live = ZoneGameServerAdapter::decode_stored_zone(
                    &snapshot.payload,
                    Arc::clone(&state.content),
                )
                .map_err(error)?
                .1
                .into_iter()
                .filter(|stored| !stored.parked)
                .collect();
            }
        }
        state.reconcile(live, &reference.characters, wal_facts.as_ref(), &applied)?;
    }
    if bootstrap {
        state.bootstrap_checkpoint().map_err(|cause| match cause {
            CheckpointFailure::Unavailable(_) => {
                error("cannot bootstrap without a verified durable checkpoint")
            }
            CheckpointFailure::Fatal(cause) => cause,
        })?;
    } else if config.wal.is_some() {
        // A writer with a local log snapshots before it serves: the snapshot holds what the
        // log replayed (`wal`) or refreshed (`selective`) and moves the stream past the
        // segment the previous writer left, so no later recovery reads that segment (nor
        // one of any writer before it).
        state
            .snapshot(
                Vec::new(),
                &TickTransfers::default(),
                &mut CommitWork::default(),
                true,
            )
            .map_err(|cause| match cause {
                CheckpointFailure::Unavailable(cause) => error(format!(
                    "a {} writer cannot start without a fresh snapshot: {cause}",
                    state.crash_loss.name()
                )),
                CheckpointFailure::Fatal(cause) => cause,
            })?;
    }
    if let Some(settings) = &config.wal {
        state.wal = Some(WalWriter::open(
            settings,
            &state.fence,
            state.position,
            config.database_timeout,
            state.ops.clone(),
        )?);
    }
    // A recovered writer's next snapshot is due an interval after the last one published,
    // not after the tick it recovered at (a legacy journal suffix replayed above stays
    // retained until then).
    if !bootstrap && let Ok(reference) = state.journal.checkpoint_reference() {
        state.last_attempt_tick = reference.tick;
    }
    if let Some(ops) = &state.ops {
        let limits = state.journal.limits();
        ops.set_limits(
            limits.max_retained_bytes,
            limits.max_retained_batches,
            limits.max_replay_ticks,
        );
        let checkpoint = state
            .journal
            .checkpoint_reference()
            .map_or(tick, |reference| reference.tick);
        ops.recovered(tick, checkpoint);
        eprintln!(
            "ops event=zone-recovered zone={} epoch={} tick={tick} checkpoint_tick={checkpoint} bootstrap={bootstrap}",
            ops.zone(),
            ops.epoch()
        );
    }
    state.ensure_authority()?;
    Ok(state)
}

fn object_io<T>(
    runtime: &tokio::runtime::Runtime,
    cancelled: &AtomicBool,
    operation: impl std::future::Future<Output = Result<T, CheckpointError>>,
) -> Result<T, CheckpointError> {
    runtime.block_on(async {
        tokio::select! {
            biased;
            _ = async {
                while !cancelled.load(Ordering::Acquire) { tokio::time::sleep(Duration::from_millis(10)).await; }
            } => Err(CheckpointError::Invalid("checkpoint I/O cancelled; outcome unresolved".into())),
            result = operation => result,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::postgres::{
        install_writer, migrate, record_retirement, within_receipt_bound,
    };
    use super::*;
    use mmorpg_control_plane::{HostId, ZoneLease};
    use mmorpg_core::{ClassChoice, PlayerClass, Sex, ZoneId, ZoneSimulation};
    use mmorpg_greyhaven::greyhaven_vale;

    /// A character over the zone's receipt bound is refused alone; a store that failed or
    /// holds bad data still stops the worker.
    #[test]
    fn a_character_over_the_receipt_bound_does_not_stop_the_zone() {
        assert!(within_receipt_bound(4, 4).is_ok());
        let over = within_receipt_bound(5, 4);
        assert!(over.is_err());
        assert!(!store_fatal(&over));
        for fatal in [
            StoreError::Backend("connection lost".into()),
            StoreError::Corrupt("bad entry".into()),
        ] {
            assert!(store_fatal(&Err::<(), _>(fatal)));
        }
    }

    #[tokio::test]
    async fn hosted_worker_snapshots_characters_and_recovers_from_s3() {
        hosted_worker_round_trip(1, false).await;
    }

    /// One batch spans 40 ticks (game-server ADR 0016, #1449), in which the character's
    /// session ends: its grace expires mid-batch, so only the durable outbox still holds its
    /// record. The batch releases it with that record and its creation grant, and recovery
    /// lands on the batch's last tick.
    #[tokio::test]
    async fn hosted_worker_commits_a_multi_tick_batch_with_an_ended_session() {
        hosted_worker_round_trip(40, true).await;
    }

    async fn hosted_worker_round_trip(ticks: u32, end_session: bool) {
        let (Ok(primary), Ok(standby), Ok(endpoint), Ok(bucket)) = (
            std::env::var("MMORPG_CHARACTERS_POSTGRES_URL"),
            std::env::var("MMORPG_POSTGRES_STANDBY_URL"),
            std::env::var("MMORPG_CHECKPOINT_S3_ENDPOINT"),
            std::env::var("MMORPG_CHECKPOINT_S3_BUCKET"),
        ) else {
            return;
        };
        let setup_url = primary.clone();
        let fence = tokio::task::spawn_blocking(move || {
            let mut client = mmorpg_postgres::connect(&setup_url).unwrap();
            migrate(&mut client).unwrap();
            client
                .execute("SELECT pg_advisory_lock($1)", &[&0x4d4d_5a4a_5445_5354_i64])
                .unwrap();
            let zone: i64 = client
                .query_one(
                    "SELECT coalesce(max(zone_id),1000)+1 FROM mmorpg_persistence.streams",
                    &[],
                )
                .unwrap()
                .get(0);
            install_writer(
                &mut client,
                ZoneLease {
                    zone_id: ZoneId::new(zone.try_into().unwrap()),
                    host_id: HostId::new("hosted-test").unwrap(),
                    epoch: 1,
                    expires_at_tick: 1000,
                },
                0,
            )
            .unwrap()
        })
        .await
        .unwrap();
        let content = greyhaven_vale::content();
        let adapter = || {
            let mut adapter =
                ZoneGameServerAdapter::with_content(fence.lease.zone_id, Arc::clone(&content))
                    .unwrap();
            adapter.zone_mut().enable_reward_tracking(256, 64).unwrap();
            adapter
        };
        let mut genesis = MatchRuntime::new_with_replay_capture(adapter(), 30);
        let initial = genesis.checkpoint_replay().unwrap();
        let make_config = |fence: StreamFence, startup| {
            let authority = Arc::new(
                mmorpg_control_plane::LocalZonePermit::from_confirmed_lease(
                    fence.lease.clone(),
                    std::time::Instant::now(),
                    Duration::from_secs(60),
                )
                .unwrap(),
            );
            HostedPersistenceConfig {
                primary_url: primary.clone(),
                durability: Durability::Replicated {
                    standby_url: standby.clone(),
                },
                database_timeout: Duration::from_secs(5),
                fence,
                journal_limits: JournalLimits {
                    max_batch_bytes: 1024 * 1024,
                    max_retained_bytes: 4 * 1024 * 1024,
                    max_retained_batches: 100,
                    max_replay_ticks: 100,
                },
                objects: CheckpointStore::S3(S3Config {
                    endpoint: endpoint.clone(),
                    bucket: bucket.clone(),
                    region: "us-east-1".into(),
                    allow_http: true,
                }),
                checkpoint_limits: CheckpointLimits {
                    max_compressed_bytes: 1024 * 1024,
                    max_decoded_bytes: 4 * 1024 * 1024,
                    timeout: Duration::from_secs(5),
                },
                checkpoint_interval_ticks: 50,
                content: Arc::clone(&content),
                match_id: MatchId::new("hosted-test").unwrap(),
                startup,
                authority: Some(authority),
                handoffs: false,
                ops: None,
                crash_loss: CrashLoss::Snapshot,
                wal: None,
                replay_recording: false,
            }
        };
        let (storage, ready, worker) = HostedPersistence::start(make_config(
            fence.clone(),
            Startup::Bootstrap(initial.clone()),
        ))
        .await
        .unwrap();
        assert_eq!(ready, initial);
        let character =
            CharacterId::new(format!("hosted-worker-{}", fence.lease.zone_id.get())).unwrap();
        let acquired = storage.claim(character.clone(), 1).await.unwrap().unwrap();
        assert!(acquired.acquired.record.is_none());
        assert!(acquired.receipts.is_empty());
        assert_eq!(
            storage
                .claim(character.clone(), 1)
                .await
                .unwrap()
                .unwrap()
                .acquired
                .lease,
            acquired.acquired.lease
        );
        // Claims queued together share one lease transaction (#1449); each gets the
        // answer it would get alone, and a conflicting one is refused.
        let group: Vec<CharacterId> = (0..3)
            .map(|index| {
                CharacterId::new(format!(
                    "hosted-group-{}-{index}",
                    fence.lease.zone_id.get()
                ))
                .unwrap()
            })
            .collect();
        let (first, second, third, taken, busy) = tokio::join!(
            storage.claim(group[0].clone(), 10),
            storage.claim(group[1].clone(), 11),
            storage.claim(group[2].clone(), 12),
            storage.claim(character.clone(), 13),
            storage.claim(group[0].clone(), 14),
        );
        for (claimed, id) in [first, second, third].into_iter().zip(&group) {
            assert_eq!(&claimed.unwrap().unwrap().acquired.lease.character_id, id);
        }
        assert!(matches!(taken.unwrap(), Err(StoreError::Leased(_))));
        assert!(matches!(busy.unwrap(), Err(StoreError::Leased(_))));
        for player in 10..13 {
            storage.cancel_pending(player).await.unwrap();
        }
        let mut character_zone =
            ZoneSimulation::with_content(fence.lease.zone_id, Arc::clone(&content)).unwrap();
        character_zone
            .create_character(
                1,
                ClassChoice {
                    class: PlayerClass::Warden,
                    sex: Sex::Male,
                },
            )
            .unwrap();
        let mut record = character_zone
            .capture_character(1, character.clone())
            .unwrap();
        record.copper = 37;
        let mut live = MatchRuntime::new_with_replay_capture(adapter(), 30);
        let session = live.admit(game_server::ReconnectToken([71; 16])).unwrap();
        for key in acquired.receipts {
            live.submit_host_input(
                session.player_id,
                &ZoneGameServerAdapter::reward_receipt_input(key).unwrap(),
            )
            .unwrap();
        }
        live.submit_host_input(
            session.player_id,
            &ZoneGameServerAdapter::character_admission_input(&record).unwrap(),
        )
        .unwrap();
        let mut snapshot = live.advance_tick().unwrap();
        if end_session {
            // Its 30-tick reconnect grace runs out within the batch.
            assert!(live.disconnect(session.player_id, session.connection_epoch));
        }
        for _ in 1..ticks {
            snapshot = live.advance_tick().unwrap();
        }
        if end_session {
            assert!(live.simulation().character_id(session.player_id).is_none());
        }
        let batch = SnapshotCommitBatch {
            match_id: MatchId::new("hosted-test").unwrap(),
            snapshot: snapshot.clone(),
            journal: live.replay_log().unwrap().clone(),
            checkpoint: live.checkpoint_replay().unwrap(),
        };
        storage.commit(&batch).await.unwrap();
        // The graceful stop: a snapshot of the batch with every in-zone character.
        storage.checkpoint().await.unwrap();
        worker.shutdown().await.unwrap();
        drop(storage);
        // Discard the entire first worker/connection state. A separately fenced
        // successor reads the snapshot the graceful stop wrote and reacquires character
        // leases only while the store still holds their snapshot revisions (ADR 0023).
        let setup_url = primary.clone();
        let old = fence.clone();
        let successor = tokio::task::spawn_blocking(move || {
            let mut client = mmorpg_postgres::connect(&setup_url).unwrap();
            record_retirement(&mut client, &old).unwrap();
            install_writer(
                &mut client,
                ZoneLease {
                    epoch: 2,
                    ..old.lease
                },
                1,
            )
            .unwrap()
        })
        .await
        .unwrap();
        let recovery_config = make_config(successor, Startup::Recover);
        let recovered_authority = Arc::clone(recovery_config.authority.as_ref().unwrap());
        let (storage, image, worker) = HostedPersistence::start(recovery_config).await.unwrap();
        let mut restored = MatchRuntime::restore_from_recovery(adapter(), image).unwrap();
        assert_eq!(restored.snapshot().unwrap(), snapshot);
        assert_eq!(
            restored.advance_tick().unwrap(),
            live.advance_tick().unwrap()
        );
        if end_session {
            let reclaimed = storage.claim(character.clone(), 2).await.unwrap().unwrap();
            let stored = reclaimed
                .acquired
                .record
                .expect("the ended session's record committed");
            assert_eq!(
                (stored.character_id, stored.copper),
                (character.clone(), 37)
            );
            let setup_url = primary.clone();
            let id = character.as_str().to_owned();
            let grants: i64 = tokio::task::spawn_blocking(move || {
                mmorpg_postgres::connect(&setup_url)
                    .unwrap()
                    .query_one(
                        "SELECT count(*)::bigint FROM mmorpg_persistence.grants WHERE character_id=$1",
                        &[&id],
                    )
                    .unwrap()
                    .get(0)
            })
            .await
            .unwrap();
            assert_eq!(grants, 1, "its creation grant commits exactly once");
        }
        storage.checkpoint().await.unwrap();
        recovered_authority.revoke().unwrap();
        assert!(storage.checkpoint().await.is_err());
        worker.shutdown().await.unwrap();
    }
}
