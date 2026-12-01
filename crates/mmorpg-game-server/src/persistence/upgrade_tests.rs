//! A persistent Greyhaven world across a release upgrade (#1357).
//!
//! `record_upgrade_fixture` plays a short session on the durable owners of the release it is
//! built from and commits the drained world as a fixture: a character with items, experience,
//! copper and quests kills a creature (a committed experience grant and a quest objective),
//! leaves, and the host stops at a checkpoint boundary. The fixture is the stopped world's
//! data (`database.sql`, rows as JSON) and its checkpoint objects, exactly as the release left
//! them.
//!
//! Needs `MMORPG_CHARACTERS_POSTGRES_URL` (see [`super::transfer_tests`]); recording also needs
//! `MMORPG_RECORD_UPGRADE_FIXTURE=1` and runs on the release whose save it keeps.

use super::checkpoints::CheckpointLimits;
use super::hosted::{CheckpointStore, Durability, HostedPersistence, HostedPersistenceConfig, Startup};
use super::postgres::{JournalLimits, StreamFence, install_writer_in, record_retirement_in};
use super::transfer_tests::Database;
use crate::{ZoneGameServerAdapter, zone_match_id};
use game_server::{MatchRuntime, ReconnectToken, SnapshotCommitBatch, SnapshotCommitter};
use mmorpg_control_plane::postgres as directory;
use mmorpg_control_plane::{HostId, LocalZonePermit};
use mmorpg_core::{
    CharacterId, CharacterLocation, ClassChoice, CreatureLife, EntityRef, ItemId, PlayerClass,
    QuestEntry, QuestObjective, Sex, ZoneCommand, ZoneId, ZoneSimulation, content_for_zone,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);
const ZONE: ZoneId = mmorpg_core::GREYHAVEN_ZONE;
const HOST: &str = "greyhaven-upgrade-fixture";
const CHARACTER: &str = "upgrade-fixture-warden";
const WORLD_SEED: u64 = 0x1357_0000_0000_5eed;
const GRACE: u64 = 30;
/// The tables a stopped world's data lives in, in an order their references load in.
const TABLES: &[&str] = &[
    "mmorpg_coordination.zones",
    "mmorpg_characters.entries",
    "mmorpg_persistence.streams",
    "mmorpg_persistence.journal",
    "mmorpg_persistence.grants",
];

pub(super) fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/persistence")
}

/// The coordinator's grant and retirement, as the operator's steps take them.
pub(super) struct Coordinator(pub(super) postgres::Client);
impl Coordinator {
    pub(super) fn grant(&mut self, zone: ZoneId, host: &str, expected_epoch: u64) -> StreamFence {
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
    pub(super) fn retire(&mut self, fence: &StreamFence) {
        let mut transaction = self.0.transaction().unwrap();
        directory::retire_in(&mut transaction, &fence.lease).unwrap();
        record_retirement_in(&mut transaction, fence).unwrap();
        transaction.commit().unwrap();
    }
}

pub(super) fn config(
    url: &str,
    fence: StreamFence,
    checkpoints: &Path,
    startup: Startup,
) -> HostedPersistenceConfig {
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
            max_retained_bytes: 64 * 1024 * 1024,
            max_retained_batches: 10_000,
            max_replay_ticks: 10_000,
        },
        objects: CheckpointStore::Directory(checkpoints.to_owned()),
        checkpoint_limits: CheckpointLimits {
            max_compressed_bytes: 16 * 1024 * 1024,
            max_decoded_bytes: 64 * 1024 * 1024,
            timeout: TIMEOUT,
        },
        checkpoint_interval_ticks: 100,
        content: content_for_zone(ZONE),
        match_id: zone_match_id(ZONE).unwrap(),
        startup,
        authority: Some(Arc::new(permit)),
        handoffs: false,
    }
}

