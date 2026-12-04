//! A durable host's opt-in incident capture (#1496): `MMORPG_DIAGNOSTICS_DIR` turns it on.
//!
//! One worker thread, never the tick or a tokio worker, samples once a second:
//!
//! - the host's [`RuntimeMeasurements`] (game-server's own attribution of simulation,
//!   projection, encoding, transport, lock, scheduling and durable commit work, elapsed
//!   apart from thread CPU), from one completed one-second window;
//! - the zones' [`ZoneDiagnostics`] (players, creature AI, physics, combat, interest
//!   and projection work and bytes, peak local density);
//! - the process through runtime-profiler's [`LiveCapture`] (process and thread CPU,
//!   RSS), which keeps a bounded rolling history of 16 of those numbers.
//!
//! A manual mark (the operator's `mark`) or a sustained anomaly (the advisory rules of
//! [`ANOMALY_RULES`], [`SUSTAINED_WINDOWS`] in a row) asks runtime-profiler for a
//! capture: it keeps the pre-trigger history, adds post-trigger windows and, where the
//! kernel permits `perf`, symbolized CPU stacks of the post-trigger period. The worker
//! then writes `incident-NNN-<trigger>/` with runtime-profiler's immutable bundle in
//! `profile/`, its `agent.evidence/v1` reference and this host's bounded summary
//! (`summary.json`): per-second attribution, the anomaly, the build and configuration,
//! the reproduction (deterministic part apart from external conditions) and the
//! collectors that are unavailable. A cooldown and per-trigger quotas bound the disk.
//!
//! Only numbers, fixed names, zone ids, epochs, ticks and build identities leave the
//! host here: no player, character or account identity, chat, commands, payloads,
//! replay data, paths, credentials or logs.
//!
//! With `MMORPG_DIAGNOSTICS_REPLAY=1` (a locally authorized playtest) a capture also writes
//! each zone's journal slice to the private `replay-private/` beside the bundles
//! ([`super::replay`]); the summary names it by file, ticks, size and hash only. A capture
//! in progress when the host stops gracefully is finished before it exits.
use super::ZoneDiagnostics;
use super::replay::{EXTERNAL_CONDITIONS, ReplaySlice, write_private};
use crate::ZoneGameServerAdapter;
use game_server::ReplayLog;
use game_server::runtime_measurements::{
    RuntimeCounter, RuntimeMeasurementWindow, RuntimeMeasurements, RuntimeQueue, RuntimeTiming,
};
use mmorpg_core::ZoneId;
use runtime_profiler::live_capture::{
    LiveCapture, LiveCaptureConfig, LiveCaptureResult, Trigger, TriggerDecision,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub const SUMMARY_SCHEMA: &str = "mmorpg/incident-summary/v1";
/// One sample a second: game-server's measurement windows are one second long.
const INTERVAL: Duration = Duration::from_secs(1);
/// Pre-trigger history runtime-profiler and the summary keep: two minutes.
const PRE_TRIGGER_WINDOWS: u16 = 120;
/// Windows the host retains for its summary: the pre-trigger history plus the post-trigger period.
const RETAINED_WINDOWS: usize = 128;
const POST_TRIGGER_MS: u32 = 5_000;
/// runtime-profiler's own cooldown after any capture: a mark soon after another capture still works.
const PROFILER_COOLDOWN_MS: u32 = 10_000;
/// Automatic captures wait this long after the previous one, so one long incident is one bundle.
const COOLDOWN_MS: u32 = 120_000;
/// Anomalous windows in a row before an automatic capture.
pub const SUSTAINED_WINDOWS: usize = 3;
/// Captures one process writes, per trigger: the disk use stays bounded.
const MAX_AUTOMATIC: u32 = 3;
const MAX_MANUAL: u32 = 10;
/// Longest scenario or mark label: a short token, never free text.
const MAX_LABEL_BYTES: usize = 64;
/// The tick period at [`mmorpg_core::TICK_HZ`], in microseconds.
const TICK_PERIOD_US: u64 = 1_000_000 / mmorpg_core::TICK_HZ as u64;

/// The advisory rules of an automatic capture; each names its threshold.
pub const ANOMALY_RULES: [(&str, &str); 4] = [
    (
        "missed-deadlines",
        "at least 10% of the second's ticks started a full period late",
    ),
    (
        "slow-tick",
        "a simulation tick took longer than one tick period",
    ),
    (
        "slow-commit",
        "a durable commit took 250 ms or more, or ticks waited 100 ms or more on commits",
    ),
    ("stalled", "players are present but no tick completed"),
];

/// The 16 numbers runtime-profiler keeps per window, in its counter ID order (1..=16).
pub const PROFILER_COUNTERS: [&str; 16] = [
    "zone-ticks",
    "players",
    "missed-deadlines",
    "tick-elapsed-total-us",
    "tick-cpu-total-us",
    "tick-elapsed-max-us",
    "scheduler-lag-max-us",
    "runtime-lock-wait-total-us",
    "commit-elapsed-max-us",
    "commit-backpressure-total-us",
    "uncommitted-ticks-max",
    "player-projection-total-us",
    "transport-enqueue-total-us",
    "creature-ai-evaluations",
    "peak-local-density",
    "projection-bytes",
];

/// The opt-in configuration a durable host reads from its environment.
#[derive(Clone, Debug)]
pub struct DiagnosticsConfig {
    pub directory: PathBuf,
    /// Automatic captures on sustained anomalies (`MMORPG_DIAGNOSTICS_AUTO`, default on).
    pub automatic: bool,
    /// Post-trigger CPU stacks through `perf` where permitted (`MMORPG_DIAGNOSTICS_CPU_STACKS`).
    pub cpu_stacks: bool,
    /// The workload this playtest runs, for the reproduction (`MMORPG_DIAGNOSTICS_SCENARIO`).
    pub scenario: Option<String>,
    /// Bounded deterministic replay slices of each capture (`MMORPG_DIAGNOSTICS_REPLAY`,
    /// default off): only for a locally authorized playtest whose players agreed to it.
    pub replay: bool,
}

impl DiagnosticsConfig {
    /// `None` unless `MMORPG_DIAGNOSTICS_DIR` is set.
    pub fn from_env() -> Result<Option<Self>> {
        let Some(directory) = env::var_os("MMORPG_DIAGNOSTICS_DIR") else {
            return Ok(None);
        };
        let flag = |name: &str| -> Result<bool> {
            match env::var(name).as_deref() {
                Err(env::VarError::NotPresent) | Ok("1") => Ok(true),
                Ok("0") => Ok(false),
                _ => Err(format!("{name} must be 0 or 1").into()),
            }
        };
        let scenario = match env::var("MMORPG_DIAGNOSTICS_SCENARIO") {
            Ok(value) => Some(
                label(&value).map_err(|cause| format!("MMORPG_DIAGNOSTICS_SCENARIO: {cause}"))?,
            ),
            Err(env::VarError::NotPresent) => None,
            Err(cause) => return Err(cause.into()),
        };
        Ok(Some(Self {
            directory: PathBuf::from(directory),
            automatic: flag("MMORPG_DIAGNOSTICS_AUTO")?,
            cpu_stacks: flag("MMORPG_DIAGNOSTICS_CPU_STACKS")?,
            replay: match env::var("MMORPG_DIAGNOSTICS_REPLAY").as_deref() {
                Err(env::VarError::NotPresent) | Ok("0") => false,
                Ok("1") => true,
                _ => return Err("MMORPG_DIAGNOSTICS_REPLAY must be 0 or 1".into()),
            },
            scenario,
        }))
    }
}

/// A scenario or mark label: a short token of letters, digits and `:@=,._+-`, so it can
/// carry a workload's name (`crowd:16@contention=1`) but never free text or identity.
pub fn label(value: &str) -> std::result::Result<String, String> {
    if value.is_empty()
        || value.len() > MAX_LABEL_BYTES
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ":@=,._+-".contains(c))
    {
        return Err(format!(
            "a label is 1 to {MAX_LABEL_BYTES} letters, digits or :@=,._+-"
        ));
    }
    Ok(value.to_owned())
}

