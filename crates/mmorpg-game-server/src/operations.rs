//! Operator visibility and audited administration of a durable host (#1358, [ADR 0016]).
//!
//! - **Metrics.** Each zone's storage worker records what it already knows after every
//!   committed tick and checkpoint into a [`ZoneOps`] of relaxed atomics: committed tick,
//!   commit (publication) time, the retained journal against its limits, checkpoint age
//!   and failures. Recording is a fixed handful of stores per tick ([`OpsWork`]); the
//!   status is computed only when an operator asks. Nothing here is per player or
//!   per character, so the metrics stay bounded and low-cardinality.
//! - **Releases.** [`ReleaseQueue`] lets an operator end one character's session through
//!   the runtime's own expired-admission removal ([`game_server::GameSimulation::expired_admissions`]):
//!   the zone's next tick removes the player as it removes an expired reconnect slot,
//!   records the removal in its journal and commits the character's final record and
//!   lease release under the zone's grant. A tick with no request costs one atomic load.
//! - **Control.** The operator reaches a running host over loopback with a per-run
//!   capability in `MMORPG_OPERATOR_DIR/operator-control.json` (0600, directory 0700), as
//!   the world owner does ([ADR 0013]). A request without the capability gets no answer.
//!
//! [ADR 0013]: ../../../docs/adr/0013-dedicated-world-invitations.md
//! [ADR 0016]: ../../../docs/adr/0016-operator-visibility-and-administration.md
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    future::Future,
    io::{Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CONTROL_FILE: &str = "operator-control.json";
/// Longest request line the control reads: a JSON object with a reason of 500 bytes.
const MAX_REQUEST_BYTES: usize = 4 * 1024;
const MAX_REASON_BYTES: usize = 500;
const MAX_ACTOR_BYTES: usize = 64;
/// A zone whose last commit is older than this is not live: its tick or storage stalled.
pub const LIVENESS_WINDOW: Duration = Duration::from_secs(5);
/// Upper bounds (ms) of the write-ahead log's durability-delay buckets; a last bucket holds
/// the rest.
pub const WAL_DELAY_BOUNDS_MS: [u64; 12] = [1, 2, 5, 10, 20, 50, 100, 150, 200, 300, 500, 1000];
/// Below this share of any journal limit left, the zone reports storage backpressure.
const HEADROOM_WARNING_PERCENT: u64 = 25;

/// Deterministic work counters of the per-tick recording (`zone-operations-tick` in
/// `.performance/contract.json`): atomic stores per committed tick and release
/// requests visited per tick. Nothing is timed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OpsWork {
    pub metric_stores: u64,
    pub release_requests_visited: u64,
}

/// What a zone's storage worker records for operators; relaxed atomics only.
#[derive(Debug)]
pub struct ZoneOps {
    zone: u32,
    epoch: u64,
    origin: Instant,
    committed_tick: AtomicU64,
    position: AtomicU64,
    commits: AtomicU64,
    commit_micros: AtomicU64,
    max_commit_micros: AtomicU64,
    committed_at_ms: AtomicU64,
    retained_bytes: AtomicU64,
    retained_batches: AtomicU64,
    limits: [AtomicU64; 3],
    checkpoint_tick: AtomicU64,
    checkpointed_at_ms: AtomicU64,
    checkpoints: AtomicU64,
    checkpoint_failures: AtomicU64,
    checkpoint_streak: AtomicU64,
    /// The last and slowest snapshot (ADR 0023): its object upload and its fenced
    /// transaction, in microseconds.
    snapshot_micros: [AtomicU64; 4],
    /// The local write-ahead log (`selective`, `wal`; ADR 0023): frames and bytes written,
    /// syncs and their total and longest time (µs), each synced frame's durability delay
    /// (queueing to its sync's end) in [`WAL_DELAY_BOUNDS_MS`] buckets and its longest
    /// (µs), and the outcome entries `selective` logged at once and with the interval.
    wal: [AtomicU64; 6],
    wal_delays: [AtomicU64; WAL_DELAY_BOUNDS_MS.len() + 1],
    wal_logged: [AtomicU64; 2],
    recovered_tick: AtomicU64,
    fenced: AtomicBool,
    problem: Mutex<Option<String>>,
}