/// One tick committed as the live host's publication gate commits it.
pub(super) async fn tick(
    runtime: &mut MatchRuntime<ZoneGameServerAdapter>,
    service: &HostedPersistence,
) {
    let snapshot = runtime.advance_tick().unwrap();
    let journal = runtime.replay_log().unwrap().clone();
    let checkpoint = runtime.checkpoint_replay().unwrap();
    service
        .commit(&SnapshotCommitBatch {
            match_id: zone_match_id(ZONE).unwrap(),
            snapshot,
            journal,
            checkpoint,
        })
        .await
        .unwrap();
}

/// The facing toward `target` and its squared XZ distance in `player`'s view.
fn aim(zone: &ZoneSimulation, player: u32, target: EntityRef) -> Option<(u16, i64)> {
    let view = zone.snapshot_for_player(player).ok()?;
    let at = |entity: EntityRef| {
        view.entities
            .iter()
            .find(|unit| unit.entity() == entity)
            .map(|unit| unit.position)
    };
    let (me, unit) = (at(EntityRef::Player(player))?, at(target)?);
    let (dx, dz) = (unit[0] - me[0], unit[2] - me[2]);
    let facing = mmorpg_core::trig::yaw_from_vector(dx, dz).unwrap_or(0);
    Some((facing, i64::from(dx).pow(2) + i64::from(dz).pow(2)))
}

/// A player pressing attack at `target`: a step toward it out of strike reach, else a swing.
pub(super) fn attack(zone: &ZoneSimulation, player: u32, target: EntityRef) -> ZoneCommand {
    let Some((facing, distance)) = aim(zone, player, target) else {
        return ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: 0,
        };
    };
    let reach = mmorpg_core::FamilyMelee::of(mmorpg_core::WeaponFamily::Sword)
        .chain
        .iter()
        .map(|strike| strike.reach_units)
        .min()
        .unwrap_or(0)
        - 10;
    let stepping = zone
        .snapshot()
        .is_ok_and(|state| state.players.iter().any(|p| p.player_id == player && p.forward > 0));
    if distance > i64::from(reach).pow(2) {
        ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing,
        }
    } else if stepping {
        ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing,
        }
    } else {
        ZoneCommand::Swing { facing, aim: None }
    }
}

/// Every row of the stopped world's tables as `table` + JSON, which
/// `json_populate_record` loads back into the same columns.
fn dump(url: &str) -> String {
    let mut client = mmorpg_postgres::connect(url).unwrap();
    let mut out = String::from(
        "-- A stopped Greyhaven world's rows (#1357): one `table<TAB>json` line per row,\n\
         -- recorded by record_upgrade_fixture; loaded with json_populate_record.\n",
    );
    for table in TABLES {
        let rows = client
            .query(
                &format!("SELECT row_to_json(t)::text FROM {table} t ORDER BY 1"),
                &[],
            )
            .unwrap();
        for row in rows {
            out.push_str(table);
            out.push('\t');
            out.push_str(&row.get::<_, String>(0));
            out.push('\n');
        }
    }
    out
}

/// Loads [`dump`]'s rows into a migrated database of the current schema.
pub(super) fn load(url: &str, rows: &str) {
    let mut client = mmorpg_postgres::connect(url).unwrap();
    let mut transaction = client.transaction().unwrap();
    for line in rows.lines().filter(|line| !line.starts_with("--")) {
        let (table, json) = line.split_once('\t').unwrap();
        assert!(TABLES.contains(&table), "unexpected fixture table {table}");
        transaction
            .execute(
                &format!(
                    "INSERT INTO {table} SELECT * FROM json_populate_record(NULL::{table}, $1::text::json)"
                ),
                &[&json],
            )
            .unwrap();
    }
    transaction.commit().unwrap();
}

