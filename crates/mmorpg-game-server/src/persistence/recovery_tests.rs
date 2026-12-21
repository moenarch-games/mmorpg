//! Hot zone state and crash recovery under ADR 0023's crash-loss policies (#1548).
//!
//! A Greyhaven zone runs on its storage worker with a long checkpoint interval, so the
//! snapshots are the ones a test takes. A warden kills a weakened creature for a committed
//! experience grant. A crash drops the worker and the runtime without a final snapshot; the
//! coordinator retires the epoch and grants the next, whose worker recovers the zone and
//! reconciles every character with the store.
//!
//! Needs `MMORPG_CHARACTERS_POSTGRES_URL` (see [`super::transfer_tests`]); without it the
//! tests do nothing.

use super::hosted::{CrashLoss, HostedPersistence, PersistenceWorker, Startup};
use super::postgres::StreamFence;
use super::transfer_tests::Database;
use super::upgrade_tests::{Coordinator, attack, config};
use super::wal::WalSettings;
use crate::ZoneGameServerAdapter;
use game_server::{
    MatchRuntime, ReconnectToken, ReplayLog, ReplayRecord, SnapshotCommitBatch, SnapshotCommitter,
};
use mmorpg_characters::{Committed, PostgresEntries};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, CreatureId, CreatureLife,
    EntityRef, PlayerClass, QuestObjective, RewardKey, Sex, ZoneCommand, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::content_for_zone;
use std::sync::Arc;
use std::time::Duration;

const ZONE: ZoneId = mmorpg_greyhaven::GREYHAVEN_ZONE;
const SEED: u64 = 0x1548_0000_0000_5eed;
const GRACE: u64 = 30;
/// How long a statement, or the WAL writer's work after a snapshot, may take before a test
/// fails: a liveness ceiling for a loaded machine, never a measure of correctness (#1610).
const PATIENCE: Duration = Duration::from_secs(60);

/// One durable Greyhaven zone, its database and its weakened creature.
struct World {
    live: MatchRuntime<ZoneGameServerAdapter>,
    service: Arc<HostedPersistence>,
    worker: Option<PersistenceWorker>,
    fence: StreamFence,
    coordinator: Coordinator,
    crash_loss: CrashLoss,
    checkpoints: std::path::PathBuf,
    /// The host machine's local write-ahead log under `wal`; a test may move the zone to
    /// another machine's by changing it.
    wal: std::path::PathBuf,
    /// `selective`'s transient interval (ticks).
    transient: u64,
    /// The live zone's handoff exchange, when the zone lets travellers leave by waystone.
    handoffs: Option<crate::HandoffChannel>,
    creature: CreatureId,
    at: [i32; 3],
    handle: tokio::runtime::Runtime,
    database: Database,
}

/// A session of the test's, by its reconnect token.
#[derive(Clone, Copy)]
struct Session {
    player: u32,
    epoch: u32,
    token: u8,
    sequence: u32,
}

impl World {
    fn new(crash_loss: CrashLoss, name: &str) -> Option<Self> {
        // Transient state with every batch, so a crash loses none of it.
        Self::with_transient(crash_loss, name, 1)
    }

    fn with_transient(crash_loss: CrashLoss, name: &str, transient: u64) -> Option<Self> {
        Self::build(crash_loss, name, transient, false, false)
    }

    /// As [`Self::new`], with waystone departures: a warden that joins beside the creature
    /// stands within reach of Greyhaven's waystone and can freeze for a handoff.
    fn with_handoffs(crash_loss: CrashLoss, name: &str) -> Option<Self> {
        Self::build(crash_loss, name, 1, true, false)
    }

    /// As [`Self::new`], recording the accepted inputs for diagnostics replay slices
    /// (`MMORPG_DIAGNOSTICS_REPLAY=1`, #1583).
    fn recording(crash_loss: CrashLoss, name: &str) -> Option<Self> {
        Self::build(crash_loss, name, 1, false, true)
    }