/// A bounded, single-line problem text: no newlines or control characters, at most
/// 240 bytes. Storage errors name tables and limits, never credentials.
fn bounded(text: &str) -> String {
    let mut line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if line.len() > 240 {
        let mut end = 240;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
    }
    line
}

impl ZoneOps {
    #[must_use]
    pub fn new(zone: u32, epoch: u64) -> Self {
        Self {
            zone,
            epoch,
            origin: Instant::now(),
            committed_tick: AtomicU64::new(0),
            position: AtomicU64::new(0),
            commits: AtomicU64::new(0),
            commit_micros: AtomicU64::new(0),
            max_commit_micros: AtomicU64::new(0),
            committed_at_ms: AtomicU64::new(0),
            retained_bytes: AtomicU64::new(0),
            retained_batches: AtomicU64::new(0),
            limits: Default::default(),
            checkpoint_tick: AtomicU64::new(0),
            checkpointed_at_ms: AtomicU64::new(0),
            checkpoints: AtomicU64::new(0),
            checkpoint_failures: AtomicU64::new(0),
            checkpoint_streak: AtomicU64::new(0),
            snapshot_micros: Default::default(),
            wal: Default::default(),
            wal_delays: Default::default(),
            wal_logged: Default::default(),
            recovered_tick: AtomicU64::new(0),
            fenced: AtomicBool::new(false),
            problem: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn zone(&self) -> u32 {
        self.zone
    }

    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The last tick this zone committed durably.
    #[must_use]
    pub fn committed_tick(&self) -> u64 {
        self.committed_tick.load(Ordering::Relaxed)
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The journal limits: retained bytes, retained batches and replay ticks.
    pub fn set_limits(&self, bytes: u64, batches: u64, replay_ticks: u64) {
        for (slot, value) in self.limits.iter().zip([bytes, batches, replay_ticks]) {
            slot.store(value, Ordering::Relaxed);
        }
    }

    /// Startup restored the zone at `tick` from its checkpoint and journal (or genesis).
    pub fn recovered(&self, tick: u64, checkpoint_tick: u64) {
        self.recovered_tick.store(tick, Ordering::Relaxed);
        self.committed_tick.store(tick, Ordering::Relaxed);
        self.checkpoint_tick
            .store(checkpoint_tick, Ordering::Relaxed);
        let now = self.now_ms();
        self.committed_at_ms.store(now, Ordering::Relaxed);
        self.checkpointed_at_ms.store(now, Ordering::Relaxed);
    }

    /// One committed tick: its journal position, the retained journal after it and how
    /// long the commit (the publication gate's wait) took.
    pub fn committed(
        &self,
        tick: u64,
        position: u64,
        retained: (u64, u64),
        commit: Duration,
        work: &mut OpsWork,
    ) {
        let micros = u64::try_from(commit.as_micros()).unwrap_or(u64::MAX);
        self.committed_tick.store(tick, Ordering::Relaxed);
        self.position.store(position, Ordering::Relaxed);
        self.commits.fetch_add(1, Ordering::Relaxed);
        self.commit_micros.store(micros, Ordering::Relaxed);
        self.max_commit_micros.fetch_max(micros, Ordering::Relaxed);
        self.committed_at_ms.store(self.now_ms(), Ordering::Relaxed);
        self.retained_bytes.store(retained.0, Ordering::Relaxed);
        self.retained_batches.store(retained.1, Ordering::Relaxed);
        work.metric_stores += 8;
    }

    /// A checkpoint at `tick` was published and the journal before it pruned.
    pub fn checkpointed(&self, tick: u64, retained: (u64, u64)) {
        self.checkpoint_tick.store(tick, Ordering::Relaxed);
        self.checkpointed_at_ms
            .store(self.now_ms(), Ordering::Relaxed);
        self.checkpoints.fetch_add(1, Ordering::Relaxed);
        self.retained_bytes.store(retained.0, Ordering::Relaxed);
        self.retained_batches.store(retained.1, Ordering::Relaxed);
        let streak = self.checkpoint_streak.swap(0, Ordering::Relaxed);
        if streak > 0 {
            eprintln!(
                "ops event=checkpoint-recovered zone={} epoch={} tick={tick} after_failures={streak}",
                self.zone, self.epoch
            );
            *self.problem.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }

    /// The write-ahead log's writer thread wrote a frame of `bytes`.
    pub fn wal_written(&self, bytes: u64) {
        self.wal[0].fetch_add(1, Ordering::Relaxed);
        self.wal[1].fetch_add(bytes, Ordering::Relaxed);
    }

    /// The write-ahead log synced in `took`, making durable frames that waited `delays` from
    /// their queueing.
    pub fn wal_synced(&self, took: Duration, delays: impl Iterator<Item = Duration>) {
        let micros = |duration: Duration| u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
        self.wal[2].fetch_add(1, Ordering::Relaxed);
        self.wal[3].fetch_add(micros(took), Ordering::Relaxed);
        self.wal[4].fetch_max(micros(took), Ordering::Relaxed);
        for delay in delays {
            let bucket = WAL_DELAY_BOUNDS_MS
                .iter()
                .position(|&bound| delay <= Duration::from_millis(bound))
                .unwrap_or(WAL_DELAY_BOUNDS_MS.len());
            self.wal_delays[bucket].fetch_add(1, Ordering::Relaxed);
            self.wal[5].fetch_max(micros(delay), Ordering::Relaxed);
        }
    }

    /// `selective` logged these outcome entries in one batch: at once, and with the
    /// transient interval.
    pub fn wal_logged(&self, important: u64, transient: u64) {
        self.wal_logged[0].fetch_add(important, Ordering::Relaxed);
        self.wal_logged[1].fetch_add(transient, Ordering::Relaxed);
    }

    /// The write-ahead log's part of the operator view: counters, and the durability delay's
    /// buckets (cumulative counts, so a window's share is a difference) with the percentiles
    /// they bound.
    fn wal_report(&self) -> serde_json::Value {
        let load = |value: &AtomicU64| value.load(Ordering::Relaxed);
        let buckets: Vec<u64> = self.wal_delays.iter().map(load).collect();
        let total: u64 = buckets.iter().sum();
        let percentile = |p: u64| -> serde_json::Value {
            if total == 0 {
                return serde_json::Value::Null;
            }
            let rank = (total * p).div_ceil(100);
            let mut seen = 0;
            for (index, count) in buckets.iter().enumerate() {
                seen += count;
                if seen >= rank {
                    return WAL_DELAY_BOUNDS_MS
                        .get(index)
                        .map_or(serde_json::Value::Null, |&bound| bound.into());
                }
            }
            serde_json::Value::Null
        };
        let syncs = load(&self.wal[2]);
        serde_json::json!({
            "frames": load(&self.wal[0]),
            "bytes": load(&self.wal[1]),
            "syncs": syncs,
            "meanSyncMs": if syncs == 0 { 0.0 } else { load(&self.wal[3]) as f64 / syncs as f64 / 1000.0 },
            "maxSyncMs": load(&self.wal[4]) as f64 / 1000.0,
            "durability": {
                "boundsMs": WAL_DELAY_BOUNDS_MS,
                "buckets": buckets,
                "p50AtMostMs": percentile(50),
                "p99AtMostMs": percentile(99),
                "maxMs": load(&self.wal[5]) as f64 / 1000.0,
            },
            "loggedImportant": load(&self.wal_logged[0]),
            "loggedTransient": load(&self.wal_logged[1]),
        })
    }

    /// How long a published snapshot took: uploading its object, then its fenced
    /// transaction (the reference with every in-zone character's write).
    pub fn snapshot_took(&self, upload: Duration, transaction: Duration) {
        for (index, took) in [upload, transaction].into_iter().enumerate() {
            let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
            self.snapshot_micros[index].store(micros, Ordering::Relaxed);
            self.snapshot_micros[index + 2].fetch_max(micros, Ordering::Relaxed);
        }
    }

    /// The checkpoint store was unavailable; the journal keeps growing until it returns.
    /// Logged on the first failure of a streak and every tenth after.
    pub fn checkpoint_unavailable(&self, cause: &str) {
        self.checkpoint_failures.fetch_add(1, Ordering::Relaxed);
        let streak = self.checkpoint_streak.fetch_add(1, Ordering::Relaxed) + 1;
        let cause = bounded(cause);
        if streak == 1 || streak.is_multiple_of(10) {
            eprintln!(
                "ops event=checkpoint-unavailable zone={} epoch={} failing={streak} retained_batches={}/{} retained_bytes={}/{}: {cause}",
                self.zone,
                self.epoch,
                self.retained_batches.load(Ordering::Relaxed),
                self.limits[1].load(Ordering::Relaxed),
                self.retained_bytes.load(Ordering::Relaxed),
                self.limits[0].load(Ordering::Relaxed),
            );
        }
        *self.problem.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(format!("checkpoint storage unavailable: {cause}"));
    }

    /// Storage stopped this zone's writer: it serves no further tick.
    pub fn fenced(&self, cause: &str) {
        if !self.fenced.swap(true, Ordering::Relaxed) {
            let cause = bounded(cause);
            eprintln!(
                "ops event=zone-storage-stopped zone={} epoch={} tick={}: {cause}",
                self.zone,
                self.epoch,
                self.committed_tick.load(Ordering::Relaxed)
            );
            *self.problem.lock().unwrap_or_else(|p| p.into_inner()) = Some(cause);
        }
    }

    #[must_use]
    pub fn is_fenced(&self) -> bool {
        self.fenced.load(Ordering::Relaxed)
    }

    /// Whether the zone committed a tick within [`LIVENESS_WINDOW`].
    #[must_use]
    pub fn is_live(&self) -> bool {
        let age = self
            .now_ms()
            .saturating_sub(self.committed_at_ms.load(Ordering::Relaxed));
        !self.is_fenced() && u128::from(age) < LIVENESS_WINDOW.as_millis()
    }

    /// The least share (percent) of any journal limit still free.
    #[must_use]
    pub fn headroom_percent(&self) -> u64 {
        let used = [
            self.retained_bytes.load(Ordering::Relaxed),
            self.retained_batches.load(Ordering::Relaxed),
            self.committed_tick
                .load(Ordering::Relaxed)
                .saturating_sub(self.checkpoint_tick.load(Ordering::Relaxed)),
        ];
        used.iter()
            .zip(&self.limits)
            .map(|(used, limit)| {
                // An unset limit (0) leaves full headroom.
                used.saturating_mul(100)
                    .checked_div(limit.load(Ordering::Relaxed))
                    .map_or(100, |share| 100u64.saturating_sub(share))
            })
            .min()
            .unwrap_or(100)
    }

    /// Why the zone is degraded, if it is: failing checkpoints, little journal headroom,
    /// stopped storage or a stalled tick.
    #[must_use]
    pub fn degraded(&self) -> Option<String> {
        let at = format!("zone {} epoch {}", self.zone, self.epoch);
        if self.is_fenced() {
            return Some(format!("{at}: storage stopped the zone's writer"));
        }
        let streak = self.checkpoint_streak.load(Ordering::Relaxed);
        let headroom = self.headroom_percent();
        if streak > 0 {
            return Some(format!(
                "{at}: {streak} checkpoint attempts failed; the journal grows ({headroom}% headroom left)"
            ));
        }
        if headroom < HEADROOM_WARNING_PERCENT {
            return Some(format!(
                "{at}: storage backpressure, {headroom}% journal headroom left"
            ));
        }
        if !self.is_live() {
            return Some(format!(
                "{at}: no tick committed in {} s",
                LIVENESS_WINDOW.as_secs()
            ));
        }
        None
    }

    /// The operator view of this zone's storage, with `current_tick` the simulation's
    /// tick (the gap to the committed tick is the publication lag).
    #[must_use]
    pub fn report(&self, current_tick: u64) -> serde_json::Value {
        let now = self.now_ms();
        let committed = self.committed_tick.load(Ordering::Relaxed);
        let checkpoint = self.checkpoint_tick.load(Ordering::Relaxed);
        let limit = |index: usize| self.limits[index].load(Ordering::Relaxed);
        let snapshot_ms =
            |index: usize| self.snapshot_micros[index].load(Ordering::Relaxed) as f64 / 1000.0;
        serde_json::json!({
            "live": self.is_live(),
            "journal": {
                "position": self.position.load(Ordering::Relaxed),
                "committedTick": committed,
                "lagTicks": current_tick.saturating_sub(committed),
                "commits": self.commits.load(Ordering::Relaxed),
                "lastCommitMs": self.commit_micros.load(Ordering::Relaxed) as f64 / 1000.0,
                "maxCommitMs": self.max_commit_micros.load(Ordering::Relaxed) as f64 / 1000.0,
                "lastCommitAgeMs": now.saturating_sub(self.committed_at_ms.load(Ordering::Relaxed)),
                "retainedBatches": self.retained_batches.load(Ordering::Relaxed),
                "maxBatches": limit(1),
                "retainedBytes": self.retained_bytes.load(Ordering::Relaxed),
                "maxBytes": limit(0),
                "replayTicks": committed.saturating_sub(checkpoint),
                "maxReplayTicks": limit(2),
                "headroomPercent": self.headroom_percent(),
            },
            "checkpoint": {
                "tick": checkpoint,
                "ageS": now.saturating_sub(self.checkpointed_at_ms.load(Ordering::Relaxed)) / 1000,
                "published": self.checkpoints.load(Ordering::Relaxed),
                "failures": self.checkpoint_failures.load(Ordering::Relaxed),
                "failingNow": self.checkpoint_streak.load(Ordering::Relaxed),
                "uploadMs": snapshot_ms(0),
                "transactionMs": snapshot_ms(1),
                "maxUploadMs": snapshot_ms(2),
                "maxTransactionMs": snapshot_ms(3),
            },
            "wal": self.wal_report(),
            "recoveredTick": self.recovered_tick.load(Ordering::Relaxed),
            "fenced": self.is_fenced(),
            "problem": self.problem.lock().unwrap_or_else(|p| p.into_inner()).clone(),
        })
    }
}

/// Transfer outcomes a handoff host counts for operators (#1358); bounded text only.
#[derive(Debug, Default)]
pub struct TransferCounters {
    pub departures: AtomicU64,
    pub departure_failures: AtomicU64,
    pub arrivals: AtomicU64,
    pub arrival_refusals: AtomicU64,
    /// Accepted departures whose retirement is not confirmed yet, as of the last poll.
    pub awaiting_retirement: AtomicU64,
    /// Arrivals accepted here and waiting for their client's claim, as of the last poll.
    pub awaiting_claim: AtomicU64,
    last_failure: Mutex<Option<String>>,
}

impl TransferCounters {
    /// A departure or arrival step failed; `zone` is the zone that saw it.
    pub fn failed(&self, zone: u32, what: &str) {
        let line = bounded(&format!("zone {zone}: {what}"));
        *self.last_failure.lock().unwrap_or_else(|p| p.into_inner()) = Some(line);
    }

    #[must_use]
    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "departures": self.departures.load(Ordering::Relaxed),
            "departureFailures": self.departure_failures.load(Ordering::Relaxed),
            "arrivals": self.arrivals.load(Ordering::Relaxed),
            "arrivalRefusals": self.arrival_refusals.load(Ordering::Relaxed),
            "acceptedAwaitingRetirement": self.awaiting_retirement.load(Ordering::Relaxed),
            "arrivalsAwaitingClaim": self.awaiting_claim.load(Ordering::Relaxed),
            "lastFailure": self.last_failure.lock().unwrap_or_else(|p| p.into_inner()).clone(),
        })
    }
}

/// Players an operator asked to end the session of, read by the zone's
/// [`game_server::GameSimulation::expired_admissions`] before each tick. Live host state:
/// never canonical, never replayed (the journal records the removal itself).
#[derive(Debug, Default)]
pub struct ReleaseQueue {
    pending: AtomicBool,
    players: Mutex<BTreeSet<game_server::PlayerId>>,
    visited: AtomicU64,
}

impl ReleaseQueue {
    /// Asks the zone to remove `player` at its next tick.
    pub fn request(&self, player: game_server::PlayerId) {
        self.players
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(player);
        self.pending.store(true, Ordering::Release);
    }