/// What a mark is answered with.
type MarkReply = tokio::sync::oneshot::Sender<Value>;

/// A zone's committed checkpoint object and the durable journal after it, as one replay
/// log, read by its persistence worker as recovery reads it; `None` when the host keeps no
/// journal for the zone.
pub type JournalSource =
    Box<dyn Fn(ZoneId) -> std::result::Result<Option<ReplayLog>, String> + Send + Sync>;

/// Where replay slices go: beside the bundles, never inside one.
const REPLAY_DIRECTORY: &str = "replay-private";
/// How long a stopping host waits past the post-trigger period for the bundle.
const SHUTDOWN_SLACK: Duration = Duration::from_secs(10);

enum Message {
    Mark(Option<String>, MarkReply),
    /// The host is stopping: finish a capture in progress, then answer.
    Stop(MarkReply),
}

/// One zone the host measures: its runtime scope, its gameplay work and the operator
/// metrics its commits land in.
struct Zone {
    zone: ZoneId,
    measurements: RuntimeMeasurements,
    work: Arc<ZoneDiagnostics>,
    ops: Option<Arc<crate::operations::ZoneOps>>,
}

struct Shared {
    zones: Vec<Zone>,
    status: Value,
    journals: Option<Arc<JournalSource>>,
}

/// The host's handle: instruments zones and forwards marks to the worker.
pub struct Diagnostics {
    host: RuntimeMeasurements,
    shared: Arc<Mutex<Shared>>,
    marks: Mutex<mpsc::Sender<Message>>,
    /// The worker's answer to the host's stop, once [`Diagnostics::begin_stop`] asked.
    stopped: Mutex<Option<tokio::sync::oneshot::Receiver<Value>>>,
    stop_sent: std::sync::atomic::AtomicBool,
}

impl Diagnostics {
    /// Prepares the directory (0700) and starts the worker.
    pub fn start(config: DiagnosticsConfig) -> Result<Arc<Self>> {
        create_private_directory(&config.directory)?;
        let host = RuntimeMeasurements::default();
        let origin = Instant::now();
        let capture = LiveCapture::current_process(LiveCaptureConfig {
            interval_ms: u32::try_from(INTERVAL.as_millis())?,
            pre_trigger_windows: PRE_TRIGGER_WINDOWS,
            post_trigger_ms: POST_TRIGGER_MS,
            cooldown_ms: PROFILER_COOLDOWN_MS,
            collect_cpu_stacks: config.cpu_stacks,
            counter_ids: (1..=16).collect(),
        })
        .map_err(|cause| format!("diagnostics need Linux procfs: {cause}"))?;
        let shared = Arc::new(Mutex::new(Shared {
            zones: Vec::new(),
            journals: None,
            status: json!({ "enabled": true, "automatic": config.automatic, "incidents": 0 }),
        }));
        let (sender, receiver) = mpsc::channel();
        let mut worker = Worker {
            config,
            host: host.clone(),
            origin,
            capture,
            shared: Arc::clone(&shared),
            history: VecDeque::with_capacity(RETAINED_WINDOWS),
            previous: BTreeMap::new(),
            last_second: None,
            streak: 0,
            pending: None,
            written: 0,
            automatic_used: 0,
            manual_used: 0,
            last_automatic: None,
            sample_micros: VecDeque::with_capacity(RETAINED_WINDOWS),
            early_slices: None,
        };
        thread::Builder::new()
            .name("mmorpg-diagnostics".into())
            .spawn(move || worker.run(&receiver))?;
        Ok(Arc::new(Self {
            host,
            shared,
            marks: Mutex::new(sender),
            stopped: Mutex::new(None),
            stop_sent: std::sync::atomic::AtomicBool::new(false),
        }))
    }

    /// Attaches the zone's gameplay counters to `adapter` and returns the runtime scope
    /// to measure its `MatchRuntime` with. A zone resumed later reuses its scope.
    pub fn instrument(
        &self,
        zone: ZoneId,
        adapter: &mut ZoneGameServerAdapter,
        ops: Option<Arc<crate::operations::ZoneOps>>,
    ) -> RuntimeMeasurements {
        let mut shared = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        let entry = match shared.zones.iter().position(|entry| entry.zone == zone) {
            Some(index) => &mut shared.zones[index],
            None => {
                shared.zones.push(Zone {
                    zone,
                    measurements: self.host.match_scope(),
                    work: Arc::new(ZoneDiagnostics::default()),
                    ops: None,
                });
                shared.zones.last_mut().expect("just pushed")
            }
        };
        if ops.is_some() {
            entry.ops = ops;
        }
        adapter.attach_diagnostics(Arc::clone(&entry.work));
        entry.measurements.clone()
    }