    fn build(
        crash_loss: CrashLoss,
        name: &str,
        transient: u64,
        handoffs: bool,
        replay_recording: bool,
    ) -> Option<Self> {
        let database = Database::create()?;
        let mut coordinator = Coordinator(mmorpg_postgres::connect(&database.url).unwrap());
        let fence = coordinator.grant(ZONE, "recovery", 0);
        let content = content_for_zone(ZONE);
        let mut adapter =
            ZoneGameServerAdapter::with_world_seed(ZONE, Arc::clone(&content), SEED).unwrap();
        adapter
            .zone_mut()
            .enable_reward_tracking(
                mmorpg_core::DEFAULT_MAX_KNOWN_RECEIPTS,
                mmorpg_core::DEFAULT_MAX_TICK_GRANTS,
            )
            .unwrap();
        // A kill quest's creature (out in the open, beside Greyhaven's waystone), weakened to
        // fall to one blow.
        let template = content
            .quests()
            .iter()
            .flat_map(|quest| &quest.objectives)
            .find_map(|objective| match objective {
                QuestObjective::Kill { template, .. } => Some(*template),
                _ => None,
            })
            .expect("Greyhaven has a kill quest");
        let spawn = content
            .creature_spawns()
            .iter()
            .find(|spawn| spawn.template == template)
            .expect("the quest's creature spawns")
            .id;
        let mut state = adapter.zone().snapshot().unwrap();
        let creature = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == spawn)
            .unwrap();
        creature.health = 1;
        let handoffs = handoffs.then(crate::HandoffChannel::default);
        let (id, at) = (creature.creature_id, creature.position);
        *adapter.zone_mut() = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
        let genesis = MatchRuntime::new_with_replay_capture(adapter, GRACE)
            .checkpoint_replay()
            .unwrap();
        let checkpoints = std::env::temp_dir().join(format!(
            "mmorpg-recovery-{name}-{}-{}",
            std::process::id(),
            fence.lease.zone_id.get()
        ));
        let _ = std::fs::remove_dir_all(&checkpoints);
        let wal = checkpoints.with_extension("wal");
        let _ = std::fs::remove_dir_all(&wal);
        let handle = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let mut config = Self::config(
            &database.url,
            fence.clone(),
            &checkpoints,
            &wal,
            crash_loss,
            transient,
            Startup::Bootstrap(genesis),
        );
        config.handoffs = handoffs.is_some();
        config.replay_recording = replay_recording;
        let (service, ready, worker) = handle.block_on(HostedPersistence::start(config)).unwrap();
        let live =
            MatchRuntime::restore_from_recovery(Self::live_adapter(handoffs.as_ref()), ready)
                .unwrap();
        Some(Self {
            live,
            service,
            worker: Some(worker),
            fence,
            coordinator,
            crash_loss,
            transient,
            handoffs,
            checkpoints,
            wal,
            creature: id,
            at: [at[0] as i32, at[1] as i32, at[2] as i32],
            handle,
            database,
        })
    }

    /// The live host's adapter, with the zone's handoff exchange when it has one.
    fn live_adapter(handoffs: Option<&crate::HandoffChannel>) -> ZoneGameServerAdapter {
        let mut adapter =
            ZoneGameServerAdapter::with_content(ZONE, content_for_zone(ZONE)).unwrap();
        if let Some(channel) = handoffs {
            adapter.attach_handoffs(channel.clone());
        }
        adapter
    }

    fn config(
        url: &str,
        fence: StreamFence,
        checkpoints: &std::path::Path,
        wal: &std::path::Path,
        crash_loss: CrashLoss,
        transient: u64,
        startup: Startup,
    ) -> super::hosted::HostedPersistenceConfig {
        let mut config = config(url, fence, checkpoints, startup);
        config.database_timeout = PATIENCE;
        config.checkpoint_limits.timeout = PATIENCE;
        // Only the snapshots a test takes.
        config.checkpoint_interval_ticks = 1_000_000;
        config.crash_loss = crash_loss;
        config.wal = crash_loss.logs().then(|| WalSettings {
            dir: wal.to_owned(),
            sync: Duration::from_millis(10),
            transient_ticks: transient,
        });
        config
    }

    /// One tick committed as the live host's pipeline commits it: the batch's journal holds
    /// the records after the baseline its runtime was rebased onto at the last commit.
    fn tick(&mut self) {
        let snapshot = self.live.advance_tick().unwrap();
        let journal = after_baseline(self.live.replay_log().unwrap());
        let checkpoint = self.live.checkpoint_replay().unwrap();
        self.handle
            .block_on(self.service.commit(&SnapshotCommitBatch {
                match_id: crate::zone_match_id(ZONE).unwrap(),
                snapshot,
                journal,
                checkpoint,
            }))
            .unwrap();
    }

    fn ticks(&mut self, count: usize) {
        for _ in 0..count {
            self.tick();
        }
    }

    /// A new session claims `name`: a fresh warden beside the creature, or the store's.
    fn join(
        &mut self,
        name: &str,
        token: u8,
    ) -> (Session, Option<CharacterRecord>, Vec<RewardKey>) {
        let lease = self.live.admit(ReconnectToken([token; 16])).unwrap();
        let id = CharacterId::new(name).unwrap();
        let claimed = self
            .handle
            .block_on(self.service.claim(id.clone(), lease.player_id))
            .unwrap()
            .unwrap();
        let stored = claimed.acquired.record.clone();
        let record = stored.clone().unwrap_or_else(|| {
            let mut scratch = ZoneSimulation::with_content(ZONE, content_for_zone(ZONE)).unwrap();
            scratch
                .create_character(
                    1,
                    ClassChoice {
                        class: PlayerClass::Warden,
                        sex: Sex::Female,
                    },
                )
                .unwrap();
            let mut record = scratch.capture_character(1, id).unwrap();
            record.location = self.beside_creature();
            if self.handoffs.is_some() {
                record.location = self.at_waystone();
                // Greyhaven's stone and one in another zone, to travel to.
                record.waystones = mmorpg_core::WaystoneSet::from_ids([
                    content_for_zone(ZONE).waystones()[0],
                    mmorpg_greyhaven::SEAM_TEST_WEST,
                ])
                .unwrap();
            }
            record
        });
        let receipts = claimed.receipts.clone();
        for key in claimed.receipts {
            self.live
                .submit_host_input(
                    lease.player_id,
                    &ZoneGameServerAdapter::reward_receipt_input(key).unwrap(),
                )
                .unwrap();
        }
        self.live
            .submit_host_input(
                lease.player_id,
                &ZoneGameServerAdapter::character_admission_input(&record).unwrap(),
            )
            .unwrap();
        self.tick();
        let session = Session {
            player: lease.player_id,
            epoch: lease.connection_epoch,
            token,
            sequence: 0,
        };
        assert!(
            self.handle
                .block_on(
                    self.service
                        .admitted(session.player, CharacterId::new(name).unwrap())
                )
                .unwrap(),
            "the batch shows the character live"
        );
        (session, stored, receipts)
    }

    fn command(&mut self, session: &mut Session, command: ZoneCommand) {
        session.sequence += 1;
        self.live
            .submit_command(
                session.player,
                session.epoch,
                session.sequence,
                &mmorpg_protocol::encode_command(command),
            )
            .unwrap();
    }

    fn creature_dead(&self) -> bool {
        self.live
            .simulation()
            .zone()
            .snapshot()
            .unwrap()
            .creatures
            .iter()
            .any(|creature| {
                creature.creature_id == self.creature
                    && matches!(creature.life, CreatureLife::Corpse { .. })
            })
    }

    /// `session` strikes the creature until it falls; its kill is an experience grant.
    fn kill(&mut self, session: &mut Session) {
        let target = EntityRef::Creature(self.creature);
        self.command(session, ZoneCommand::SelectTarget(Some(target)));
        for _ in 0..600 {
            let command = attack(self.live.simulation().zone(), session.player, target);
            self.command(session, command);
            self.tick();
            if self.creature_dead() {
                self.ticks(3);
                return;
            }
        }
        panic!("the warden did not kill the creature");
    }

    /// Moves `session`'s character to `location` through a trusted, recorded readmission of
    /// its own record (the creature and the waystone stand far apart), and ticks.
    fn relocate(&mut self, session: &Session, name: &str, location: CharacterLocation) {
        let mut record = self.record(session, name);
        record.location = location;
        self.live
            .submit_host_input(
                session.player,
                &ZoneGameServerAdapter::readmission_input(&record).unwrap(),
            )
            .unwrap();
        self.ticks(3);
    }

    /// Where a traveller to Greyhaven's waystone arrives, far from the creature.
    fn at_waystone(&self) -> CharacterLocation {
        let stone = mmorpg_core::waystone(content_for_zone(ZONE).waystones()[0]).unwrap();
        self.live.simulation().zone().waystone_arrival(stone)
    }

    /// Beside the creature, where a warden joins (with handoffs, at the waystone instead).
    fn beside_creature(&self) -> CharacterLocation {
        CharacterLocation {
            zone_id: ZONE,
            position: [self.at[0] + 90, self.at[1], self.at[2]],
            facing: 0,
        }
    }

    fn record(&self, session: &Session, name: &str) -> CharacterRecord {
        self.live
            .simulation()
            .zone()
            .capture_character(session.player, CharacterId::new(name).unwrap())
            .unwrap()
    }

    fn snapshot(&self) {
        self.handle.block_on(self.service.checkpoint()).unwrap();
    }

    /// The host dies: worker and runtime go without a final snapshot. The next epoch's
    /// worker recovers the zone; the sessions the reconciliation ends leave at its first
    /// tick, after the world receipts are loaded.
    fn crash_and_recover(&mut self) -> super::hosted::Recovered {
        self.crash();
        self.recover()
    }

    /// The host dies. Under `wal` its log holds every batch the worker took: a killed process
    /// leaves what it wrote in the page cache. The dead worker's threads have stopped when
    /// this returns, as a killed process's have, so it touches no file after the crash.
    fn crash(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.crash();
        }
    }

    /// The next epoch's worker recovers the zone; see [`Self::crash_and_recover`].
    fn recover(&mut self) -> super::hosted::Recovered {
        self.coordinator.retire(&self.fence);
        let fence = self
            .coordinator
            .grant(ZONE, "recovery", self.fence.lease.epoch);
        let mut config = Self::config(
            &self.database.url,
            fence.clone(),
            &self.checkpoints,
            &self.wal,
            self.crash_loss,
            self.transient,
            Startup::Recover,
        );
        config.handoffs = self.handoffs.is_some();
        let (service, image, worker) = self
            .handle
            .block_on(HostedPersistence::start(config))
            .unwrap();
        let recovered = service.recovered().clone();
        // The host's exchange went with it.
        if let Some(channel) = &mut self.handoffs {
            *channel = crate::HandoffChannel::default();
        }
        let mut adapter = Self::live_adapter(self.handoffs.as_ref());
        adapter.end_sessions_on_recovery(&recovered.departures);
        self.live = MatchRuntime::restore_from_recovery(adapter, image).unwrap();
        recovered.load_world_receipts(&mut self.live).unwrap();
        self.fence = fence;
        self.service = service;
        self.worker = Some(worker);
        recovered
    }

    /// A recovered session's client reconnects with its token.
    fn reconnect(&mut self, session: &mut Session) {
        let lease = self
            .live
            .reconnect(
                ReconnectToken([session.token; 16]),
                ReconnectToken([session.token.wrapping_add(100); 16]),
            )
            .unwrap();
        session.epoch = lease.connection_epoch;
        session.token = session.token.wrapping_add(100);
    }

    fn entry(&self, name: &str) -> Option<Committed> {
        let id = CharacterId::new(name).unwrap();
        PostgresEntries::connect(&self.database.url, PATIENCE)
            .unwrap()
            .transaction(|store| store.committed(&id))
            .unwrap()
    }

    fn grants(&self, name: &str) -> Vec<String> {
        mmorpg_postgres::connect(&self.database.url)
            .unwrap()
            .query(
                "SELECT grant_id FROM mmorpg_persistence.grants WHERE character_id=$1 ORDER BY grant_id",
                &[&name],
            )
            .unwrap()
            .into_iter()
            .map(|row| row.get(0))
            .collect()
    }

    fn kill_grants(&self, name: &str) -> usize {
        self.grants(name)
            .iter()
            .filter(|grant| grant.ends_with("/experience"))
            .count()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.checkpoints);
        let _ = std::fs::remove_dir_all(self.checkpoints.with_extension("wal"));
        let _ = std::fs::remove_dir_all(&self.wal);
    }
}