    /// The players to remove now; one atomic load when nobody is.
    #[must_use]
    pub fn due(&self) -> Vec<game_server::PlayerId> {
        if !self.pending.load(Ordering::Acquire) {
            return Vec::new();
        }
        let players = self.players.lock().unwrap_or_else(|p| p.into_inner());
        self.visited
            .fetch_add(players.len() as u64, Ordering::Relaxed);
        players.iter().copied().collect()
    }

    /// `player` left the zone (removed, or its request withdrawn).
    pub fn settled(&self, player: game_server::PlayerId) {
        if !self.pending.load(Ordering::Acquire) {
            return;
        }
        let mut players = self.players.lock().unwrap_or_else(|p| p.into_inner());
        players.remove(&player);
        if players.is_empty() {
            self.pending.store(false, Ordering::Release);
        }
    }

    /// Release requests visited by [`Self::due`], cumulative; a work counter.
    #[must_use]
    pub fn visited(&self) -> u64 {
        self.visited.load(Ordering::Relaxed)
    }
}

/// An operator's mutation: who asks, why, and the operation ID that makes a repeat
/// idempotent.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Authorization {
    pub actor: String,
    pub reason: String,
    pub operation: String,
}

impl Authorization {
    /// Bounded, printable, single-line fields; refused before anything is recorded.
    pub fn validate(&self) -> std::result::Result<(), String> {
        let actor_ok = !self.actor.is_empty()
            && self.actor.len() <= MAX_ACTOR_BYTES
            && self
                .actor
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._@-".contains(&b));
        if !actor_ok {
            return Err("name the actor (1-64 characters: letters, digits, . _ @ -)".into());
        }
        let reason = self.reason.trim();
        if reason.is_empty()
            || self.reason.len() > MAX_REASON_BYTES
            || self.reason.chars().any(char::is_control)
        {
            return Err("give a reason (one line, at most 500 bytes)".into());
        }
        let operation_ok = (8..=64).contains(&self.operation.len())
            && self.operation.as_bytes()[0].is_ascii_alphanumeric()
            && self
                .operation
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-');
        if !operation_ok {
            return Err("the operation ID is 8-64 lowercase letters, digits or -".into());
        }
        Ok(())
    }
}