    /// The operator's manual mark, with an optional label token.
    pub async fn mark(&self, label: Option<String>) -> Value {
        let (reply, answer) = tokio::sync::oneshot::channel();
        let sent = self
            .marks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .send(Message::Mark(label, reply));
        if sent.is_err() {
            return json!({ "accepted": false, "reason": "the diagnostics worker has stopped" });
        }
        answer.await.unwrap_or_else(
            |_| json!({ "accepted": false, "reason": "the diagnostics worker has stopped" }),
        )
    }

    /// Gives the worker each zone's journal for the replay slices of later captures (with
    /// `MMORPG_DIAGNOSTICS_REPLAY=1`). The source runs on the worker, never the tick.
    pub fn attach_journals(&self, source: JournalSource) {
        self.shared
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .journals = Some(Arc::new(source));
    }

    /// The host starts stopping, its zones still served: a capture in progress takes its
    /// replay slices now, before the zones retire, and no new capture starts. Cheap and
    /// idempotent; [`Diagnostics::shutdown`] waits for the bundle.
    pub fn begin_stop(&self) {
        if self
            .stop_sent
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return;
        }
        let (reply, answer) = tokio::sync::oneshot::channel();
        let sent = self
            .marks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .send(Message::Stop(reply));
        if sent.is_ok() {
            *self.stopped.lock().unwrap_or_else(|p| p.into_inner()) = Some(answer);
        }
    }

    /// The host has stopped serving: a capture in progress finishes its post-trigger
    /// period and is written before this returns; new marks are refused meanwhile.
    pub async fn shutdown(&self) {
        self.begin_stop();
        let answer = self
            .stopped
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(answer) = answer {
            // The post-trigger period, then perf's bounded report and the bundle.
            let limit = Duration::from_millis(u64::from(POST_TRIGGER_MS)) + SHUTDOWN_SLACK;
            match tokio::time::timeout(limit, answer).await {
                Ok(Ok(answer)) => {
                    if answer["finished"] == true {
                        eprintln!("diagnostics: finished the capture in progress before stopping");
                    }
                }
                _ => eprintln!(
                    "diagnostics: the capture in progress did not finish before the host stopped"
                ),
            }
        }
        // The source holds the host; the stopped host needs it no more.
        self.shared
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .journals = None;
    }

    /// What the operator's status shows.
    pub fn status(&self) -> Value {
        self.shared
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .status
            .clone()
    }
}

fn create_private_directory(directory: &Path) -> Result<()> {
    fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// One timing of one second: elapsed and, where measured, thread CPU.
#[derive(Clone, Copy, Debug, Default)]
struct Timing {
    count: u64,
    total_us: u64,
    max_us: u64,
    cpu_us: Option<u64>,
}

/// One sampled second, as the summary keeps it.
#[derive(Clone, Debug, Default)]
struct Second {
    /// Milliseconds since the worker started (monotonic), and the wall clock for
    /// correlating with scenario markers.
    elapsed_ms: u64,
    unix_ms: u64,
    /// The completed game-server window this sample read, if any.
    server_second: Option<u64>,
    timings: BTreeMap<&'static str, Timing>,
    missed_deadlines: u64,
    lagged_publications: u64,
    dropped_snapshot_enqueues: u64,
    durable_failures: u64,
    uncommitted_ticks_max: u64,
    snapshot_backlog_max: u64,
    /// Zone work since the previous sample, all zones together.
    ticks: u64,
    players: u64,
    creature_ai_evaluations: u64,
    creatures_visited: u64,
    physics_moving: u64,
    physics_mover_pairs: u64,
    interest_allocations: u64,
    player_swings: u64,
    player_casts: u64,
    projectiles_advanced: u64,
    damage_applications: u64,
    projections: u64,
    interest_candidates: u64,
    peak_local_density: u64,
    entity_records: u64,
    projection_bytes: u64,
    /// The process, from runtime-profiler's window.
    process_cpu_ticks: Option<u64>,
    rss_kib: Option<u64>,
    /// The rules this second broke.
    anomalies: Vec<&'static str>,
}

impl Second {
    fn timing(&self, name: &str) -> Timing {
        self.timings.get(name).copied().unwrap_or_default()
    }

    fn profiler_counters(&self) -> [u64; 16] {
        let tick = self.timing("SimulationTick");
        [
            self.ticks,
            self.players,
            self.missed_deadlines,
            tick.total_us,
            tick.cpu_us.unwrap_or(0),
            tick.max_us,
            self.timing("SchedulerLag").max_us,
            self.timing("RuntimeLockWait").total_us,
            self.timing("CommitElapsed").max_us,
            self.timing("CommitBackpressure").total_us,
            self.uncommitted_ticks_max,
            self.timing("PlayerProjection").total_us,
            self.timing("TransportEnqueue").total_us,
            self.creature_ai_evaluations,
            self.peak_local_density,
            self.projection_bytes,
        ]
    }

    /// The advisory rules: what makes this second anomalous.
    fn classify(&mut self) {
        let tick = self.timing("SimulationTick");
        if self.ticks > 0 && self.missed_deadlines * 10 >= u64::from(mmorpg_core::TICK_HZ) {
            self.anomalies.push("missed-deadlines");
        }
        if tick.max_us > TICK_PERIOD_US {
            self.anomalies.push("slow-tick");
        }
        if self.timing("CommitElapsed").max_us >= 250_000
            || self.timing("CommitBackpressure").total_us >= 100_000
        {
            self.anomalies.push("slow-commit");
        }
        if self.players > 0 && self.ticks == 0 {
            self.anomalies.push("stalled");
        }
    }

    fn to_json(&self) -> Value {
        let timings: serde_json::Map<String, Value> = self
            .timings
            .iter()
            .filter(|(_, timing)| timing.count > 0)
            .map(|(name, timing)| {
                (
                    (*name).to_owned(),
                    json!({
                        "count": timing.count,
                        "totalUs": timing.total_us,
                        "maxUs": timing.max_us,
                        "cpuUs": timing.cpu_us,
                    }),
                )
            })
            .collect();
        json!({
            "elapsedMs": self.elapsed_ms,
            "unixMs": self.unix_ms,
            "serverSecond": self.server_second,
            "timings": timings,
            "events": {
                "missedDeadlines": self.missed_deadlines,
                "laggedPublications": self.lagged_publications,
                "droppedSnapshotEnqueues": self.dropped_snapshot_enqueues,
                "durableFailures": self.durable_failures,
            },
            "queues": {
                "uncommittedTicksMax": self.uncommitted_ticks_max,
                "snapshotBacklogMax": self.snapshot_backlog_max,
            },
            "zone": {
                "ticks": self.ticks,
                "players": self.players,
                "creatureAiEvaluations": self.creature_ai_evaluations,
                "creaturesVisited": self.creatures_visited,
                "physicsMoving": self.physics_moving,
                "physicsMoverPairs": self.physics_mover_pairs,
                "interestAllocations": self.interest_allocations,
                "combat": {
                    "playerSwings": self.player_swings,
                    "playerCasts": self.player_casts,
                    "projectilesAdvanced": self.projectiles_advanced,
                    "damageApplications": self.damage_applications,
                },
                "projections": self.projections,
                "interestCandidates": self.interest_candidates,
                "peakLocalDensity": self.peak_local_density,
                "entityRecords": self.entity_records,
                "projectionBytes": self.projection_bytes,
            },
            "process": { "cpuTicks": self.process_cpu_ticks, "rssKib": self.rss_kib },
            "anomalies": self.anomalies,
        })
    }
}

fn micros(nanos: u64) -> u64 {
    nanos / 1_000
}

fn timing_name(timing: RuntimeTiming) -> &'static str {
    match timing {
        RuntimeTiming::SimulationTick => "SimulationTick",
        RuntimeTiming::CanonicalSnapshot => "CanonicalSnapshot",
        RuntimeTiming::PlayerProjection => "PlayerProjection",
        RuntimeTiming::Command => "Command",
        RuntimeTiming::Admission => "Admission",
        RuntimeTiming::Reconnect => "Reconnect",
        RuntimeTiming::SchedulerLag => "SchedulerLag",
        RuntimeTiming::RuntimeLockWait => "RuntimeLockWait",
        RuntimeTiming::RuntimeLockHeld => "RuntimeLockHeld",
        RuntimeTiming::SnapshotEncoding => "SnapshotEncoding",
        RuntimeTiming::SnapshotPublication => "SnapshotPublication",
        RuntimeTiming::TransportEnqueue => "TransportEnqueue",
        RuntimeTiming::CheckpointCapture => "CheckpointCapture",
        RuntimeTiming::JournalCapture => "JournalCapture",
        RuntimeTiming::CommitElapsed => "CommitElapsed",
        RuntimeTiming::CommitQueueAge => "CommitQueueAge",
        RuntimeTiming::CommitBackpressure => "CommitBackpressure",
        RuntimeTiming::ControlQueueWait => "ControlQueueWait",
        _ => "Other",
    }
}