/// `log` without its leading baseline, as game-server's pipeline hands a batch the records
/// after the baseline its runtime was rebased onto. The replay codec frames each record with
/// its kind, tick and body length after a magic and version.
fn after_baseline(log: &ReplayLog) -> ReplayLog {
    assert!(matches!(
        log.records().first(),
        Some(ReplayRecord::Baseline { .. })
    ));
    let bytes = log.encode().unwrap();
    let header = 4 + 1;
    let length = u32::from_be_bytes(bytes[header + 9..header + 13].try_into().unwrap()) as usize;
    let mut suffix = bytes[..header].to_vec();
    suffix.extend_from_slice(&bytes[header + 13 + length..]);
    let suffix = ReplayLog::decode(&suffix).unwrap();
    assert_eq!(suffix.records(), &log.records()[1..]);
    suffix
}

/// The zone's WAL segments on the machine whose log is `wal`, by file name, with their sizes.
fn segments(wal: &std::path::Path) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut pending = vec![wal.to_owned()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else {
                found.push((
                    entry.file_name().into_string().unwrap(),
                    entry.metadata().unwrap().len(),
                ));
            }
        }
    }
    found.sort();
    found
}

/// The one segment of the zone's log, which every snapshot starts anew.
fn segment(wal: &std::path::Path) -> std::path::PathBuf {
    let mut pending = vec![wal.to_owned()];
    let mut found = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "wal") {
                found.push(path);
            }
        }
    }
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