/// A fresh operation ID for a mutation the operator did not name.
pub fn new_operation_id() -> Result<String> {
    let mut random = [0; 8];
    getrandom::fill(&mut random)?;
    Ok(format!(
        "op-{}",
        random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    ))
}

/// An operator request, one JSON object per connection.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum OperatorRequest {
    /// Liveness, readiness and every zone's storage, permit and players.
    Status,
    /// One zone: its status plus its directory grant and journal stream.
    Zone { zone: u32 },
    /// One character: committed facts, lease holder, pending transfer, binding here.
    Character { character: String },
    /// The newest audit records.
    Audit { limit: u32 },
    /// Reward-ledger anomalies from the committed grant receipts.
    Ledger,
    /// Ends a character's session in its zone at the next tick, fenced by `epoch`.
    Release {
        character: String,
        zone: u32,
        epoch: u64,
        #[serde(flatten)]
        authorization: Authorization,
    },
    /// Stops the host gracefully: final checkpoint, grants retired.
    Drain {
        #[serde(flatten)]
        authorization: Authorization,
    },
    /// Marks a playtest incident (#1496): with diagnostics on, the host captures its
    /// recent history and writes a bounded incident bundle. Changes no gameplay state.
    Mark {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
}

/// What answers an authorized request: `Ok` carries the JSON answer, `Err` a refusal.
pub type OperatorAnswer = std::result::Result<serde_json::Value, String>;
/// The host's handler of authorized requests.
pub type OperatorHandler = Arc<
    dyn Fn(OperatorRequest) -> Pin<Box<dyn Future<Output = OperatorAnswer> + Send>> + Send + Sync,