fn server_window(second: &mut Second, window: &RuntimeMeasurementWindow) {
    second.server_second = Some(window.second);
    for timing in RuntimeTiming::ALL {
        let elapsed = window.timing(timing);
        let cpu = window.cpu(timing);
        second.timings.insert(
            timing_name(timing),
            Timing {
                count: elapsed.count,
                total_us: micros(elapsed.total_ns),
                max_us: micros(elapsed.max_ns),
                cpu_us: (cpu.count > 0).then(|| micros(cpu.total_ns)),
            },
        );
    }
    second.missed_deadlines = window.count(RuntimeCounter::MissedDeadlines);
    second.lagged_publications = window.count(RuntimeCounter::LaggedPublications);
    second.dropped_snapshot_enqueues = window.count(RuntimeCounter::DroppedSnapshotEnqueues);
    second.durable_failures = window.count(RuntimeCounter::DurableFailures);
    second.uncommitted_ticks_max = window.queue(RuntimeQueue::UncommittedTicks).max;
    second.snapshot_backlog_max = window.queue(RuntimeQueue::SnapshotPublications).max;
}

struct Pending {
    trigger: Trigger,
    reasons: Vec<&'static str>,
    label: Option<String>,
    triggered_elapsed_ms: u64,
    triggered_unix_ms: u64,
    zones: Value,
}

struct Worker {
    config: DiagnosticsConfig,
    host: RuntimeMeasurements,
    origin: Instant,
    capture: LiveCapture<'static>,
    shared: Arc<Mutex<Shared>>,
    history: VecDeque<Second>,
    previous: BTreeMap<u32, super::ZoneWorkTotals>,
    last_second: Option<u64>,
    streak: usize,
    pending: Option<Pending>,
    written: u32,
    automatic_used: u32,
    manual_used: u32,
    last_automatic: Option<Instant>,
    sample_micros: VecDeque<u64>,
    /// Replay slices a stopping host took for the capture in progress.
    early_slices: Option<Value>,
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

impl Worker {
    fn run(&mut self, marks: &mpsc::Receiver<Message>) {
        let mut next = Instant::now() + INTERVAL;
        let mut stopping: Option<(MarkReply, bool)> = None;
        loop {
            match marks.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Message::Mark(label, reply)) => {
                    let answer = if stopping.is_some() {
                        json!({ "accepted": false, "reason": "the host is stopping" })
                    } else {
                        self.trigger(Trigger::Manual, Vec::new(), label)
                    };
                    let _ = reply.send(answer);
                }
                Ok(Message::Stop(reply)) => {
                    // No automatic capture starts while the zones wind down.
                    self.config.automatic = false;
                    // A capture in progress takes its slices while the zones still serve.
                    if let Some(pending) = &self.pending {
                        let name = format!(
                            "incident-{:03}-{}",
                            self.written + 1,
                            trigger_name(pending.trigger)
                        );
                        self.early_slices = Some(self.write_slices(&name));
                    }
                    stopping = Some((reply, self.pending.is_some()));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.pending.is_none()
                && let Some((reply, finished)) = stopping.take()
            {
                self.publish_status();
                let _ = reply.send(json!({ "finished": finished, "incidents": self.written }));
                return;
            }
            if Instant::now() >= next {
                let started = Instant::now();
                self.sample();
                self.note_cost(started.elapsed());
                self.finish();
                self.publish_status();
                next += INTERVAL;
                // A late worker skips windows instead of sampling in a burst.
                while next <= Instant::now() {
                    next += INTERVAL;
                }
            }
        }
    }