/// `wal`: a crash loses nothing the log took. Recovery replays the log after the snapshot to
/// the crash's last tick, torn tail aside: the kill and the character created after the
/// snapshot (never written) both continue. The recovering writer snapshots before it serves,
/// which writes the kill's grant exactly once and starts a new segment; the logout carries no
/// second one.
#[test]
fn a_wal_crash_recovers_the_last_logged_tick_and_pays_once() {
    let Some(mut world) = World::new(CrashLoss::Wal, "wal") else {
        return;
    };
    let (mut warden, _, _) = world.join("wal-warden", 16);
    world.ticks(3);
    let before = segment(&world.wal);
    world.snapshot();
    // A snapshot starts a new, empty segment and deletes the old one (on the writer thread,
    // which nothing signals: poll until that segment is gone and its successor alone, with a
    // liveness ceiling only). Until the writer takes the rotation, the old one is alone.
    let started = std::time::Instant::now();
    let mut after_snapshot = segments(&world.wal);
    while (after_snapshot.len() != 1 || before.exists()) && started.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(10));
        after_snapshot = segments(&world.wal);
    }
    assert_eq!(after_snapshot.len(), 1, "{after_snapshot:?}");
    assert_eq!(after_snapshot[0].1, 0, "{after_snapshot:?}");
    let snapshotted = world.entry("wal-warden").unwrap();
    let (late, stored, _) = world.join("wal-late", 17);
    assert!(stored.is_none());
    world.kill(&mut warden);
    world.ticks(2);
    let crashed_at = world.live.current_tick();
    let killed = world.record(&warden, "wal-warden");
    let late_record = world.record(&late, "wal-late");
    assert!(
        (killed.level, killed.experience)
            > (snapshotted.record.level, snapshotted.record.experience)
    );
    // Only the log holds the kill and the late character.
    assert_eq!(world.kill_grants("wal-warden"), 0);
    assert!(world.entry("wal-late").is_none());

    world.crash();
    let path = segment(&world.wal);
    assert!(std::fs::metadata(&path).unwrap().len() > 0);
    // A torn last frame, as a machine crash mid-write leaves it.
    let mut torn = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    std::io::Write::write_all(&mut torn, b"MWAL\0\0\x10\0partial").unwrap();
    drop(torn);
    let recovered = world.recover();
    assert!(recovered.departures.is_empty(), "both characters continue");
    assert_eq!(world.live.current_tick(), crashed_at);
    assert_eq!(world.record(&warden, "wal-warden"), killed);
    assert_eq!(world.record(&late, "wal-late"), late_record);
    assert!(world.creature_dead(), "the kill was replayed");
    // The startup snapshot wrote what the log replayed, the kill's grant once, and replaced
    // the old segment with an empty one.
    assert_eq!(world.entry("wal-warden").unwrap().record, killed);
    assert_eq!(world.entry("wal-late").unwrap().record, late_record);
    assert_eq!(world.kill_grants("wal-warden"), 1);
    let fresh = segments(&world.wal);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].1, 0);
    assert_ne!(segment(&world.wal), path);

    world.reconnect(&mut warden);
    world.ticks(2);
    let left = world.record(&warden, "wal-warden");
    world
        .live
        .submit_host_input(warden.player, &[1, 2])
        .unwrap();
    world.ticks(2);
    let entry = world.entry("wal-warden").unwrap();
    assert_eq!((entry.record, entry.leased_by), (left, None));
    assert_eq!(world.kill_grants("wal-warden"), 1);
}

/// One writer per epoch: once a later writer has served from another machine (no log there,
/// so from the snapshot, which it then replaced with its own), the first writer's log follows
/// a snapshot that is no longer current. Recovery back on the first machine refuses and
/// deletes it, and the kill only that log held is never replayed.
#[test]
fn a_wal_left_by_a_superseded_writer_is_refused() {
    let Some(mut world) = World::new(CrashLoss::Wal, "wal-retired") else {
        return;
    };
    let (mut warden, _, _) = world.join("retired-warden", 18);
    world.ticks(2);
    world.snapshot();
    let snapshotted = world.record(&warden, "retired-warden");
    world.kill(&mut warden);
    let first_machine = world.wal.clone();

    // The zone moves to a machine without the log: it recovers from the snapshot.
    world.crash();
    let stale = segment(&first_machine);
    world.wal = first_machine.with_extension("other");
    let recovered = world.recover();
    assert!(recovered.departures.is_empty());
    assert!(!world.creature_dead(), "no log on this machine");
    assert_eq!(world.record(&warden, "retired-warden"), snapshotted);
    world.reconnect(&mut warden);
    world.ticks(3);
    let served = world.live.current_tick();

    // Back on the first machine, whose log the second writer superseded.
    world.crash();
    let _ = std::fs::remove_dir_all(&world.wal);
    world.wal = first_machine;
    assert!(stale.exists());
    world.recover();
    assert!(!world.creature_dead(), "the superseded log was refused");
    assert!(world.live.current_tick() < served);
    assert!(!stale.exists(), "the refused segment is gone");
    assert_eq!(world.kill_grants("retired-warden"), 0);
}

