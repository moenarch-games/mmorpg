//! Greyhaven's rare enemies (#1388): Ironback keeps its Southwood hollow and the Redbrand
//! Deserter roams his three camps on the zone's clock; each drops its named piece and is recorded
//! once in its tapper's journal, through replay, recovery and a saved character.
use std::collections::BTreeSet;
use std::sync::Arc;

use mmorpg_core::{
    CanonicalCreatureSnapshot, CharacterId, ClassChoice, CreatureAi, CreatureId, CreatureLife,
    EntityRef, ItemId, PLAYER_HALF_EXTENTS_UNITS, PlayerClass, RewardKey, Sex, ZoneId,
    ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_greyhaven::greyhaven_vale::rares::{
    self, DESERTER_CAMPS, DESERTER_RARE, DESERTER_SPAWN, IRONBACK_HOLLOW, IRONBACK_RARE,
    IRONBACK_SPAWN,
};

use crate::support::arena;

const WARDEN: ClassChoice = ClassChoice {
    class: PlayerClass::Warden,
    sex: Sex::Male,
};
/// The rares' named pieces.
const IRONBACK_JERKIN: ItemId = ItemId::new(56);
const DESERTER_COWL: ItemId = ItemId::new(57);

fn zone(players: u32) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.enable_reward_tracking(64, 16).unwrap();
    for player in 1..=players {
        zone.create_character(player, WARDEN).unwrap();
    }
    zone
}

fn edit(
    zone: &ZoneSimulation,
    change: impl FnOnce(&mut mmorpg_core::CanonicalZoneSnapshot),
) -> ZoneSimulation {
    let mut state = zone.snapshot().unwrap();
    change(&mut state);
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

fn creature(zone: &ZoneSimulation, id: CreatureId) -> CanonicalCreatureSnapshot {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|creature| creature.creature_id == id)
        .unwrap()
}

fn xz(position: [f32; 3]) -> [i32; 2] {
    let [x, _, z] = mmorpg_core::physics::to_units(position);
    [x, z]
}

fn distance(a: [i32; 2], b: [i32; 2]) -> f64 {
    f64::from(a[0] - b[0]).hypot(f64::from(a[1] - b[1]))
}

/// `zone` with `player` standing on the ground at feet XZ `at`.
fn place(zone: &ZoneSimulation, player: u32, at: [i32; 2]) -> ZoneSimulation {
    let y = zone.stand_y(at[0], at[1], PLAYER_HALF_EXTENTS_UNITS);
    edit(zone, |state| {
        let state = state
            .players
            .iter_mut()
            .find(|state| state.player_id == player)
            .unwrap();
        state.position = mmorpg_core::physics::from_units([at[0], y, at[1]]);
    })
}

/// `zone` with `rare` at one health and player 1 a step south of it.
fn beside_weakened(zone: &ZoneSimulation, rare: CreatureId) -> ZoneSimulation {
    let at = xz(creature(zone, rare).position);
    let zone = edit(zone, |state| {
        let state = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == rare)
            .unwrap();
        state.health = 1;
    });
    place(&zone, 1, [at[0], at[1] + 130])
}

/// Player 1 swings at `rare` until it falls.
fn kill(zone: &mut ZoneSimulation, rare: CreatureId) {
    let target = EntityRef::Creature(rare);
    let mut sequence = zone
        .snapshot()
        .unwrap()
        .players
        .iter()
        .find(|player| player.player_id == 1)
        .map_or(0, |player| player.last_sequence)
        + 1;
    zone.apply_command(
        1,
        sequence,
        mmorpg_core::ZoneCommand::SelectTarget(Some(target)),
    )
    .unwrap();
    for _ in 0..600 {
        if creature(zone, rare).life != CreatureLife::Alive {
            return;
        }
        if let Some(swing) = arena::swing_at(zone, 1, target) {
            sequence += 1;
            zone.apply_command(1, sequence, swing).unwrap();
        }
        zone.advance_tick().unwrap();
    }
    panic!("the rare never fell");
}

fn recorded(zone: &ZoneSimulation, player: u32) -> BTreeSet<u32> {
    zone.snapshot_for_player(player).unwrap().viewer.rares
}

