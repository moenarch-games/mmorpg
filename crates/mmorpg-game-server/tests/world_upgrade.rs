//! A stopped Greyhaven world an earlier release saved, upgraded to this release (#1357,
//! ADR 0015). `fixtures/persistence/greyhaven-<id>/` is the world protocol `<id>` left behind
//! (7d5ec4 before #1589's vendor purchase counts, d95323 before #1588's Reset Character cooldown, 4235a0 before #1525's Reset Character command, 365e56 before #1371, e205cd before #1373's facial hair, 9f142a before #1388's rare enemies'
//! journal, 11bed9 before #1372's face detail): its rows and checkpoint objects, recorded by `record_upgrade_fixture` on that
//! release. The PostgreSQL half of the upgrade (fencing, publication, recovery, grants) is
//! `persistence::upgrade_tests`; this half needs no database.

use std::{path::PathBuf, sync::Arc};

use game_server::{MatchRuntime, RecoveryImage, ReplayRecord};
use mmorpg_core::{CreatureId, CreatureLife, ZoneSimulation};
use mmorpg_game_server::{
    ZoneGameServerAdapter,
    world_upgrade::{CheckpointIdentity, convert_boundary},
};
use mmorpg_greyhaven::content_for_zone;

/// Stopped-world fixtures for previous content and layout boundaries, newest first.
const FIXTURES: [&str; 24] = [
    "greyhaven-be0d8d",
    "greyhaven-851bd1",
    "greyhaven-0fa530",
    "greyhaven-6b028f",
    "greyhaven-d1942c",
    "greyhaven-6efc39",
    "greyhaven-00c942",
    "greyhaven-c159ec",
    "greyhaven-1cc8f1",
    "greyhaven-dcdff3",
    "greyhaven-334547",
    "greyhaven-7d0044",
    "greyhaven-d67487",
    "greyhaven-b87e12",
    "greyhaven-7d5ec4",
    "greyhaven-d95323",
    "greyhaven-4235a0",
    "greyhaven-038785",
    "greyhaven-c76b3f",
    "greyhaven-fe4dd1",
    "greyhaven-11bed9",
    "greyhaven-9f142a",
    "greyhaven-e205cd",
    "greyhaven-365e56",
];
/// The oldest, which the content-carry and diagnosis cases read.
const FIXTURE: &str = "greyhaven-365e56";
const CREATURE: CreatureId = CreatureId::new(220);
const WORLD_SEED: u64 = 0x1357_0000_0000_5eed;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/persistence")
        .join(name)
}