/// `snapshot`: ticks write nothing; a snapshot writes every in-zone character; a crash rolls
/// the zone back to it, the character continues, and its kill can be earned again exactly
/// once. A retired writer's snapshot is refused and writes nothing.
/// #1583: with diagnostics replay on, the worker records the zone's accepted inputs whatever
/// the crash-loss policy, across a snapshot, and its replay ends in the live zone's state.
/// Without it the worker holds the last batch's baseline alone.
#[test]
fn diagnostics_replay_records_the_accepted_inputs_under_every_policy() {
    for crash_loss in [
        CrashLoss::Selective,
        CrashLoss::Snapshot,
        CrashLoss::Events,
        CrashLoss::Wal,
    ] {
        let name = format!("replay-{crash_loss:?}").to_lowercase();
        let Some(mut world) = World::recording(crash_loss, &name) else {
            return;
        };
        let (mut warden, _, _) = world.join("replay-warden", 21);
        world.ticks(3);
        world.snapshot();
        world.kill(&mut warden);
        let journal = world
            .handle
            .block_on(world.service.replay_journal())
            .unwrap()
            .journal;
        let slice = crate::diagnostics::replay::ReplaySlice::new(ZONE, journal);
        let contents = slice.contents();
        assert_eq!(
            contents.admissions + contents.players_at_baseline,
            1,
            "{crash_loss:?}: {contents:?}"
        );
        assert!(contents.commands > 0, "{crash_loss:?}: {contents:?}");
        let answer = slice.replay().unwrap();
        assert_eq!(
            answer["sameCanonicalState"], true,
            "{crash_loss:?}: {answer:#}"
        );
        assert_eq!(
            answer["finalTick"],
            world.live.snapshot().unwrap().tick,
            "{crash_loss:?}"
        );
    }
    let Some(mut world) = World::new(CrashLoss::Selective, "replay-off") else {
        return;
    };
    let (mut warden, _, _) = world.join("replay-off-warden", 22);
    world.kill(&mut warden);
    let held = world
        .handle
        .block_on(world.service.replay_journal())
        .unwrap();
    assert_eq!(held.journal.records().len(), 1, "a baseline alone");
    assert!(
        held.gap
            .is_some_and(|gap| gap.contains("MMORPG_DIAGNOSTICS_REPLAY"))
    );
}

#[test]
fn a_crash_rolls_back_to_the_last_snapshot_and_the_character_continues() {
    let Some(mut world) = World::new(CrashLoss::Snapshot, "snapshot") else {
        return;
    };
    let (mut warden, stored, _) = world.join("snapshot-warden", 11);
    assert!(stored.is_none());
    world.ticks(5);
    // Hot state: the claim leased the character; no tick wrote it.
    assert!(
        world.entry("snapshot-warden").is_none(),
        "a tick wrote the character"
    );
    world.snapshot();
    let snapshotted = world.record(&warden, "snapshot-warden");
    let entry = world.entry("snapshot-warden").unwrap();
    assert_eq!(entry.record, snapshotted);
    // Its creation (and the discovery of where it stands) commit with the record.
    assert!(
        world
            .grants("snapshot-warden")
            .contains(&"character/snapshot-warden/creation".to_owned())
    );
    world.kill(&mut warden);
    let killed = world.record(&warden, "snapshot-warden");
    assert!((killed.level, killed.experience) > (snapshotted.level, snapshotted.experience));
    // The kill stays in memory until the next snapshot or logout.
    assert_eq!(world.entry("snapshot-warden").unwrap(), entry);
    assert_eq!(world.kill_grants("snapshot-warden"), 0);

    // Fencing: once retired, the old writer's next snapshot is refused and changes nothing.
    world.coordinator.retire(&world.fence);
    world.ticks(1);
    assert!(world.handle.block_on(world.service.checkpoint()).is_err());
    assert_eq!(world.entry("snapshot-warden").unwrap(), entry);
    world.fence = world
        .coordinator
        .grant(ZONE, "recovery", world.fence.lease.epoch);
    // The coordinator granted epoch 2 already; this test's crash retires it like any other.

    let recovered = world.crash_and_recover();
    assert!(recovered.departures.is_empty(), "the warden continues");
    assert_eq!(world.record(&warden, "snapshot-warden"), snapshotted);
    assert!(
        !world.creature_dead(),
        "the zone rolled back to the snapshot"
    );
    world.reconnect(&mut warden);
    world.kill(&mut warden);
    let again = world.record(&warden, "snapshot-warden");
    assert!((again.level, again.experience) > (snapshotted.level, snapshotted.experience));

    // Logout persists exactly what the character last had, with its one kill grant.
    let left = world.record(&warden, "snapshot-warden");
    world
        .live
        .submit_host_input(warden.player, &[1, 2])
        .unwrap();
    world.ticks(2);
    let entry = world.entry("snapshot-warden").unwrap();
    assert_eq!(entry.record, left);
    assert_eq!(entry.leased_by, None);
    assert_eq!(world.kill_grants("snapshot-warden"), 1);
}

