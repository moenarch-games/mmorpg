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
use super::hosted::{
    CheckpointStore, Durability, HostedPersistence, HostedPersistenceConfig, Startup,
};
use super::postgres::{JournalLimits, StreamFence, install_writer_in, record_retirement_in};
use super::transfer_tests::Database;
use crate::{ZoneGameServerAdapter, zone_match_id};
use game_server::{MatchRuntime, ReconnectToken, SnapshotCommitBatch, SnapshotCommitter};
use mmorpg_control_plane::postgres as directory;
use mmorpg_control_plane::{HostId, LocalZonePermit};
use mmorpg_core::{
    CharacterId, CharacterLocation, ClassChoice, CreatureLife, EntityRef, ItemId, PlayerClass,
    QuestEntry, QuestObjective, Sex, ZoneCommand, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::content_for_zone;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);
const ZONE: ZoneId = mmorpg_greyhaven::GREYHAVEN_ZONE;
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
        ops: None,
        crash_loss: super::hosted::CrashLoss::Snapshot,
        wal: None,
        replay_recording: false,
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
    let stepping = zone.snapshot().is_ok_and(|state| {
        state
            .players
            .iter()
            .any(|p| p.player_id == player && p.forward > 0)
    });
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
        let next = content
            .quests()
            .iter()
            .find(|other| other.id == next)
            .unwrap();
        for before in next.prerequisite.iter().chain(&next.requires) {
            if completed.insert(*before) {
                open.push(*before);
            }
        }
    }
    let mut adapter =
        ZoneGameServerAdapter::with_world_seed(ZONE, Arc::clone(&content), WORLD_SEED).unwrap();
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
        live.submit_host_input(
            player,
            &ZoneGameServerAdapter::reward_receipt_input(key).unwrap(),
        )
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
    assert!(
        service.can_suspend().await.unwrap(),
        "the character is still bound"
    );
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

/// The world `greyhaven-365e56` (protocol 365e56, before #1371) saved, loaded into a database
/// of the current schema with its checkpoint objects, as a backup restores it.
const SAVED: &str = "greyhaven-365e56";

fn backend(url: &str) -> super::backend::GlobalBackend {
    super::backend::GlobalBackend::connect(super::backend::BackendConfig {
        coordinator_primary_url: url.to_owned(),
        standby: None,
        timeout: TIMEOUT,
    })
    .unwrap()
}

fn objects(path: &Path) -> super::checkpoints::CheckpointObjects {
    super::checkpoints::CheckpointObjects::directory(
        path,
        CheckpointLimits {
            max_compressed_bytes: 16 * 1024 * 1024,
            max_decoded_bytes: 64 * 1024 * 1024,
            timeout: TIMEOUT,
        },
    )
    .unwrap()
}

fn upgrade(url: &str, checkpoints: &Path) -> Result<super::upgrade::Outcome, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    super::upgrade::upgrade_zone(
        &mut backend(url),
        &objects(checkpoints),
        &runtime,
        ZONE,
        &content_for_zone(ZONE),
    )
}

fn grants(url: &str) -> Vec<(String, String)> {
    let mut client = mmorpg_postgres::connect(url).unwrap();
    client
        .query(
            "SELECT grant_id,world_id::text FROM mmorpg_persistence.grants ORDER BY grant_id",
            &[],
        )
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_world_upgrades_through_postgres_and_recovers_without_duplicate_grants() {
    upgrades_saved_world(SAVED).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_previous_training_world_requires_a_content_upgrade_without_changing_character_records()
{
    upgrades_saved_world("greyhaven-038785").await;
}

/// Only the commands changed (#1525): the canonical bytes read as the next release's.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_reset_character_upgrades() {
    upgrades_saved_world("greyhaven-4235a0").await;
}

/// Before Reset Character's cooldown (#1588) a player lacked it: every one upgrades ready.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_the_reset_cooldown_upgrades() {
    upgrades_saved_world("greyhaven-d95323").await;
}

/// Before vendor stock limits (#1589) a world remembered no purchase counts: every limited offer
/// upgrades full.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_vendor_limits_upgrades() {
    upgrades_saved_world("greyhaven-7d5ec4").await;
}

/// Before first-contact strikes (#1618) a pending basic strike remembered no units struck: it
/// upgrades having struck none.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_first_contact_strikes_upgrades() {
    upgrades_saved_world("greyhaven-b87e12").await;
}

