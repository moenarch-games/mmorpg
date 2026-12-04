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
use super::upgrade_tests::{Coordinator, attack, config, tick};
use crate::ZoneGameServerAdapter;
use game_server::{MatchRuntime, ReconnectToken};
use mmorpg_characters::{Committed, PostgresEntries};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, CreatureId, CreatureLife,
    EntityRef, PlayerClass, QuestObjective, RewardKey, Sex, ZoneCommand, ZoneId, ZoneSimulation,
    content_for_zone,
};
use std::sync::Arc;
use std::time::Duration;

const ZONE: ZoneId = mmorpg_core::GREYHAVEN_ZONE;
const SEED: u64 = 0x1548_0000_0000_5eed;
const GRACE: u64 = 30;

/// One durable Greyhaven zone, its database and its weakened creature.
struct World {
    live: MatchRuntime<ZoneGameServerAdapter>,
    service: Arc<HostedPersistence>,
    worker: Option<PersistenceWorker>,
    fence: StreamFence,
    coordinator: Coordinator,
    crash_loss: CrashLoss,
    checkpoints: std::path::PathBuf,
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
        // A kill quest's creature (out in the open), weakened to fall to one blow.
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
        let handle = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (service, ready, worker) = handle
            .block_on(HostedPersistence::start(Self::config(
                &database.url,
                fence.clone(),
                &checkpoints,
                crash_loss,
                Startup::Bootstrap(genesis),
            )))
            .unwrap();
        let live = MatchRuntime::restore_from_recovery(
            ZoneGameServerAdapter::with_content(ZONE, content).unwrap(),
            ready,
        )
        .unwrap();
        Some(Self {
            live,
            service,
            worker: Some(worker),
            fence,
            coordinator,
            crash_loss,
            checkpoints,
            creature: id,
            at: [at[0] as i32, at[1] as i32, at[2] as i32],
            handle,
            database,
        })
    }

    fn config(
        url: &str,
        fence: StreamFence,
        checkpoints: &std::path::Path,
        crash_loss: CrashLoss,
        startup: Startup,
    ) -> super::hosted::HostedPersistenceConfig {
        let mut config = config(url, fence, checkpoints, startup);
        // Only the snapshots a test takes.
        config.checkpoint_interval_ticks = 1_000_000;
        config.crash_loss = crash_loss;
        config
    }

    fn tick(&mut self) {
        self.handle.block_on(tick(&mut self.live, &self.service));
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
            record.location = CharacterLocation {
                zone_id: ZONE,
                position: [self.at[0] + 90, self.at[1], self.at[2]],
                facing: 0,
            };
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
        drop(self.worker.take());
        self.coordinator.retire(&self.fence);
        let fence = self
            .coordinator
            .grant(ZONE, "recovery", self.fence.lease.epoch);
        let (service, image, worker) = self
            .handle
            .block_on(HostedPersistence::start(Self::config(
                &self.database.url,
                fence.clone(),
                &self.checkpoints,
                self.crash_loss,
                Startup::Recover,
            )))
            .unwrap();
        let recovered = service.recovered().clone();
        let mut adapter =
            ZoneGameServerAdapter::with_content(ZONE, content_for_zone(ZONE)).unwrap();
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
        PostgresEntries::connect(&self.database.url, Duration::from_secs(5))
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
    }
}

/// `snapshot`: ticks write nothing; a snapshot writes every in-zone character; a crash rolls
/// the zone back to it, the character continues, and its kill can be earned again exactly
/// once. A retired writer's snapshot is refused and writes nothing.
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