/// `events`: a kill writes its record and grant at once; after a crash the store is newer
/// than the snapshot, so the session ends without a write; the next login gets the reward
/// from the store, and the rolled-back creature's kill is never paid twice.
#[test]
fn events_write_rewards_at_once_and_recovery_ends_the_newer_session() {
    let Some(mut world) = World::new(CrashLoss::Events, "events") else {
        return;
    };
    let (mut warden, _, _) = world.join("events-warden", 12);
    world.snapshot();
    let snapshotted = world.entry("events-warden").unwrap();
    world.kill(&mut warden);
    let killed = world.record(&warden, "events-warden");
    let entry = world.entry("events-warden").unwrap();
    assert!(
        entry.revision > snapshotted.revision,
        "the reward was written at once"
    );
    assert_eq!(entry.record.experience, killed.experience);
    assert_eq!(world.kill_grants("events-warden"), 1);

    let recovered = world.crash_and_recover();
    assert_eq!(recovered.departures, vec![warden.player]);
    world.ticks(2);
    assert!(
        world
            .live
            .simulation()
            .character_id(warden.player)
            .is_none(),
        "the recovered session ended"
    );
    assert!(world.handle.block_on(world.service.can_suspend()).unwrap());
    // Ending it wrote nothing.
    assert_eq!(
        world.entry("events-warden").unwrap().revision,
        entry.revision
    );

    // The next login is admitted from the store with the kill's receipt, so the rolled-back
    // creature's kill never pays it again.
    let (again, stored, receipts) = world.join("events-warden", 13);
    assert_eq!(stored.unwrap(), entry.record);
    assert!(
        !world.creature_dead(),
        "the zone rolled back to the snapshot"
    );
    assert!(receipts.iter().any(|key| matches!(
        key,
        RewardKey::KillExperience { creature, .. } if *creature == world.creature
    )));
    world.ticks(3);
    world.snapshot();
    assert_eq!(
        world.record(&again, "events-warden"),
        world.entry("events-warden").unwrap().record
    );
    assert_eq!(world.kill_grants("events-warden"), 1);
}

/// A logout after the snapshot stands: recovery ends that session without a write, and a
/// character still at its snapshot revision continues beside it.
#[test]
fn a_logout_after_the_snapshot_stands_through_a_crash() {
    let Some(mut world) = World::new(CrashLoss::Snapshot, "logout") else {
        return;
    };
    let (leaver, _, _) = world.join("logout-leaver", 14);
    let (stayer, _, _) = world.join("logout-stayer", 15);
    world.ticks(3);
    world.snapshot();
    world.ticks(3);
    let left = world.record(&leaver, "logout-leaver");
    world
        .live
        .submit_host_input(leaver.player, &[1, 2])
        .unwrap();
    world.ticks(2);
    assert!(
        world
            .handle
            .block_on(world.service.released(leaver.player))
            .unwrap()
    );
    let entry = world.entry("logout-leaver").unwrap();
    assert_eq!((entry.record, entry.leased_by), (left, None));

    let recovered = world.crash_and_recover();
    assert_eq!(recovered.departures, vec![leaver.player]);
    world.ticks(2);
    assert!(
        world
            .live
            .simulation()
            .character_id(leaver.player)
            .is_none()
    );
    assert!(
        world
            .live
            .simulation()
            .character_id(stayer.player)
            .is_some()
    );
    assert!(
        world
            .handle
            .block_on(
                world
                    .service
                    .admitted(stayer.player, CharacterId::new("logout-stayer").unwrap())
            )
            .unwrap()
    );
    assert_eq!(world.entry("logout-leaver").unwrap().leased_by, None);
}

/// Makes every directory under `root` read-only, or writable again: a checkpoint store that
/// can still load the last snapshot but refuses a new one.
fn read_only(root: &std::path::Path, read_only: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            }
        }
        let mode = if read_only { 0o555 } else { 0o755 };
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

/// `selective` (the default): a kill's reward reaches only the local log, never the database,
/// until a crash. Recovery restores the world at the snapshot, writes the warden's latest
/// logged record with the kill's grant once, and continues the session from it: the warden
/// keeps the kill, a torn tail aside, and the rolled-back creature cannot pay it again. A
/// second crash before the next write applies nothing twice, and the logout carries no
/// second grant.
#[test]
fn selective_a_crash_mid_reward_keeps_the_reward_once_and_the_session() {
    let Some(mut world) = World::new(CrashLoss::Selective, "selective") else {
        return;
    };
    let (mut warden, _, _) = world.join("selective-warden", 21);
    world.ticks(3);
    world.snapshot();
    let snapshotted = world.entry("selective-warden").unwrap();
    world.kill(&mut warden);
    world.ticks(2);
    let killed = world.record(&warden, "selective-warden");
    assert!(
        (killed.level, killed.experience)
            > (snapshotted.record.level, snapshotted.record.experience)
    );
    // Hot state and the local log only: the database saw nothing since the snapshot.
    assert_eq!(world.entry("selective-warden").unwrap(), snapshotted);
    assert_eq!(world.kill_grants("selective-warden"), 0);

    world.crash();
    let path = segment(&world.wal);
    let mut torn = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    std::io::Write::write_all(&mut torn, b"MWAL\0\0\x10\0partial").unwrap();
    drop(torn);
    let recovered = world.recover();
    assert!(recovered.departures.is_empty(), "the warden continues");
    assert!(
        !world.creature_dead(),
        "the world rolled back to the snapshot"
    );
    assert_eq!(world.record(&warden, "selective-warden"), killed);
    let entry = world.entry("selective-warden").unwrap();
    assert_eq!(
        (entry.revision, &entry.record),
        (snapshotted.revision + 1, &killed)
    );
    assert_eq!(world.kill_grants("selective-warden"), 1);
    // The startup snapshot started a fresh segment for the new writer.
    assert_ne!(segment(&world.wal), path);

    // The creature lives again at the same life; the readmitted warden holds the kill's
    // receipt, so that life can never pay it twice.
    let readmitted = warden;
    world.reconnect(&mut warden);
    world.ticks(2);
    let held = world
        .live
        .simulation()
        .zone()
        .reward_history()
        .and_then(|history| history.players.get(&warden.player).cloned())
        .unwrap_or_default();
    assert!(held.iter().any(|key| matches!(
        key,
        RewardKey::KillExperience { creature, .. } if *creature == world.creature
    )));

    let recovered = world.crash_and_recover();
    assert!(recovered.departures.is_empty());
    assert_eq!(world.kill_grants("selective-warden"), 1);
    // The zone came back at the startup snapshot, before the client reconnected.
    warden.token = readmitted.token;
    world.reconnect(&mut warden);
    world.ticks(2);
    let left = world.record(&warden, "selective-warden");
    assert_eq!(
        (left.level, left.experience, left.copper),
        (killed.level, killed.experience, killed.copper)
    );
    world
        .live
        .submit_host_input(warden.player, &[1, 2])
        .unwrap();
    world.ticks(2);
    let entry = world.entry("selective-warden").unwrap();
    assert_eq!((entry.record, entry.leased_by), (left, None));
    assert_eq!(world.kill_grants("selective-warden"), 1);
}