>;

/// What an operator command needs to reach the running host: never printed or logged.
#[derive(Serialize, Deserialize)]
struct ControlFile {
    control: SocketAddr,
    token: String,
    pid: u32,
}

/// Held by the durable host while it serves: the directory lock, the capability file
/// and the loopback listener.
pub struct OperatorControl {
    _lock: File,
    directory: PathBuf,
    token: String,
    listener: Option<std::net::TcpListener>,
}

impl OperatorControl {
    /// Takes `directory` (created 0700) for this host and writes a fresh capability.
    pub fn acquire(directory: &Path) -> Result<Self> {
        let directory = std::path::absolute(directory)?;
        fs::create_dir_all(&directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("operator.lock"))?;
        lock.try_lock().map_err(|_| {
            format!(
                "{} is already used by a running zone host; give each host its own operator directory",
                directory.display()
            )
        })?;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let mut random = [0; 32];
        getrandom::fill(&mut random)?;
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let file = ControlFile {
            control: listener.local_addr()?,
            token: token.clone(),
            pid: std::process::id(),
        };
        let mut options = OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(directory.join(CONTROL_FILE))?
            .write_all(&serde_json::to_vec(&file)?)?;
        Ok(Self {
            _lock: lock,
            directory,
            token,
            listener: Some(listener),
        })
    }