/// Copies directory `from` into `to`, recursively.
pub(super) fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "records the upgrade fixture: MMORPG_RECORD_UPGRADE_FIXTURE=1 on the release it keeps"]
async fn record_upgrade_fixture() {
    if std::env::var("MMORPG_RECORD_UPGRADE_FIXTURE").as_deref() != Ok("1") {
        return;
    }
    let database = tokio::task::spawn_blocking(Database::create)
        .await
        .unwrap()
        .expect("recording needs MMORPG_CHARACTERS_POSTGRES_URL");
    let scratch = std::env::temp_dir().join(format!("mmorpg-upgrade-{}", std::process::id()));
    let checkpoints = scratch.join("checkpoints");
    let _ = std::fs::remove_dir_all(&scratch);
    let url = database.url.clone();
    let (mut coordinator, fence) = tokio::task::spawn_blocking(move || {
        let mut coordinator = Coordinator(mmorpg_postgres::connect(&url).unwrap());
        let fence = coordinator.grant(ZONE, HOST, 0);
        (coordinator, fence)
    })
    .await
    .unwrap();
    let content = content_for_zone(ZONE);

    // A kill quest and one of its creatures, weakened so one warden finishes it quickly.
    let (quest, objective, template) = content
        .quests()
        .iter()
        .find_map(|quest| {
            quest
                .objectives
                .iter()
                .enumerate()
                .find_map(|(index, objective)| match objective {
                    QuestObjective::Kill { template, .. } => Some((quest.id, index, *template)),
                    _ => None,
                })
        })
        .expect("Greyhaven has a kill quest");
    let spawn = content
        .creature_spawns()
        .iter()
        .find(|spawn| spawn.template == template)
        .expect("the quest's creature spawns");
    // Every quest it needs first, turned in.
    let mut completed = std::collections::BTreeSet::new();
    let mut open = vec![quest];
    while let Some(next) = open.pop() {
        let next = content.quests().iter().find(|other| other.id == next).unwrap();
        for before in next.prerequisite.iter().chain(&next.requires) {
            if completed.insert(*before) {
                open.push(*before);
            }
        }
    }
    let mut adapter = ZoneGameServerAdapter::with_world_seed(ZONE, Arc::clone(&content), WORLD_SEED)
        .unwrap();
    adapter
        .zone_mut()
        .enable_reward_tracking(
            mmorpg_core::DEFAULT_MAX_KNOWN_RECEIPTS,
            mmorpg_core::DEFAULT_MAX_TICK_GRANTS,
        )
        .unwrap();
    let mut state = adapter.zone().snapshot().unwrap();
    let creature = state
        .creatures
        .iter_mut()
        .find(|creature| creature.creature_id == spawn.id)
        .unwrap();
    creature.health = 1;
    let at = creature.position;
    *adapter.zone_mut() = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    let genesis = MatchRuntime::new_with_replay_capture(adapter, GRACE)
        .checkpoint_replay()
        .unwrap();
    let (service, ready, worker) = HostedPersistence::start(config(
        &database.url,
        fence.clone(),
        &checkpoints,
        Startup::Bootstrap(genesis),
    ))
    .await
    .unwrap();
    let mut live = MatchRuntime::restore_from_recovery(
        ZoneGameServerAdapter::with_content(ZONE, Arc::clone(&content)).unwrap(),
        ready,
    )
    .unwrap();

    // The character arrives with progress of its own, beside the creature.
    let session = live.admit(ReconnectToken([57; 16])).unwrap();
    let player = session.player_id;
    let id = CharacterId::new(CHARACTER).unwrap();
    let claimed = service.claim(id.clone(), player).await.unwrap().unwrap();
    assert!(claimed.acquired.record.is_none());
    let mut scratch_zone = ZoneSimulation::with_content(ZONE, Arc::clone(&content)).unwrap();
    scratch_zone
        .create_character(
            1,
            ClassChoice {
                class: PlayerClass::Warden,
                sex: Sex::Female,
            },
        )
        .unwrap();
    let mut record = scratch_zone.capture_character(1, id.clone()).unwrap();
    record.level = 3;
    record.experience = 140;
    record.copper = 2_345;
    record.inventory.insert(ItemId::new(1), 4).unwrap();
    record.quests.entries.push(QuestEntry {
        quest,
        progress: [0; mmorpg_core::MAX_QUEST_OBJECTIVES],
    });
    record.quests.completed.clone_from(&completed);
    record.location = CharacterLocation {
        zone_id: ZONE,
        position: [at[0] as i32 + 90, at[1] as i32, at[2] as i32],
        facing: 0,
    };
    for key in claimed.receipts {
        live.submit_host_input(player, &ZoneGameServerAdapter::reward_receipt_input(key).unwrap())
            .unwrap();
    }
    live.submit_host_input(
        player,
        &ZoneGameServerAdapter::character_admission_input(&record).unwrap(),
    )
    .unwrap();
    tick(&mut live, &service).await;

    // It kills the creature: a committed experience grant and quest progress.
    let target = EntityRef::Creature(spawn.id);
    let mut sequence = 1;
    live.submit_command(
        player,
        session.connection_epoch,
        sequence,
        &mmorpg_protocol::encode_command(ZoneCommand::SelectTarget(Some(target))),
    )
    .unwrap();
    let mut dead = false;
    for _ in 0..600 {
        let command = attack(live.simulation().zone(), player, target);
        sequence += 1;
        live.submit_command(
            player,
            session.connection_epoch,
            sequence,
            &mmorpg_protocol::encode_command(command),
        )
        .unwrap();
        tick(&mut live, &service).await;
        let state = live.simulation().zone().snapshot().unwrap();
        if state.creatures.iter().any(|creature| {
            creature.creature_id == spawn.id && matches!(creature.life, CreatureLife::Corpse { .. })
        }) {
            dead = true;
            break;
        }
    }
    assert!(dead, "the warden did not kill the creature");
    for _ in 0..5 {
        tick(&mut live, &service).await;
    }
    let progress = live
        .simulation()
        .zone()
        .capture_character(player, id.clone())
        .unwrap();
    assert!(progress.experience > record.experience);
    assert_eq!(progress.quests.entry(quest).unwrap().progress[objective], 1);

    // It leaves; once its reconnect grace runs out the zone releases it.
    assert!(live.disconnect(player, session.connection_epoch));
    for _ in 0..GRACE + 5 {
        tick(&mut live, &service).await;
    }
    assert!(service.can_suspend().await.unwrap(), "the character is still bound");
    // The graceful stop: a final checkpoint at the last committed tick, then retirement.
    service.checkpoint().await.unwrap();
    worker.shutdown().await.unwrap();
    drop(service);
    let retired = fence.clone();
    tokio::task::spawn_blocking(move || coordinator.retire(&retired))
        .await
        .unwrap();

    let target = fixtures().join(format!("greyhaven-{:06x}", mmorpg_protocol::PROTOCOL_ID));
    let _ = std::fs::remove_dir_all(&target);
    copy_tree(&checkpoints, &target.join("checkpoints"));
    let rows = tokio::task::spawn_blocking(move || {
        let rows = dump(&database.url);
        drop(database);
        rows
    })
    .await
    .unwrap();
    std::fs::write(target.join("database.sql"), rows).unwrap();
    let release = serde_json::json!({
        "protocol_id": format!("{:06x}", mmorpg_protocol::PROTOCOL_ID),
        "content_revision": format!("{:016x}", content.revision()),
        "character": CHARACTER,
        "quest": quest.get(),
        "objective": objective,
        "completed_quests": completed.iter().map(|quest| quest.get()).collect::<Vec<_>>(),
        "creature": spawn.id.get(),
        "experience": progress.experience,
        "level": progress.level,
        "copper": progress.copper,
    });
    std::fs::write(
        target.join("release.json"),
        serde_json::to_string_pretty(&release).unwrap() + "\n",
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("recorded {}", target.display());
}