/// `selective` logs movement only with the transient interval: a crash after walking rolls
/// the warden back to its snapshot position, and its session continues without a write. An
/// important outcome logs the whole latest record, position included.
#[test]
fn selective_movement_waits_for_the_interval_and_outcomes_carry_it() {
    let Some(mut world) = World::with_transient(CrashLoss::Selective, "selective-walk", 1_000_000)
    else {
        return;
    };
    let (mut warden, _, _) = world.join("walk-warden", 22);
    world.ticks(3);
    world.snapshot();
    let snapshotted = world.entry("walk-warden").unwrap();
    for _ in 0..20 {
        world.command(
            &mut warden,
            ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: 0,
            },
        );
        world.tick();
    }
    let walked = world.record(&warden, "walk-warden");
    assert_ne!(walked.location, snapshotted.record.location);

    let recovered = world.crash_and_recover();
    assert!(recovered.departures.is_empty());
    assert_eq!(world.record(&warden, "walk-warden"), snapshotted.record);
    let entry = world.entry("walk-warden").unwrap();
    assert_eq!(
        (entry.revision, &entry.record),
        (snapshotted.revision, &snapshotted.record),
        "nothing was written"
    );

    world.reconnect(&mut warden);
    world.kill(&mut warden);
    world.ticks(2);
    let killed = world.record(&warden, "walk-warden");
    assert!(
        (killed.level, killed.experience)
            > (snapshotted.record.level, snapshotted.record.experience),
        "{killed:?} after {:?}",
        snapshotted.record
    );
    // The kill's batch logged the warden at once; later batches only moved it a little, if
    // at all, so recovery puts it where the kill's last logged record had it.
    let recovered = world.crash_and_recover();
    assert!(recovered.departures.is_empty());
    let restored = world.record(&warden, "walk-warden");
    assert_eq!(
        (restored.level, restored.experience, restored.copper),
        (killed.level, killed.experience, killed.copper)
    );
    assert_ne!(restored.location, snapshotted.record.location);
    assert_eq!(world.kill_grants("walk-warden"), 1);
}

/// A logout after a logged outcome supersedes it: recovery drops the outcome (the store is a
/// revision on, with the logout's record and the grant), ends the stale session without a
/// write, and the grant stays single. A character still at its snapshot continues beside it.
#[test]
fn selective_drops_an_outcome_a_later_logout_superseded() {
    let Some(mut world) = World::new(CrashLoss::Selective, "selective-logout") else {
        return;
    };
    let (mut leaver, _, _) = world.join("selective-leaver", 23);
    let (stayer, _, _) = world.join("selective-stayer", 24);
    world.ticks(3);
    world.snapshot();
    world.kill(&mut leaver);
    let left = world.record(&leaver, "selective-leaver");
    world
        .live
        .submit_host_input(leaver.player, &[1, 2])
        .unwrap();
    world.ticks(2);
    let entry = world.entry("selective-leaver").unwrap();
    assert_eq!((&entry.record, entry.leased_by), (&left, None));
    assert_eq!(world.kill_grants("selective-leaver"), 1);

    let recovered = world.crash_and_recover();
    assert_eq!(recovered.departures, vec![leaver.player]);
    world.ticks(2);
    assert!(
        world
            .live
            .simulation()
            .character_id(leaver.player)
            .is_none()
    );
    assert!(
        world
            .live
            .simulation()
            .character_id(stayer.player)
            .is_some()
    );
    assert_eq!(world.entry("selective-leaver").unwrap(), entry);
    assert_eq!(world.kill_grants("selective-leaver"), 1);
}