    /// Answers authorized requests with `handler` until the runtime stops.
    pub fn serve(&mut self, handler: OperatorHandler) -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = self
            .listener
            .take()
            .ok_or("operator control already started")?;
        listener.set_nonblocking(true)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let token = self.token.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let token = token.clone();
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    let mut bytes = Vec::with_capacity(512);
                    let read = tokio::time::timeout(Duration::from_secs(2), async {
                        let mut chunk = [0; 512];
                        while bytes.len() < MAX_REQUEST_BYTES && !bytes.contains(&b'\n') {
                            let read = socket.read(&mut chunk).await?;
                            if read == 0 {
                                break;
                            }
                            bytes.extend_from_slice(&chunk[..read]);
                        }
                        Ok::<_, std::io::Error>(())
                    })
                    .await;
                    if !matches!(read, Ok(Ok(()))) {
                        return;
                    }
                    let line = String::from_utf8_lossy(&bytes);
                    let line = line.trim_end_matches(['\r', '\n']);
                    let Some(body) = line
                        .split_once(' ')
                        .filter(|(presented, _)| constant_time_eq(presented, &token))
                        .map(|(_, body)| body)
                    else {
                        eprintln!("ops event=operator-refused cause=unauthorized");
                        return;
                    };
                    let answer = match serde_json::from_str::<OperatorRequest>(body) {
                        Ok(request) => handler(request).await,
                        Err(error) => Err(format!("unreadable operator request: {error}")),
                    };
                    let reply = match answer {
                        Ok(value) => serde_json::json!({"ok": true, "answer": value}),
                        Err(refusal) => serde_json::json!({"ok": false, "refusal": refusal}),
                    };
                    let mut text = reply.to_string();
                    text.push('\n');
                    let _ = socket.write_all(text.as_bytes()).await;
                });
            }
        });
        Ok(())
    }
}