/// Each rare is an elite spawn of its own with a named piece, a rumour and an entry; its signs
/// lie where it keeps: by Ironback's hollow and at each of the Deserter's camps.
#[test]
fn every_rare_has_its_signs_where_it_keeps() {
    let content = greyhaven_vale::content();
    assert_eq!(content.rares().len(), 2);
    for rare in content.rares() {
        assert!(
            rares::SPAWN_IDS.contains(&rare.creature.get()),
            "{}",
            rare.name
        );
        let spawn = content.creature_spawn(rare.creature).unwrap();
        let template = content.creature_template(spawn.template).unwrap();
        assert!(template.elite && template.min_level == 5, "{}", rare.name);
        assert!(!rare.rumour.is_empty() && !rare.entry.is_empty());
    }
    #[derive(serde::Deserialize)]
    struct Placement {
        id: String,
        position: [i32; 3],
    }
    #[derive(serde::Deserialize)]
    struct Dressing {
        placements: Vec<Placement>,
    }
    let dressing: Dressing = serde_json::from_str(include_str!(
        "../../../../content/greyhaven/dressing/rares.json"
    ))
    .unwrap();
    let signs_near = |at: [i32; 2], metres: f64| {
        dressing
            .placements
            .iter()
            .filter(|placement| {
                distance([placement.position[0], placement.position[2]], at) <= metres * 100.0
            })
            .count()
    };
    assert!(signs_near(IRONBACK_HOLLOW, 35.0) >= 3, "Ironback's hollow");
    for camp in DESERTER_CAMPS {
        assert!(signs_near(camp, 12.0) >= 3, "camp {camp:?}");
    }
    assert!(
        dressing
            .placements
            .iter()
            .all(|placement| placement.id.starts_with("ironback-")
                || placement.id.starts_with("deserter-"))
    );
}

/// Ironback falls to its tapper, who takes its named jerkin from the body and records it once;
/// a bystander who never fought it records nothing. Replay reaches the same state, recovery and a
/// saved character keep the entry, and its next life pays its loot and experience again but
/// records nothing more.
#[test]
fn ironback_is_recorded_once_by_its_tapper_through_replay_recovery_and_a_saved_character() {
    let start = zone(2);
    let start = place(&start, 2, [IRONBACK_HOLLOW[0] + 2_500, IRONBACK_HOLLOW[1]]);
    let before = beside_weakened(&start, IRONBACK_SPAWN);
    let mut fought =
        ZoneSimulation::from_snapshot(before.snapshot().unwrap(), Arc::clone(before.content()))
            .unwrap();
    kill(&mut fought, IRONBACK_SPAWN);

    let body = creature(&fought, IRONBACK_SPAWN);
    assert!(matches!(body.life, CreatureLife::Corpse { .. }));
    assert_eq!(body.tapped_by, Some(1));
    let loot = body.loot.expect("the tapper's loot");
    assert_eq!(loot.item.map(|stack| stack.item()), Some(IRONBACK_JERKIN));
    assert_eq!(recorded(&fought, 1), BTreeSet::from([IRONBACK_RARE]));
    assert!(
        recorded(&fought, 2).is_empty(),
        "a bystander records nothing"
    );
    let history = fought.reward_history().unwrap();
    assert!(!history.allows(
        1,
        RewardKey::Rare {
            rare: IRONBACK_RARE
        }
    ));
    assert!(history.allows(
        2,
        RewardKey::Rare {
            rare: IRONBACK_RARE
        }
    ));

    // Replay from before the kill reaches exactly the same state.
    let mut replay =
        ZoneSimulation::from_snapshot(before.snapshot().unwrap(), Arc::clone(before.content()))
            .unwrap();
    kill(&mut replay, IRONBACK_SPAWN);
    assert_eq!(replay.snapshot().unwrap(), fought.snapshot().unwrap());

    // Recovery and a saved character keep the entry.
    let recovered =
        ZoneSimulation::from_snapshot(fought.snapshot().unwrap(), Arc::clone(fought.content()))
            .unwrap();
    assert_eq!(recorded(&recovered, 1), BTreeSet::from([IRONBACK_RARE]));
    let record = recovered
        .capture_character(1, CharacterId::new("boar-hunter").unwrap())
        .unwrap();
    assert_eq!(record.rares, BTreeSet::from([IRONBACK_RARE]));
    let mut reloaded = zone(0);
    reloaded.admit_character(1, &record).unwrap();
    assert_eq!(recorded(&reloaded, 1), BTreeSet::from([IRONBACK_RARE]));

    // Its next life: loot again, no second entry.
    let respawned = edit(&recovered, |state| {
        let ironback = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == IRONBACK_SPAWN)
            .unwrap();
        let alive = creature(&before, IRONBACK_SPAWN);
        ironback.life = CreatureLife::Alive;
        ironback.generation += 1;
        ironback.position = alive.position;
        ironback.velocity = [0.0; 3];
        ironback.health = 1;
        ironback.ai = CreatureAi::Idle {
            timer: 0,
            destination: None,
        };
        ironback.threat.clear();
        ironback.tapped_by = None;
        ironback.claimed_at = None;
        ironback.loot = None;
        ironback.loot_party.clear();
    });
    let mut again = beside_weakened(&respawned, IRONBACK_SPAWN);
    kill(&mut again, IRONBACK_SPAWN);
    let body = creature(&again, IRONBACK_SPAWN);
    assert_eq!(
        body.loot
            .and_then(|loot| loot.item)
            .map(|stack| stack.item()),
        Some(IRONBACK_JERKIN)
    );
    assert_eq!(recorded(&again, 1), BTreeSet::from([IRONBACK_RARE]));
}