/// A crash during recovery itself: the first recovering writer wrote the log's outcome to
/// the store, then could not publish its startup snapshot and never served. The next one
/// finds the store a revision on with exactly the logged record under the failed epoch's
/// lease, takes the outcome as written, and continues the session: one write, one grant.
#[test]
fn selective_recovery_that_dies_after_writing_the_outcome_writes_it_once() {
    let Some(mut world) = World::new(CrashLoss::Selective, "selective-twice") else {
        return;
    };
    let (mut warden, _, _) = world.join("twice-warden", 25);
    world.ticks(3);
    world.snapshot();
    let snapshotted = world.entry("twice-warden").unwrap();
    world.kill(&mut warden);
    world.ticks(2);
    let killed = world.record(&warden, "twice-warden");

    world.crash();
    world.coordinator.retire(&world.fence);
    let failing = world
        .coordinator
        .grant(ZONE, "recovery", world.fence.lease.epoch);
    read_only(&world.checkpoints, true);
    let started = world
        .handle
        .block_on(HostedPersistence::start(World::config(
            &world.database.url,
            failing.clone(),
            &world.checkpoints,
            &world.wal,
            world.crash_loss,
            world.transient,
            Startup::Recover,
        )));
    read_only(&world.checkpoints, false);
    assert!(started.is_err(), "no fresh snapshot, no service");
    let written = world.entry("twice-warden").unwrap();
    assert_eq!(
        (written.revision, &written.record),
        (snapshotted.revision + 1, &killed)
    );
    assert_eq!(world.kill_grants("twice-warden"), 1);

    world.fence = failing;
    let recovered = world.recover();
    assert!(recovered.departures.is_empty(), "the warden continues");
    assert_eq!(world.record(&warden, "twice-warden"), killed);
    let entry = world.entry("twice-warden").unwrap();
    assert_eq!((entry.revision, entry.record), (written.revision, killed));
    assert_eq!(world.kill_grants("twice-warden"), 1);
}

/// A reward the store took mid-session (#1581's review): the warden's kill after the
/// snapshot is logged, then a handoff freeze writes it with its grant and is taken back, and a
/// later outcome follows that write, carrying only what was earned since. Recovery restores
/// the snapshot (the creature alive at the same life) and readmits the warden from that last
/// outcome: it must hold the kill's receipt from the store, so the rolled-back creature never
/// pays it twice (a second grant the store would refuse, fencing the host).
#[test]
fn selective_a_reward_a_cancelled_freeze_wrote_is_not_paid_again() {
    let Some(mut world) = World::with_handoffs(CrashLoss::Selective, "selective-freeze") else {
        return;
    };
    // The warden joins at the waystone, far from the creature, which idles at the snapshot.
    let (mut warden, _, _) = world.join("freeze-warden", 26);
    world.ticks(3);
    world.snapshot();
    let snapshotted = world.entry("freeze-warden").unwrap();
    let beside = world.beside_creature();
    world.relocate(&warden, "freeze-warden", beside);
    world.kill(&mut warden);
    world.ticks(2);
    assert_eq!(world.kill_grants("freeze-warden"), 0, "logged, not written");

    // Back at the waystone, the warden sets off for another zone once out of combat, and
    // freezes.
    let stone = world.at_waystone();
    world.relocate(&warden, "freeze-warden", stone);
    let channel = world.handoffs.clone().unwrap();
    let player = warden.player;
    let due = || channel.departures().iter().any(|due| due.player == player);
    for _ in 0..600 {
        if due() {
            break;
        }
        world.command(
            &mut warden,
            ZoneCommand::UseWaystone {
                waystone: mmorpg_greyhaven::SEAM_TEST_WEST,
            },
        );
        world.tick();
    }
    assert!(due(), "the warden is due to leave");
    let transfer = mmorpg_core::TransferId::new(0x1581).unwrap();
    world
        .live
        .submit_host_input(warden.player, &crate::departures::freeze_input(transfer))
        .unwrap();
    world.tick();
    let frozen = world.entry("freeze-warden").unwrap();
    assert_eq!(frozen.revision, snapshotted.revision + 1);
    assert_eq!(world.kill_grants("freeze-warden"), 1, "the freeze wrote it");
    // The handoff never began: the zone takes the warden back, and it walks on.
    world
        .live
        .submit_host_input(warden.player, &crate::departures::take_back_input(transfer))
        .unwrap();
    world.tick();
    for _ in 0..5 {
        world.command(
            &mut warden,
            ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: 0,
            },
        );
        world.tick();
    }
    let walked = world.record(&warden, "freeze-warden");
    assert_ne!(walked.location, frozen.record.location);
    assert_eq!(world.entry("freeze-warden").unwrap(), frozen);

    let recovered = world.crash_and_recover();
    assert!(recovered.departures.is_empty(), "the warden continues");
    assert!(
        !world.creature_dead(),
        "the world rolled back to the snapshot"
    );
    assert_eq!(world.record(&warden, "freeze-warden"), walked);
    let held = world
        .live
        .simulation()
        .zone()
        .reward_history()
        .and_then(|history| history.players.get(&warden.player).cloned())
        .unwrap_or_default();
    assert!(
        held.iter().any(|key| matches!(
            key,
            RewardKey::KillExperience { creature, .. } if *creature == world.creature
        )),
        "the readmitted warden holds the kill's receipt the freeze wrote"
    );

    let entry = world.entry("freeze-warden").unwrap();
    assert_eq!(
        entry.revision,
        frozen.revision + 1,
        "recovery wrote the outcome"
    );

    // The creature falls again at the same life and pays nothing, and the next write (a
    // snapshot) commits: no second grant for the store to refuse.
    world.reconnect(&mut warden);
    let beside = world.beside_creature();
    world.relocate(&warden, "freeze-warden", beside);
    world.kill(&mut warden);
    world.ticks(2);
    let again = world.record(&warden, "freeze-warden");
    assert_eq!(
        (again.level, again.experience),
        (walked.level, walked.experience)
    );
    world.snapshot();
    assert_eq!(world.kill_grants("freeze-warden"), 1);
    assert_eq!(world.entry("freeze-warden").unwrap().record, again);
}