fn hex(text: &str) -> Vec<u8> {
    let text = text.strip_prefix("\\x").unwrap();
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// The committed checkpoint reference of the fixture `name`'s stream and the image its object
/// holds, read as the checkpoint store writes them: zstd over `MMOZ 1`, the context's length and
/// JSON, the image.
fn saved_world_of(name: &str) -> (serde_json::Value, RecoveryImage) {
    let rows = std::fs::read_to_string(fixture(name).join("database.sql")).unwrap();
    let stream: serde_json::Value = rows
        .lines()
        .find_map(|line| line.strip_prefix("mmorpg_persistence.streams\t"))
        .map(|json| serde_json::from_str(json).unwrap())
        .unwrap();
    let reference: serde_json::Value =
        serde_json::from_slice(&hex(stream["checkpoint_ref"].as_str().unwrap())).unwrap();
    let object = std::fs::read(
        fixture(name)
            .join("checkpoints")
            .join(reference["object_key"].as_str().unwrap()),
    )
    .unwrap();
    let decoded = zstd::stream::decode_all(object.as_slice()).unwrap();
    assert_eq!(&decoded[..5], b"MMOZ\x01");
    let context = u32::from_be_bytes(decoded[5..9].try_into().unwrap()) as usize;
    let image = RecoveryImage::decode(&decoded[9 + context..]).unwrap();
    (reference, image)
}

fn identity(reference: &serde_json::Value) -> CheckpointIdentity {
    CheckpointIdentity {
        protocol_id: u32::try_from(reference["protocol_id"].as_u64().unwrap()).unwrap(),
        content_revision: reference["content_revision"].as_u64().unwrap(),
        tick: reference["tick"].as_u64().unwrap(),
    }
}

fn baseline(image: &RecoveryImage) -> Vec<u8> {
    let [ReplayRecord::Baseline { baseline }] = image.replay.records() else {
        panic!("a stopped world's checkpoint is one baseline");
    };
    baseline.snapshot.payload.clone()
}

#[test]
fn the_previous_release_wardens_record_keeps_eligible_techniques_without_completing_lessons() {
    mmorpg_greyhaven::install();
    use mmorpg_characters::{decode_entry, encode_entry};
    use mmorpg_core::{CharacterId, QuestId, ability::ids};
    let rows = std::fs::read_to_string(fixture("greyhaven-c76b3f").join("database.sql")).unwrap();
    let row: serde_json::Value = rows
        .lines()
        .find_map(|line| line.strip_prefix("mmorpg_characters.entries\t"))
        .map(|json| serde_json::from_str(json).unwrap())
        .unwrap();
    let id = CharacterId::new(row["character_id"].as_str().unwrap()).unwrap();
    let entry = decode_entry(&id, &hex(row["entry"].as_str().unwrap())).unwrap();
    let quests = &entry.record.as_ref().unwrap().quests;
    assert_eq!(
        quests.taught,
        [ids::HEROIC_STRIKE, ids::SHIELD_BASH, ids::CHARGE].into()
    );
    assert_eq!(quests.completed, [QuestId::new(1), QuestId::new(3)].into());
    assert_eq!(
        decode_entry(&id, &encode_entry(&entry).unwrap()).unwrap(),
        entry
    );
}

#[test]
fn an_earlier_releases_stopped_world_upgrades_to_this_release() {
    let listed = mmorpg_protocol::PREVIOUS_LAYOUTS
        .iter()
        .map(|previous| format!("greyhaven-{:06x}", previous.protocol_id));
    assert!(listed.eq(FIXTURES), "every listed layout has its world");
    for name in FIXTURES {
        upgrades(name);
    }
}

/// The fixture `name`'s stopped world converts to this release and runs on.
fn upgrades(name: &str) {
    let (reference, image) = saved_world_of(name);
    let identity = identity(&reference);
    let content = content_for_zone(mmorpg_greyhaven::GREYHAVEN_ZONE);
    assert!(mmorpg_protocol::reads_canonical_layout(
        identity.protocol_id
    ));
    assert!(mmorpg_protocol::decode_canonical_snapshot(&baseline(&image)).is_err());
    let next_player = image.sessions.next_player_id;
    let (converted, carried) = convert_boundary(image, identity, &content).unwrap();
    assert_eq!(converted.current_tick, identity.tick);
    assert!(converted.sessions.sessions.is_empty());
    assert_eq!(
        converted.sessions.next_player_id, next_player,
        "player IDs continue"
    );
    let mut runtime = MatchRuntime::restore_from_recovery(
        ZoneGameServerAdapter::with_content(mmorpg_greyhaven::GREYHAVEN_ZONE, Arc::clone(&content))
            .unwrap(),
        converted,
    )
    .unwrap();
    let world = runtime.simulation().zone().snapshot().unwrap();
    assert_eq!(world.tick, identity.tick);
    assert_eq!(
        world.world_seed, WORLD_SEED,
        "the world keeps its secret seed"
    );
    assert_eq!(world.content_revision, content.revision());
    let history = world
        .rewards
        .as_ref()
        .expect("reward tracking carries over");
    let creature = world
        .creatures
        .iter()
        .find(|creature| creature.creature_id == CREATURE)
        .unwrap();
    match carried {
        // Same content: the whole world, the warden's kill still a corpse.
        None => {
            assert_eq!(creature.generation, 1);
            assert!(matches!(creature.life, CreatureLife::Corpse { .. }));
        }
        // Changed content: the creature stands again as its next life, never life 1 again.
        Some(report) => {
            assert_eq!(creature.generation, 2, "{report:?}");
            assert!(
                history
                    .world
                    .iter()
                    .all(|key| key.creature_life().is_none())
            );
        }
    }
    // The upgraded world runs on under this release.
    runtime.advance_tick().unwrap();
}

#[test]
fn a_changed_content_carries_the_worlds_durable_facts() {
    let (reference, image) = saved_world_of(FIXTURE);
    let previous =
        mmorpg_protocol::decode_upgradable_canonical_snapshot(&baseline(&image)).unwrap();
    assert_eq!(
        previous.content_revision,
        identity(&reference).content_revision
    );
    let content = content_for_zone(mmorpg_greyhaven::GREYHAVEN_ZONE);
    let (zone, report) = ZoneSimulation::carried_from(&previous, Arc::clone(&content)).unwrap();
    let world = zone.snapshot().unwrap();
    assert_eq!(
        (
            world.tick,
            world.world_seed,
            world.rng_state,
            world.loot_rng_state
        ),
        (
            previous.tick,
            previous.world_seed,
            previous.rng_state,
            previous.loot_rng_state
        )
    );
    assert_eq!(world.raid.incidents, previous.raid.incidents);
    assert_eq!(report.creatures_retired, 0);
    assert_eq!(
        report.creatures_carried + report.creatures_added,
        content.creature_spawns().len()
    );
    for creature in &world.creatures {
        let before = previous
            .creatures
            .iter()
            .find(|old| old.creature_id == creature.creature_id);
        // Every carried creature continues as its next life, and one waiting for its incident
        // (a raider) spawns as its next: no reward identity repeats.
        let expected = match (before, creature.life) {
            (None, _) => 1,
            (Some(old), CreatureLife::Despawned { .. }) => old.generation,
            (Some(old), _) => old.generation + 1,
        };
        assert_eq!(
            creature.generation,
            expected,
            "creature {}",
            creature.creature_id.get()
        );
    }
    let killed = world
        .creatures
        .iter()
        .find(|creature| creature.creature_id == CREATURE)
        .unwrap();
    assert_eq!(killed.generation, 2);
}

/// A carried world is restored onto a copy of the static world its creatures were first spawned
/// in (#1919); it plays on exactly as the same state restored into a world built for it.
#[test]
fn a_carried_world_plays_on_as_one_built_for_its_state() {
    let (_, image) = saved_world_of(FIXTURE);
    let previous =
        mmorpg_protocol::decode_upgradable_canonical_snapshot(&baseline(&image)).unwrap();
    let content = content_for_zone(mmorpg_greyhaven::GREYHAVEN_ZONE);
    let (mut carried, _) = ZoneSimulation::carried_from(&previous, Arc::clone(&content)).unwrap();
    let mut built = ZoneSimulation::from_snapshot(carried.snapshot().unwrap(), content).unwrap();
    for _ in 0..120 {
        carried.advance_tick().unwrap();
        built.advance_tick().unwrap();
    }
    assert_eq!(carried.snapshot().unwrap(), built.snapshot().unwrap());
}

/// A content change that shortens a depleted vein's cooldown still upgrades: the vein is ready
/// no later than its new cooldown allows (Codex on #1386).
#[test]
fn a_shortened_vein_cooldown_still_carries() {
    let (_, image) = saved_world_of(FIXTURE);
    let mut previous =
        mmorpg_protocol::decode_upgradable_canonical_snapshot(&baseline(&image)).unwrap();
    let content = content_for_zone(mmorpg_greyhaven::GREYHAVEN_ZONE);
    let respawn = u64::from(content.gather_nodes()[0].respawn_ticks);
    // Saved under a release whose first vein regrew three times slower.
    previous.gathering.veins[0] = previous.tick + 3 * respawn;
    let (zone, report) = ZoneSimulation::carried_from(&previous, Arc::clone(&content)).unwrap();
    assert!(report.veins_carried);
    assert_eq!(
        zone.snapshot().unwrap().gathering.veins[0],
        previous.tick + respawn
    );
}

#[test]
fn an_unknown_or_inconsistent_save_fails_closed_with_a_diagnosis() {
    let (reference, image) = saved_world_of(FIXTURE);
    let mut payload = baseline(&image);
    payload[0] ^= 0x40;
    let error = mmorpg_protocol::decode_upgradable_canonical_snapshot(&payload)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("cannot upgrade a world saved under protocol"),
        "{error}"
    );
    assert!(
        error.contains("365e56"),
        "names the protocols it upgrades from: {error}"
    );

    let content = content_for_zone(mmorpg_greyhaven::GREYHAVEN_ZONE);
    let wrong = CheckpointIdentity {
        tick: identity(&reference).tick + 1,
        ..identity(&reference)
    };
    let error = convert_boundary(image, wrong, &content).unwrap_err();
    assert!(error.contains("differs from its reference"), "{error}");
}