    fn sample(&mut self) {
        let elapsed = self.origin.elapsed();
        let mut second = Second {
            elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            unix_ms: unix_ms(),
            ..Second::default()
        };
        // game-server's clock started just before this worker's, so its window of the second
        // that just ended is complete, and covers what the zone counters added since the last sample.
        let current = elapsed.as_secs();
        if let Some(window) = self
            .host
            .snapshot()
            .into_iter()
            .rev()
            .find(|window| window.second < current)
            .filter(|window| self.last_second.is_none_or(|last| window.second > last))
        {
            self.last_second = Some(window.second);
            server_window(&mut second, &window);
        }
        let zones: Vec<(u32, super::ZoneWorkTotals)> = self
            .shared
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .zones
            .iter()
            .map(|zone| (zone.zone.get(), zone.work.read()))
            .collect();
        for (zone, totals) in zones {
            let before = self.previous.insert(zone, totals).unwrap_or_default();
            let delta = |now: u64, then: u64| now.saturating_sub(then);
            second.ticks += delta(totals.ticks, before.ticks);
            second.players += totals.players;
            second.creature_ai_evaluations += delta(
                totals.creature_ai_evaluations,
                before.creature_ai_evaluations,
            );
            second.creatures_visited += delta(totals.creatures_visited, before.creatures_visited);
            second.physics_moving += delta(totals.physics_moving, before.physics_moving);
            second.physics_mover_pairs +=
                delta(totals.physics_mover_pairs, before.physics_mover_pairs);
            second.interest_allocations +=
                delta(totals.interest_allocations, before.interest_allocations);
            second.player_swings += delta(totals.player_swings, before.player_swings);
            second.player_casts += delta(totals.player_casts, before.player_casts);
            second.projectiles_advanced +=
                delta(totals.projectiles_advanced, before.projectiles_advanced);
            second.damage_applications +=
                delta(totals.damage_applications, before.damage_applications);
            second.projections += delta(totals.projections, before.projections);
            second.interest_candidates +=
                delta(totals.interest_candidates, before.interest_candidates);
            second.peak_local_density = second.peak_local_density.max(totals.peak_relevant);
            second.entity_records += delta(totals.entity_records, before.entity_records);
            second.projection_bytes += delta(totals.projection_bytes, before.projection_bytes);
        }
        second.classify();
        match self.capture.sample(&second.profiler_counters()) {
            Ok(Some(window)) => {
                second.process_cpu_ticks =
                    Some(window.process_cpu.user + window.process_cpu.system);
                second.rss_kib = window.rss_kib;
            }
            Ok(None) => {}
            Err(cause) => eprintln!("diagnostics: process sample failed: {cause}"),
        }
        self.streak = if second.anomalies.is_empty() {
            0
        } else {
            self.streak + 1
        };
        let reasons = second.anomalies.clone();
        if self.history.len() == RETAINED_WINDOWS {
            self.history.pop_front();
        }
        self.history.push_back(second);
        let cooled = self
            .last_automatic
            .is_none_or(|last| last.elapsed() >= Duration::from_millis(u64::from(COOLDOWN_MS)));
        if self.config.automatic && cooled && self.streak >= SUSTAINED_WINDOWS {
            let answer = self.trigger(Trigger::Caller, reasons, None);
            if answer["accepted"] == true {
                eprintln!("diagnostics: sustained anomaly, capturing ({answer})");
            }
        }
    }

    fn trigger(
        &mut self,
        trigger: Trigger,
        reasons: Vec<&'static str>,
        label: Option<String>,
    ) -> Value {
        let (used, quota) = match trigger {
            Trigger::Manual => (self.manual_used, MAX_MANUAL),
            Trigger::Caller => (self.automatic_used, MAX_AUTOMATIC),
        };
        if used >= quota {
            return json!({ "accepted": false, "reason": "quota", "quota": quota });
        }
        match self.capture.trigger(trigger) {
            TriggerDecision::Started => {}
            TriggerDecision::InProgress => {
                return json!({ "accepted": false, "reason": "a capture is in progress" });
            }
            TriggerDecision::CoolingDown => {
                return json!({ "accepted": false, "reason": "cooling down", "cooldownMs": PROFILER_COOLDOWN_MS });
            }
        }
        match trigger {
            Trigger::Manual => self.manual_used += 1,
            Trigger::Caller => {
                self.automatic_used += 1;
                self.last_automatic = Some(Instant::now());
            }
        }
        self.streak = 0;
        let zones = self.zone_positions();
        self.pending = Some(Pending {
            trigger,
            reasons,
            label,
            triggered_elapsed_ms: u64::try_from(self.origin.elapsed().as_millis())
                .unwrap_or(u64::MAX),
            triggered_unix_ms: unix_ms(),
            zones,
        });
        json!({
            "accepted": true,
            "postTriggerMs": POST_TRIGGER_MS,
            "incident": format!("incident-{:03}-{}", self.written + 1, trigger_name(trigger)),
        })
    }

    /// Each zone's durable position at the trigger: where the deterministic part of a
    /// reproduction starts.
    fn zone_positions(&self) -> Value {
        let shared = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        Value::Array(
            shared
                .zones
                .iter()
                .map(|zone| {
                    let ops = zone.ops.as_ref();
                    json!({
                        "zone": zone.zone.get(),
                        "epoch": ops.map(|ops| ops.epoch()),
                        "committedTick": ops.map(|ops| ops.committed_tick()),
                    })
                })
                .collect(),
        )
    }

    fn finish(&mut self) {
        let Some(result) = self.capture.take_finished() else {
            return;
        };
        let Some(pending) = self.pending.take() else {
            return;
        };
        self.written += 1;
        let name = format!(
            "incident-{:03}-{}",
            self.written,
            trigger_name(pending.trigger)
        );
        let slices = match self.early_slices.take() {
            Some(slices) => slices,
            None => self.write_slices(&name),
        };
        match self.write(&name, &result, &pending, slices) {
            Ok(directory) => eprintln!("diagnostics: wrote {}", directory.display()),
            Err(cause) => eprintln!("diagnostics: {name} not written: {cause}"),
        }
    }