/// The Deserter's round passes each of his camps, with stops close enough to walk between around
/// obstacles, so he is found at different places as the zone's clock runs.
#[test]
fn the_deserters_round_passes_each_camp_on_the_track() {
    let content = greyhaven_vale::content();
    let rare = content.rare_of(DESERTER_SPAWN).unwrap();
    assert_eq!(rare.id, DESERTER_RARE);
    let route = rare.route().expect("the Deserter wanders");
    let stops: Vec<[i32; 2]> = route.stops.iter().map(|stop| stop.at).collect();
    for camp in DESERTER_CAMPS {
        assert!(stops.contains(&camp), "camp {camp:?}");
    }
    for (index, stop) in stops.iter().enumerate() {
        let next = stops[(index + 1) % stops.len()];
        assert!(
            distance(*stop, next) <= 3_000.0,
            "stops {index} and the next are {} units apart",
            distance(*stop, next)
        );
    }
    // He keeps each camp for minutes, and a whole round takes a quarter of an hour or more.
    let camp_ticks = route.stops[0].ticks;
    assert!(camp_ticks >= mmorpg_core::long_ticks_from_ms(120_000));
    assert!(route.round_ticks() >= u64::from(mmorpg_core::long_ticks_from_ms(900_000)));
    let homes: BTreeSet<[i32; 2]> = (0..route.round_ticks())
        .step_by(usize::try_from(camp_ticks).unwrap())
        .map(|tick| route.home(tick))
        .collect();
    assert!(homes.len() >= 3);
}

/// Unseen, the Deserter keeps his schedule: as each stop begins he is placed there. Watched from
/// a distance, he walks from his camp to the next stop himself, the same way on replay.
#[test]
fn the_deserter_keeps_his_round_unseen_and_walks_it_watched() {
    let content = greyhaven_vale::content();
    let route = content
        .rare_of(DESERTER_SPAWN)
        .unwrap()
        .route()
        .unwrap()
        .clone();
    let boundary = u64::from(route.stops[0].ticks);
    let first = route.stops[1].at;

    // Unseen: no player in the zone. Just before the first camp's time ends, he stands there;
    // a few ticks later he stands at the next stop.
    let empty = zone(0);
    let mut unseen = edit(&empty, |state| state.tick = boundary - 3);
    for _ in 0..6 {
        unseen.advance_tick().unwrap();
    }
    let at = xz(creature(&unseen, DESERTER_SPAWN).position);
    assert!(distance(at, first) <= 50.0, "{at:?} against {first:?}");

    // Watched from 45 m off, beyond his notice: he walks to the next stop.
    let watcher = [DESERTER_CAMPS[0][0] + 4_500, DESERTER_CAMPS[0][1] + 500];
    let watched = place(&zone(1), 1, watcher);
    let before = edit(&watched, |state| state.tick = boundary - 3);
    let walk = route.stops[1].ticks + 60;
    let mut walked =
        ZoneSimulation::from_snapshot(before.snapshot().unwrap(), Arc::clone(before.content()))
            .unwrap();
    let start = xz(creature(&walked, DESERTER_SPAWN).position);
    for _ in 0..walk {
        walked.advance_tick().unwrap();
    }
    let deserter = creature(&walked, DESERTER_SPAWN);
    assert!(
        matches!(deserter.ai, CreatureAi::Idle { .. }),
        "{:?}",
        deserter.ai
    );
    let at = xz(deserter.position);
    assert!(distance(start, first) > 1_000.0);
    assert!(
        distance(at, first) <= 400.0,
        "walked from {start:?} to {at:?}, not to {first:?}"
    );
    let mut replay =
        ZoneSimulation::from_snapshot(before.snapshot().unwrap(), Arc::clone(before.content()))
            .unwrap();
    for _ in 0..walk {
        replay.advance_tick().unwrap();
    }
    assert_eq!(replay.snapshot().unwrap(), walked.snapshot().unwrap());
}

/// The Deserter falls to his tapper wherever he is met and drops his faded cowl; he is recorded
/// once.
#[test]
fn the_deserter_drops_his_cowl_and_is_recorded() {
    let before = beside_weakened(&zone(1), DESERTER_SPAWN);
    let mut fought = before;
    kill(&mut fought, DESERTER_SPAWN);
    let body = creature(&fought, DESERTER_SPAWN);
    assert_eq!(
        body.loot
            .and_then(|loot| loot.item)
            .map(|stack| stack.item()),
        Some(DESERTER_COWL)
    );
    assert_eq!(recorded(&fought, 1), BTreeSet::from([DESERTER_RARE]));
}