/// Before zone-owned hit reactions (#1627) a world kept none: it upgrades with none running.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_hit_reactions_upgrades() {
    upgrades_saved_world("greyhaven-d67487").await;
}

/// Before action tails (#1692) a world kept none: it upgrades with no body finishing a roll or
/// landing.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_action_tails_upgrades() {
    upgrades_saved_world("greyhaven-7d0044").await;
}

/// Before the movement feel (#1763) a world kept no footing: it upgrades with every walk still.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_footings_upgrades() {
    upgrades_saved_world("greyhaven-334547").await;
}

/// Before winded creatures (#1770) a world kept none: it upgrades with no beast standing
/// winded.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_winded_creatures_upgrades() {
    upgrades_saved_world("greyhaven-dcdff3").await;
}

/// Before the fresh fighting rules (#1896) a world kept no fighter's pacing and knew no fighting
/// input: it upgrades with every fighter at rest.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_the_fresh_fight_upgrades() {
    upgrades_saved_world("greyhaven-1cc8f1").await;
}

/// Before the fighter's skeleton (#1904) a world closed its snapshot with the pacing of the first
/// fresh rules instead of whole fighters: it upgrades with every fighter at rest.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_the_fighters_skeleton_upgrades() {
    upgrades_saved_world("greyhaven-c159ec").await;
}

/// Before the equipped fight weapon (#1908) a fighter not at rest carried the fight weapon it
/// had taken in hand: a world upgrades with that weapon read past, since a fighter holds what
/// its equipped items say.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_the_equipped_fight_weapon_upgrades() {
    upgrades_saved_world("greyhaven-00c942").await;
}

/// Before creatures fought as foes (#1916) a world closed its snapshot with its fighters: it
/// upgrades with every creature at rest as a foe.
#[tokio::test(flavor = "multi_thread")]
async fn the_world_saved_before_creatures_fought_as_foes_upgrades() {
    upgrades_saved_world("greyhaven-6efc39").await;
}

fn stored_character_bytes(url: &str) -> Vec<u8> {
    mmorpg_postgres::connect(url)
        .unwrap()
        .query_one(
            "SELECT entry FROM mmorpg_characters.entries WHERE character_id=$1",
            &[&CHARACTER],
        )
        .unwrap()
        .get(0)
}