    fn write(
        &self,
        name: &str,
        result: &LiveCaptureResult,
        pending: &Pending,
        slices: Value,
    ) -> Result<PathBuf> {
        let directory = self.config.directory.join(name);
        fs::create_dir(&directory)?;
        let reproduction = self.reproduction(pending, slices);
        let reproduction_digest: [u8; 32] =
            Sha256::digest(serde_json::to_vec(&reproduction)?).into();
        let profile = directory.join("profile");
        result
            .write_bundle(&profile, Some(reproduction_digest))
            .map_err(|cause| format!("profiler bundle: {cause}"))?;
        let reference = runtime_profiler::build_agent_evidence_reference(
            &profile,
            format!("local/mmorpg-{name}"),
        )
        .map_err(|cause| format!("evidence reference: {cause}"))?;
        fs::write(
            directory.join("evidence-reference.json"),
            serde_json::to_vec_pretty(&reference)?,
        )?;
        let manifest = fs::read(profile.join("manifest.json"))?;
        let hotspots = top_hotspots(&profile.join("hotspots.json"));
        let evidence = result.evidence();
        let summary = json!({
            "schema": SUMMARY_SCHEMA,
            "incident": name,
            "trigger": {
                "kind": trigger_name(pending.trigger),
                "reasons": pending.reasons,
                "label": pending.label,
                "elapsedMs": pending.triggered_elapsed_ms,
                "unixMs": pending.triggered_unix_ms,
            },
            "build": build_identity(),
            "config": self.config_json(),
            "profile": {
                "bundle": "profile",
                "manifestSha256": hex(&Sha256::digest(&manifest)),
                "evidenceReference": "evidence-reference.json",
                "counters": PROFILER_COUNTERS,
                "preTriggerWindows": evidence.pre_trigger.len(),
                "postTriggerWindows": evidence.post_trigger.len(),
                "missingWindows": evidence.missing_windows,
                "postTriggerCpuStacks": evidence.post_trigger_cpu,
                "perfLostSamples": evidence.perf_lost_samples,
                "topHotspots": hotspots,
            },
            "attribution": attribute(self.history.iter().cloned().collect(), pending.triggered_elapsed_ms),
            "windows": self.history.iter().map(Second::to_json).collect::<Vec<_>>(),
            "overhead": self.overhead(),
            "reproduction": reproduction,
            "unsupported": [
                "heap and lock profiles (runtime-profiler reports them unsupported)",
                "allocation volume: RSS and its kernel high-water mark only",
                "CPU stacks before the trigger: only post-trigger stacks, and only where perf is permitted",
                "client frame time and input latency: this is the host's view",
                "wire bandwidth: projectionBytes counts encoded projections before transport framing",
                "per-zone attribution of game-server timings: the windows aggregate the host's zones",
            ],
            "privacy": "Numbers, fixed names, zone ids, epochs, ticks, build identities, validated labels and replay slice references only: no player, character or account identity, chat, commands, payloads, replay data, paths, credentials or logs.",
        });
        fs::write(
            directory.join("summary.json"),
            serde_json::to_vec_pretty(&summary)?,
        )?;
        Ok(directory)
    }

    fn config_json(&self) -> Value {
        json!({
            "tickHz": mmorpg_core::TICK_HZ,
            "intervalMs": INTERVAL.as_millis() as u64,
            "preTriggerWindows": PRE_TRIGGER_WINDOWS,
            "postTriggerMs": POST_TRIGGER_MS,
            "cooldownMs": { "capture": PROFILER_COOLDOWN_MS, "automatic": COOLDOWN_MS },
            "sustainedWindows": SUSTAINED_WINDOWS,
            "quotas": { "automatic": MAX_AUTOMATIC, "manual": MAX_MANUAL },
            "automatic": self.config.automatic,
            "cpuStacks": self.config.cpu_stacks,
            "replaySlices": self.config.replay,
            "rules": ANOMALY_RULES.iter().map(|(id, rule)| json!({ "id": id, "rule": rule })).collect::<Vec<_>>(),
            "uncommittedWindowMs": env::var("MMORPG_MAX_UNCOMMITTED_MS").ok().and_then(|value| value.parse::<u64>().ok()),
        })
    }

    fn reproduction(&self, pending: &Pending, slices: Value) -> Value {
        json!({
            "scenario": self.config.scenario,
            "scenarioCommand": self.config.scenario.as_ref().map(|spec| format!("scripts/load-capacity.py --memory-max 8G --out <dir> --runs {spec}")),
            "deterministic": {
                "zones": pending.zones,
                "note": "The zones' durable journals hold the commands from their last checkpoint: recovering a copy of the world (greyhavenctl backup, then an isolated restore) replays that simulation work deterministically. With MMORPG_DIAGNOSTICS_REPLAY=1 the host also writes each zone's journal slice of the capture to replay-private/ beside this bundle, and mmorpg-zone-host --replay replays it with game-server's verifier. Journals and slices are the game's private replay material; neither enters this bundle, which names a slice only by file, ticks, size and SHA-256.",
                "slices": slices,
            },
            "externalConditions": {
                "observed": "process CPU and RSS, durable commit and backpressure times, scheduler lag in the windows",
                "reproducedByReplay": false,
                "note": EXTERNAL_CONDITIONS,
                "injected": "load-capacity.py contention=1, delay or loss in the scenario command repeat them",
            },
        })
    }

    /// With `MMORPG_DIAGNOSTICS_REPLAY=1`, each zone's journal at the capture's end as a
    /// private replay slice in `replay-private/`; the summary keeps only its reference.
    fn write_slices(&self, name: &str) -> Value {
        if !self.config.replay {
            return json!({ "enabled": false, "enable": "MMORPG_DIAGNOSTICS_REPLAY=1, for a locally authorized playtest" });
        }
        let (zones, source) = {
            let shared = self.shared.lock().unwrap_or_else(|p| p.into_inner());
            let zones: Vec<ZoneId> = shared.zones.iter().map(|zone| zone.zone).collect();
            (zones, shared.journals.clone())
        };
        let directory = self.config.directory.join(REPLAY_DIRECTORY);
        let slices: Vec<Value> = zones
            .into_iter()
            .map(|zone| {
                let slice = || -> Result<Value> {
                    let source = source.as_ref().ok_or("the host attached no journals")?;
                    let journal = source(zone)?.ok_or("the zone captures no journal")?;
                    let slice = ReplaySlice::new(zone, journal);
                    let bytes = slice.encode()?;
                    create_private_directory(&directory)?;
                    let file = format!("{name}-zone-{}.slice", zone.get());
                    write_private(&directory.join(&file), &bytes)?;
                    let (from, to) = slice.ticks().unwrap_or_default();
                    Ok(json!({
                        "zone": zone.get(),
                        "file": format!("{REPLAY_DIRECTORY}/{file}"),
                        "fromTick": from,
                        "toTick": to,
                        "records": slice.journal.records().len(),
                        "bytes": bytes.len(),
                        "sha256": hex(&Sha256::digest(&bytes)),
                    }))
                };
                slice().unwrap_or_else(
                    |cause| json!({ "zone": zone.get(), "unavailable": cause.to_string() }),
                )
            })
            .collect();
        json!({
            "enabled": true,
            "slices": slices,
            "replay": "mmorpg-zone-host --replay <diagnostics dir>/<file>",
            "export": "mmorpg-zone-host --replay-export <diagnostics dir>/<file> <out> [--include-chat]",
            "scope": "the zone's last published checkpoint object and every journal row committed after it, read at the end of the post-trigger period (or as the host began to stop): what recovery would replay",
        })
    }