impl Drop for OperatorControl {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.directory.join(CONTROL_FILE));
    }
}

fn constant_time_eq(presented: &str, token: &str) -> bool {
    presented.len() == token.len()
        && presented
            .bytes()
            .zip(token.bytes())
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

/// The operator's side: requests to the host serving `directory`.
pub struct OperatorConsole(ControlFile);

impl OperatorConsole {
    pub fn open(directory: &Path) -> Result<Self> {
        let bytes = fs::read(directory.join(CONTROL_FILE)).map_err(|_| {
            format!(
                "No zone host serves operator control in {}; start the durable host with MMORPG_OPERATOR_DIR={}.",
                directory.display(),
                directory.display()
            )
        })?;
        Ok(Self(serde_json::from_slice(&bytes)?))
    }

    /// Sends `request` and returns the host's answer, or its refusal as an error.
    pub fn request(&self, request: &OperatorRequest) -> Result<serde_json::Value> {
        self.send(&self.0.token, request)
    }

    fn send(&self, token: &str, request: &OperatorRequest) -> Result<serde_json::Value> {
        let unanswered = || {
            format!(
                "The zone host (process {}) did not answer; it may have stopped or refused the capability.",
                self.0.pid
            )
        };
        let mut stream =
            std::net::TcpStream::connect_timeout(&self.0.control, Duration::from_secs(2))?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        let mut line = format!("{token} {}", serde_json::to_string(request)?);
        line.push('\n');
        stream.write_all(line.as_bytes())?;
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .map_err(|_| unanswered())?;
        if response.trim().is_empty() {
            return Err(unanswered().into());
        }
        let reply: serde_json::Value = serde_json::from_str(response.trim())?;
        if reply["ok"] == true {
            Ok(reply["answer"].clone())
        } else {
            Err(reply["refusal"]
                .as_str()
                .unwrap_or("refused")
                .to_owned()
                .into())
        }
    }

    /// The same request with a forged capability: tests that it gets no answer.
    #[doc(hidden)]
    pub fn request_forged(&self, request: &OperatorRequest) -> Result<serde_json::Value> {
        self.send(&"0".repeat(self.0.token.len()), request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn authorization() -> Authorization {
        Authorization {
            actor: "ops@example".into(),
            reason: "guest reports the character is stuck".into(),
            operation: "op-0123456789abcdef".into(),
        }
    }

    #[test]
    fn mutations_need_an_actor_a_reason_and_an_operation_id() {
        assert!(authorization().validate().is_ok());
        for broken in [
            Authorization {
                actor: String::new(),
                ..authorization()
            },
            Authorization {
                actor: "two words".into(),
                ..authorization()
            },
            Authorization {
                reason: "  ".into(),
                ..authorization()
            },
            Authorization {
                reason: "line\nbreak".into(),
                ..authorization()
            },
            Authorization {
                reason: "x".repeat(501),
                ..authorization()
            },
            Authorization {
                operation: "short".into(),
                ..authorization()
            },
            Authorization {
                operation: "UPPER-case-id".into(),
                ..authorization()
            },
        ] {
            assert!(broken.validate().is_err(), "{broken:?}");
        }
        assert!(
            Authorization {
                operation: new_operation_id().unwrap(),
                ..authorization()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn requests_are_tagged_json_with_flattened_authorization() {
        let request = OperatorRequest::Release {
            character: "walker".into(),
            zone: 1,
            epoch: 3,
            authorization: authorization(),
        };
        let text = serde_json::to_string(&request).unwrap();
        assert!(text.contains("\"action\":\"release\""), "{text}");
        assert!(text.contains("\"actor\":\"ops@example\""), "{text}");
        assert_eq!(
            serde_json::from_str::<OperatorRequest>(&text).unwrap(),
            request
        );
        assert_eq!(
            serde_json::from_str::<OperatorRequest>("{\"action\":\"status\"}").unwrap(),
            OperatorRequest::Status
        );
    }

    #[test]
    fn a_zone_reports_backpressure_and_recovery() {
        let zone = ZoneOps::new(901, 4);
        zone.set_limits(1_000, 100, 300);
        zone.recovered(10, 10);
        let mut work = OpsWork::default();
        zone.committed(11, 1, (100, 10), Duration::from_millis(2), &mut work);
        assert_eq!(work.metric_stores, 8);
        assert!(zone.degraded().is_none());
        assert_eq!(zone.headroom_percent(), 90);
        zone.checkpoint_unavailable("permission denied");
        let degraded = zone.degraded().unwrap();
        assert!(degraded.contains("zone 901 epoch 4"), "{degraded}");
        zone.committed(90, 80, (800, 80), Duration::from_millis(3), &mut work);
        assert_eq!(zone.headroom_percent(), 20);
        zone.checkpointed(90, (0, 0));
        assert!(zone.degraded().is_none());
        let report = zone.report(92);
        assert_eq!(report["journal"]["lagTicks"], 2);
        assert_eq!(report["checkpoint"]["failures"], 1);
        assert_eq!(report["checkpoint"]["failingNow"], 0);
        zone.fenced("retained journal/replay limit reached");
        assert!(!zone.is_live());
        assert!(zone.degraded().unwrap().contains("storage stopped"));
    }

    #[test]
    fn a_release_costs_nothing_until_requested() {
        let queue = ReleaseQueue::default();
        assert!(queue.due().is_empty());
        assert_eq!(queue.visited(), 0);
        queue.request(7);
        assert_eq!(queue.due(), vec![7]);
        assert_eq!(queue.visited(), 1);
        queue.settled(7);
        assert!(queue.due().is_empty());
        assert_eq!(queue.visited(), 1);
    }

    #[test]
    fn problem_text_is_one_bounded_line() {
        let line = bounded(&format!("a\nb{}", "é".repeat(300)));
        assert!(!line.contains('\n'));
        assert!(line.len() <= 240);
    }

    #[tokio::test]
    async fn the_control_answers_only_its_capability() {
        let directory = tempfile::tempdir().unwrap();
        let mut control = OperatorControl::acquire(directory.path()).unwrap();
        assert!(OperatorControl::acquire(directory.path()).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(directory.path().join(CONTROL_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        control
            .serve(Arc::new(|request| {
                Box::pin(async move {
                    match request {
                        OperatorRequest::Status => Ok(serde_json::json!({"live": true})),
                        _ => Err("refused".to_owned()),
                    }
                })
            }))
            .unwrap();
        let path = directory.path().to_owned();
        tokio::task::spawn_blocking(move || {
            let console = OperatorConsole::open(&path).unwrap();
            assert_eq!(
                console.request(&OperatorRequest::Status).unwrap()["live"],
                true
            );
            assert!(console.request(&OperatorRequest::Ledger).is_err());
            assert!(console.request_forged(&OperatorRequest::Status).is_err());
        })
        .await
        .unwrap();
        let file = directory.path().join(CONTROL_FILE);
        drop(control);
        assert!(!file.exists());
    }
}