async fn upgrades_saved_world(fixture: &str) {
    let Some(database) = tokio::task::spawn_blocking(Database::create).await.unwrap() else {
        return;
    };
    let url = database.url.clone();
    let saved = fixtures().join(fixture);
    let release: serde_json::Value =
        serde_json::from_slice(&std::fs::read(saved.join("release.json")).unwrap()).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let checkpoints = scratch.path().to_path_buf();
    copy_tree(&saved.join("checkpoints"), &checkpoints);
    let (mut coordinator, before, character_before) = {
        let url = url.clone();
        let rows = std::fs::read_to_string(saved.join("database.sql")).unwrap();
        tokio::task::spawn_blocking(move || {
            load(&url, &rows);
            (
                Coordinator(mmorpg_postgres::connect(&url).unwrap()),
                grants(&url),
                stored_character_bytes(&url),
            )
        })
        .await
        .unwrap()
    };
    assert_eq!(
        before.len(),
        4,
        "creation, discovery, kill experience and objective"
    );

    // This release refuses to serve the saved world and names the upgrade step.
    let fence = tokio::task::spawn_blocking(move || {
        let fence = coordinator.grant(ZONE, HOST, 1);
        (coordinator, fence)
    })
    .await
    .unwrap();
    let (mut coordinator, fence) = fence;
    let refused =
        HostedPersistence::start(config(&url, fence.clone(), &checkpoints, Startup::Recover))
            .await
            .err()
            .expect("an earlier release's checkpoint is refused")
            .to_string();
    assert!(refused.contains("run the upgrade step"), "{refused}");

    // The upgrade step refuses a writer that was not retired, and a journal that does not
    // end at its checkpoint (only the release that wrote it may replay it).
    let (url_a, dir_a) = (url.clone(), checkpoints.clone());
    let (mut coordinator, unretired, suffix) = tokio::task::spawn_blocking(move || {
        let unretired = upgrade(&url_a, &dir_a).unwrap_err();
        coordinator.retire(&fence);
        let mut client = mmorpg_postgres::connect(&url_a).unwrap();
        client
            .execute(
                "UPDATE mmorpg_persistence.streams SET last_position=last_position+1",
                &[],
            )
            .unwrap();
        let suffix = upgrade(&url_a, &dir_a).unwrap_err();
        client
            .execute(
                "UPDATE mmorpg_persistence.streams SET last_position=last_position-1",
                &[],
            )
            .unwrap();
        (coordinator, unretired, suffix)
    })
    .await
    .unwrap();
    assert!(
        unretired.contains("Stop its host gracefully first"),
        "{unretired}"
    );
    assert!(suffix.contains("journal holds 1 batches"), "{suffix}");

    // An upgrade interrupted after its upload, retried, then repeated: one new timeline.
    let (url_b, dir_b) = (url.clone(), checkpoints.clone());
    let (first, again) = tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let interrupted = super::upgrade::prepare(
            &mut backend(&url_b),
            &objects(&dir_b),
            &runtime,
            ZONE,
            &content_for_zone(ZONE),
        )
        .unwrap();
        assert!(interrupted.is_some());
        drop(interrupted);
        (
            upgrade(&url_b, &dir_b).unwrap(),
            upgrade(&url_b, &dir_b).unwrap(),
        )
    })
    .await
    .unwrap();
    eprintln!("{first}");
    assert!(
        matches!(first, super::upgrade::Outcome::Upgraded { timeline: 2, .. }),
        "{first}"
    );
    assert!(matches!(again, super::upgrade::Outcome::Current), "{again}");

    let character_after = {
        let url = url.clone();
        tokio::task::spawn_blocking(move || stored_character_bytes(&url))
            .await
            .unwrap()
    };
    assert_eq!(
        character_after, character_before,
        "the world upgrade leaves durable character clocks and records intact"
    );

    // The upgraded world recovers under this release, its world identity kept.
    let fence = tokio::task::spawn_blocking(move || coordinator.grant(ZONE, HOST, 2))
        .await
        .unwrap();
    assert_eq!(fence.timeline, 2);
    let (service, image, worker) =
        HostedPersistence::start(config(&url, fence.clone(), &checkpoints, Startup::Recover))
            .await
            .unwrap();
    assert_eq!(image.current_tick, 63);
    let mut live = MatchRuntime::restore_from_recovery(
        ZoneGameServerAdapter::with_content(ZONE, content_for_zone(ZONE)).unwrap(),
        image,
    )
    .unwrap();

    // The warden returns with every item, experience, copper and quest it had.
    let session = live.admit(ReconnectToken([58; 16])).unwrap();
    let id = CharacterId::new(CHARACTER).unwrap();
    let claimed = service
        .claim(id.clone(), session.player_id)
        .await
        .unwrap()
        .unwrap();
    let record = claimed
        .acquired
        .record
        .clone()
        .expect("the saved character");
    assert_eq!(
        u64::from(record.experience),
        release["experience"].as_u64().unwrap()
    );
    assert_eq!(u64::from(record.level), release["level"].as_u64().unwrap());
    assert_eq!(
        u64::from(record.copper),
        release["copper"].as_u64().unwrap()
    );
    assert_eq!(record.inventory.count(ItemId::new(1)), 7);
    let quest =
        mmorpg_core::QuestId::new(u32::try_from(release["quest"].as_u64().unwrap()).unwrap());
    assert_eq!(record.quests.entry(quest).unwrap().progress[0], 1);
    assert_eq!(
        record
            .quests
            .completed
            .iter()
            .map(|quest| u64::from(quest.get()))
            .collect::<Vec<_>>(),
        release["completed_quests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|quest| quest.as_u64().unwrap())
            .collect::<Vec<_>>()
    );
    // Records saved before #1371 keep their physique and take the default look.
    assert_eq!(
        record.appearance.hair,
        mmorpg_core::Appearance::DEFAULT.hair
    );
    for key in claimed.receipts {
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
    for _ in 0..10 {
        tick(&mut live, &service).await;
    }
    let played = live
        .simulation()
        .zone()
        .capture_character(session.player_id, id)
        .unwrap();
    assert_eq!(
        played.experience, record.experience,
        "nothing was paid twice"
    );
    assert!(live.disconnect(session.player_id, session.connection_epoch));
    for _ in 0..GRACE + 5 {
        tick(&mut live, &service).await;
    }
    service.checkpoint().await.unwrap();
    worker.shutdown().await.unwrap();
    drop(service);
    let after = tokio::task::spawn_blocking(move || {
        let after = grants(&url);
        drop(database);
        after
    })
    .await
    .unwrap();
    // The committed grants are exactly the saved ones, under the same world identity.
    assert_eq!(after, before);
}