    fn note_cost(&mut self, cost: Duration) {
        if self.sample_micros.len() == RETAINED_WINDOWS {
            self.sample_micros.pop_front();
        }
        self.sample_micros
            .push_back(u64::try_from(cost.as_micros()).unwrap_or(u64::MAX));
    }

    /// The worker's own cost per sample (procfs, game-server windows, zone counters).
    fn overhead(&self) -> Value {
        let mut costs: Vec<u64> = self.sample_micros.iter().copied().collect();
        costs.sort_unstable();
        json!({
            "samples": costs.len(),
            "medianSampleUs": costs.get(costs.len() / 2),
            "maxSampleUs": costs.last(),
            "perTick": "11 relaxed atomic updates per zone tick and 5 per player projection (zone-diagnostics-tick in .performance/contract.json)",
        })
    }

    fn publish_status(&self) {
        let last = self.history.back();
        let status = json!({
            "enabled": true,
            "automatic": self.config.automatic,
            "capturing": self.pending.is_some(),
            "incidents": self.written,
            "remaining": { "automatic": MAX_AUTOMATIC - self.automatic_used, "manual": MAX_MANUAL - self.manual_used },
            "anomalyStreak": self.streak,
            "lastWindow": last.map(Second::to_json),
            "overhead": self.overhead(),
        });
        self.shared.lock().unwrap_or_else(|p| p.into_inner()).status = status;
    }
}

fn trigger_name(trigger: Trigger) -> &'static str {
    match trigger {
        Trigger::Manual => "manual",
        Trigger::Caller => "automatic",
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn build_identity() -> Value {
    json!({
        "package": env!("CARGO_PKG_VERSION"),
        "commit": option_env!("MMORPG_BUILD_COMMIT").unwrap_or("unknown"),
        "protocolId": format!("{:08x}", mmorpg_protocol::PROTOCOL_ID),
        "greyhavenContentRevision": format!("{:016x}", mmorpg_core::content_for_zone(ZoneId::new(1)).revision()),
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
    })
}

/// The ten heaviest post-trigger symbols, without source paths or modules.
fn top_hotspots(path: &Path) -> Value {
    let Ok(bytes) = fs::read(path) else {
        return Value::Null;
    };
    let Ok(document) = serde_json::from_slice::<Value>(&bytes) else {
        return Value::Null;
    };
    let total = document["total_weight"].as_u64().unwrap_or(0).max(1);
    Value::Array(
        document["hotspots"]
            .as_array()
            .map(|hotspots| {
                hotspots
                    .iter()
                    .take(10)
                    .map(|hotspot| {
                        let weight = hotspot["weight"].as_u64().unwrap_or(0);
                        json!({
                            "symbol": hotspot["symbol"],
                            "samples": hotspot["samples"],
                            "share": (weight as f64 / total as f64 * 1000.0).round() / 1000.0,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
    )
}

/// Which server timing grew in the incident against the earlier baseline, and whether it
/// was CPU work or waiting. Says "uncertain" when nothing stands out or no baseline exists.
fn attribute(history: Vec<Second>, triggered_ms: u64) -> Value {
    // The incident: the trigger's sustained windows and the post-trigger period.
    let lookback = (SUSTAINED_WINDOWS as u64 + 1) * INTERVAL.as_millis() as u64;
    let (incident, baseline): (Vec<&Second>, Vec<&Second>) = history
        .iter()
        .filter(|second| second.server_second.is_some() || second.ticks > 0 || second.players > 0)
        .partition(|second| second.elapsed_ms + lookback >= triggered_ms);
    // The baseline leaves a gap before the incident, so its run-up does not count.
    let gap = 10 * INTERVAL.as_millis() as u64;
    let baseline: Vec<&Second> = baseline
        .into_iter()
        .filter(|second| second.elapsed_ms + lookback + gap < triggered_ms)
        // A baseline is ordinary service: no broken rule, and the zones ticking.
        .filter(|second| second.anomalies.is_empty() && second.ticks > 0)
        .collect();
    let per_second = |seconds: &[&Second], name: &str, cpu: bool| -> Option<f64> {
        if seconds.is_empty() {
            return None;
        }
        let total: u64 = seconds
            .iter()
            .map(|second| {
                let timing = second.timing(name);
                if cpu {
                    timing.cpu_us.unwrap_or(0)
                } else {
                    timing.total_us
                }
            })
            .sum();
        Some(total as f64 / seconds.len() as f64 / 1000.0)
    };
    let mean = |seconds: &[&Second], value: fn(&Second) -> u64| -> Option<f64> {
        (!seconds.is_empty()).then(|| {
            seconds
                .iter()
                .map(|second| value(second) as f64)
                .sum::<f64>()
                / seconds.len() as f64
        })
    };
    let round = |value: Option<f64>| value.map(|value| (value * 100.0).round() / 100.0);
    let mut ranked: Vec<(f64, Value)> = RuntimeTiming::ALL
        .into_iter()
        .map(timing_name)
        // The lock's hold encloses the tick, projections and capture; its queue age is a
        // wait already counted by the commit timings.
        .filter(|name| !matches!(*name, "RuntimeLockHeld" | "CommitQueueAge"))
        .filter_map(|name| {
            let during = per_second(&incident, name, false)?;
            let before = per_second(&baseline, name, false);
            let cpu = per_second(&incident, name, true).filter(|cpu| *cpu > 0.0);
            let growth = during - before.unwrap_or(0.0);
            (during > 0.0).then(|| {
                (
                    growth,
                    json!({
                        "timing": name,
                        "baselineMsPerS": round(before),
                        "incidentMsPerS": round(Some(during)),
                        "incidentCpuMsPerS": round(cpu),
                        "cpuShare": round(cpu.map(|cpu| (cpu / during).min(1.0))),
                    }),
                )
            })
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let workload = json!({
        "players": { "baseline": round(mean(&baseline, |s| s.players)), "incident": round(mean(&incident, |s| s.players)) },
        "peakLocalDensity": { "baseline": round(mean(&baseline, |s| s.peak_local_density)), "incident": round(mean(&incident, |s| s.peak_local_density)) },
        "creatureAiEvaluations": { "baseline": round(mean(&baseline, |s| s.creature_ai_evaluations)), "incident": round(mean(&incident, |s| s.creature_ai_evaluations)) },
        "physicsMoverPairs": { "baseline": round(mean(&baseline, |s| s.physics_mover_pairs)), "incident": round(mean(&incident, |s| s.physics_mover_pairs)) },
        "damageApplications": { "baseline": round(mean(&baseline, |s| s.damage_applications)), "incident": round(mean(&incident, |s| s.damage_applications)) },
        "playerSwingsAndCasts": { "baseline": round(mean(&baseline, |s| s.player_swings + s.player_casts)), "incident": round(mean(&incident, |s| s.player_swings + s.player_casts)) },
        "projectionBytes": { "baseline": round(mean(&baseline, |s| s.projection_bytes)), "incident": round(mean(&incident, |s| s.projection_bytes)) },
        "missedDeadlines": { "baseline": round(mean(&baseline, |s| s.missed_deadlines)), "incident": round(mean(&incident, |s| s.missed_deadlines)) },
    });
    let anomalous = incident.iter().any(|second| !second.anomalies.is_empty());
    let top = ranked.first();
    let verdict = match top {
        None => "uncertain: no server timings in the incident windows".to_owned(),
        Some((_, entry)) if !anomalous => format!(
            "clean: no advisory rule broke in the incident windows (largest growth over the baseline: {})",
            entry["timing"].as_str().unwrap_or("?")
        ),
        Some(_) if baseline.is_empty() => {
            "uncertain: no ordinary baseline before the incident (the host started too recently, or every earlier window broke a rule)".to_owned()
        }
        Some((growth, entry)) if *growth < 5.0 => format!(
            "uncertain: no timing grew by 5 ms per second or more over the baseline (largest: {})",
            entry["timing"].as_str().unwrap_or("?")
        ),
        Some((_, entry)) => {
            let name = entry["timing"].as_str().unwrap_or("?");
            match entry["cpuShare"].as_f64() {
                Some(share) if share >= 0.7 => format!("{name} grew most and was CPU work on its thread"),
                Some(share) if share < 0.3 => format!(
                    "{name} grew most and was mostly waiting, not CPU work: storage, locks or scheduling"
                ),
                Some(_) => format!("{name} grew most, partly CPU work and partly waiting"),
                None => format!(
                    "{name} grew most; it is measured as elapsed time only (an await: storage, network or queueing)"
                ),
            }
        }
    };
    json!({
        "verdict": verdict,
        "incidentWindows": incident.len(),
        "anomalousIncidentWindows": incident.iter().filter(|second| !second.anomalies.is_empty()).count(),
        "baselineWindows": baseline.len(),
        "timings": ranked.into_iter().take(6).map(|(_, entry)| entry).collect::<Vec<_>>(),
        "workload": workload,
        "caveat": "Some game-server timings are nested (a tick's lock hold encloses its simulation; commit backpressure waits on commit elapsed time), so totals overlap. Elapsed includes waiting; CPU is the measuring thread's time where game-server samples it.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn second(elapsed_ms: u64, tick_us: u64, commit_us: u64) -> Second {
        let mut timings = BTreeMap::new();
        timings.insert(
            "SimulationTick",
            Timing {
                count: 60,
                total_us: tick_us,
                max_us: tick_us / 60,
                cpu_us: Some(tick_us),
            },
        );
        timings.insert(
            "CommitElapsed",
            Timing {
                count: 60,
                total_us: commit_us,
                max_us: commit_us / 4,
                cpu_us: None,
            },
        );
        let mut second = Second {
            elapsed_ms,
            server_second: Some(elapsed_ms / 1000),
            timings,
            ticks: 60,
            players: 16,
            ..Second::default()
        };
        second.classify();
        second
    }

    #[test]
    fn a_slow_commit_is_attributed_to_waiting_and_breaks_its_rule() {
        let mut history: Vec<_> = (0..40).map(|s| second(s * 1000, 30_000, 60_000)).collect();
        history.extend((40..45).map(|s| second(s * 1000, 30_000, 2_000_000)));
        assert_eq!(history[42].anomalies, ["slow-commit"]);
        let answer = attribute(history, 44_000);
        assert_eq!(answer["timings"][0]["timing"], "CommitElapsed");
        assert!(
            answer["verdict"]
                .as_str()
                .unwrap()
                .contains("elapsed time only"),
            "{answer}"
        );
    }

    #[test]
    fn flat_windows_are_clean() {
        let history: Vec<_> = (0..40).map(|s| second(s * 1000, 30_000, 60_000)).collect();
        let answer = attribute(history, 39_000);
        assert!(
            answer["verdict"].as_str().unwrap().starts_with("clean"),
            "{answer}"
        );
    }

    #[test]
    fn anomalous_windows_never_form_the_baseline() {
        let mut history: Vec<_> = (0..30)
            .map(|s| second(s * 1000, 30_000, 2_000_000))
            .collect();
        history.extend((30..45).map(|s| second(s * 1000, 30_000, 2_000_000)));
        let answer = attribute(history, 44_000);
        assert_eq!(answer["baselineWindows"], 0);
        assert!(
            answer["verdict"]
                .as_str()
                .unwrap()
                .contains("no ordinary baseline"),
            "{answer}"
        );
    }

    #[test]
    fn labels_are_short_tokens_never_free_text() {
        assert_eq!(
            label("crowd:16@contention=1").unwrap(),
            "crowd:16@contention=1"
        );
        for refused in ["", "two words", "player/Alice", "chat\n", &"x".repeat(65)] {
            assert!(label(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn a_window_holds_numbers_and_fixed_names_only() {
        let text = second(1000, 30_000, 60_000).to_json().to_string();
        assert!(!text.contains('/') && !text.contains('\\'), "{text}");
        let strings = text.split('"').skip(1).step_by(2);
        for word in strings {
            assert!(
                word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                "{word}"
            );
        }
    }

    #[test]
    fn a_capture_in_progress_is_finished_when_the_host_stops() {
        let directory = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(DiagnosticsConfig {
            directory: directory.path().to_path_buf(),
            automatic: false,
            cpu_stacks: false,
            scenario: None,
            replay: true,
        })
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let answer = diagnostics.mark(Some("stopping".into())).await;
            assert_eq!(answer["accepted"], true, "{answer}");
            // The host stops at once, well inside the post-trigger period.
            diagnostics.shutdown().await;
            let refused = diagnostics.mark(None).await;
            assert_eq!(refused["accepted"], false);
        });
        let summary: Value = serde_json::from_slice(
            &fs::read(directory.path().join("incident-001-manual/summary.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(summary["trigger"]["label"], "stopping");
        // No zone, so no slice; the reproduction still says what replay cannot cover.
        assert_eq!(
            summary["reproduction"]["deterministic"]["slices"]["enabled"],
            true
        );
        assert_eq!(
            summary["reproduction"]["externalConditions"]["reproducedByReplay"],
            false
        );
    }
}
