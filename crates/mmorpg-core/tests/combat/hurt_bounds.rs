//! Whole-body bounds (#1653, Atlas 5.2.i1653): attacks rule a body out by its bound before
//! placing its volumes, and that changes only the work. The same fights run with the bounds on
//! and off land the same blows on the same bodies on the same ticks, in the same order.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CanonicalZoneSnapshot, CreatureBehaviour, CreatureFamily, CreatureSpawn, CreatureTemplate,
    CreatureTemplateId, EntityRef, ZoneContent, ZoneEvent, ZoneId, ZoneSimulation, ZoneSnapshot,
};
use support::arena;

#[path = "../support/hurt_step.rs"]
mod workload;

const NORTH: u16 = 0;

/// Every tick's canonical state and each fighter's view: everything an outcome reaches.
type Record = Vec<(CanonicalZoneSnapshot, Vec<ZoneSnapshot>)>;

/// The work the run did, summed over its ticks.
#[derive(Debug, Default)]
struct Work {
    bound_tests: usize,
    rejections: usize,
    bodies: usize,
    distance_evaluations: usize,
}

/// Runs `ticks` ticks of `zone` with every one of its `fighters` pressing its swing each tick.
fn run(mut zone: ZoneSimulation, fighters: usize, ticks: usize, bounds: bool) -> (Record, Work) {
    zone.use_hurt_bounds(bounds);
    let mut record = Vec::new();
    let mut work = Work::default();
    for tick in 0..ticks {
        workload::swing(&mut zone, fighters, tick + 100).unwrap();
        zone.advance_tick().unwrap();
        let done = zone.tick_work();
        work.bound_tests += done.hurt_bound_tests;
        work.rejections += done.hurt_bound_rejections;
        work.bodies += done.hurt_bodies_placed;
        work.distance_evaluations += done.hurt_distance_evaluations;
        let views = (1..=fighters)
            .map(|player| {
                zone.snapshot_for_player(u32::try_from(player).unwrap())
                    .unwrap()
            })
            .collect();
        record.push((zone.snapshot().unwrap(), views));
    }
    (record, work)
}

/// The fighters' blows that landed over the record.
fn landed(record: &Record) -> usize {
    record
        .iter()
        .flat_map(|(_, views)| views.iter().flat_map(|view| view.events.iter()))
        .filter(|event| {
            matches!(
                event,
                ZoneEvent::AttackPerformed {
                    source: EntityRef::Player(_),
                    target: Some(_),
                }
            )
        })
        .count()
}

/// Ticks on which a creature's blow or bite took health off a fighter.
fn fighters_hurt(record: &Record) -> usize {
    record
        .windows(2)
        .filter(|pair| {
            pair[0]
                .0
                .players
                .iter()
                .zip(&pair[1].0.players)
                .any(|(before, after)| after.combat.health < before.combat.health)
        })
        .count()
}

/// Asserts the two runs match tick by tick, naming the first tick they part.
fn assert_same(on: &Record, off: &Record) {
    assert_eq!(on.len(), off.len());
    for (tick, (with, without)) in on.iter().zip(off).enumerate() {
        assert!(
            with.1 == without.1,
            "tick {tick}: the fighters' views differ"
        );
        assert!(
            with.0 == without.0,
            "tick {tick}: the canonical state differs"
        );
    }
}

/// Fighters in a crowd (the `hurt-test` workload's): each strikes its wolf, which fights back
/// with its bite, so a bite meets a fighter whose arms reach out in its strike, while eight
/// bystanders stand round each fight inside the strikes' broad reach.
#[test]
fn a_crowded_fight_lands_the_same_blows_with_the_bounds_on_and_off() {
    let (pairs, crowd, ticks) = (4, 8, 240);
    let zone = || workload::warm_zone(pairs, 16, crowd).unwrap();
    let (on, with) = run(zone(), pairs, ticks, true);
    let (off, without) = run(zone(), pairs, ticks, false);
    assert_same(&on, &off);
    println!("crowded fight, bounds on: {with:?}; off: {without:?}");
    assert!(landed(&on) >= pairs, "the fighters' blows land");
    assert!(fighters_hurt(&on) > 0, "the wolves bite back");
    assert!(with.rejections > 0 && without.bound_tests == 0);
    assert!(with.bodies < without.bodies, "{with:?} {without:?}");
}

const WOLF: CreatureTemplateId = arena::WOLF;
const BOAR: CreatureTemplateId = arena::BOAR;
const MARAUDER: CreatureTemplateId = CreatureTemplateId::new(3);

/// Where fighter `index` stands: rows of six, 8 m apart, clear of the spawn slots.
fn post(index: usize) -> [i32; 2] {
    let index = i32::try_from(index).unwrap();
    [(index % 6) * 800 - 6_000, -(index / 6) * 800 - 1_000]
}

/// Fighter `index`'s target: a wolf, a boar or a marauder in turn, across and ahead of it in
/// steps through the edge of the fist's reach, each turned its own way.
fn target(index: usize) -> ([i32; 2], u16, CreatureTemplateId) {
    let across = [-110, -55, 0, 45, 95, 150][index % 6];
    let ahead = [70, 125, 180, 240][index / 6];
    let [x, z] = post(index);
    let facing = u16::try_from(index * 9_973 % 65_536).unwrap();
    let template = [WOLF, BOAR, MARAUDER][index % 3];
    ([x + across, z + ahead], facing, template)
}

fn boundary_zone(fighters: usize) -> ZoneSimulation {
    let neutral = |template: CreatureTemplate| CreatureTemplate {
        behaviour: CreatureBehaviour::Neutral,
        ..template
    };
    let templates = vec![
        neutral(arena::wolf(400, [1, 1])),
        CreatureTemplate {
            health: 400,
            ..arena::boar()
        },
        neutral(CreatureTemplate {
            id: MARAUDER,
            name: "Test Marauder".into(),
            family: CreatureFamily::Marauder,
            ..arena::wolf(400, [1, 1])
        }),
    ];
    let spawns = (0..fighters)
        .map(|index| {
            let (position, facing, template) = target(index);
            CreatureSpawn {
                facing,
                ..arena::spawn(u32::try_from(index + 1).unwrap(), template, position)
            }
        })
        .collect();
    let content: Arc<ZoneContent> = Arc::new(
        ZoneContent::new(
            arena::ground(),
            Default::default(),
            templates,
            spawns,
            vec![],
            arena::GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(Default::default())
        .unwrap(),
    );
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    for player in 1..=fighters {
        zone.add_player(u32::try_from(player).unwrap()).unwrap();
    }
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    for (index, player) in state.players.iter_mut().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let [x, z] = post(index).map(|axis| axis as f32);
        player.position = [x, 90.0, z];
        player.facing = NORTH;
    }
    let mut zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    for _ in 0..4 {
        zone.advance_tick().unwrap();
    }
    zone
}

/// Targets in steps through the edge of the fist's reach and beside its path, beasts and
/// humanoids, each turned its own way: some are struck, some never, and those struck fight
/// back with bites and with a marauder's traced sword, all alike with the bounds on and off.
#[test]
fn contacts_at_the_edge_of_a_strike_land_alike_with_the_bounds_on_and_off() {
    let (fighters, ticks) = (24, 240);
    let (on, with) = run(boundary_zone(fighters), fighters, ticks, true);
    let (off, without) = run(boundary_zone(fighters), fighters, ticks, false);
    assert_same(&on, &off);
    println!("edge contacts, bounds on: {with:?}; off: {without:?}");
    let last = &on.last().expect("ticks").0;
    let struck = last
        .creatures
        .iter()
        .filter(|creature| creature.health < 400)
        .count();
    assert!(
        (1..fighters).contains(&struck),
        "some targets at the edge are struck and some never: {struck}"
    );
    assert!(fighters_hurt(&on) > 0, "struck targets strike back");
    assert!(with.rejections > 0, "{with:?}");
}

/// The broad reach every candidate query widens by covers every Greyhaven creature's whole-body
/// bound (#1653): no body any volume of which an attack could reach is left out before its
/// bound is tested. Moved from core's unit tests (#1633), which keep the players, minions and
/// companions.
#[test]
fn the_broad_reach_covers_every_greyhaven_creatures_bound() {
    use mmorpg_core::hurt::{BodyPlan, HurtBound};
    use mmorpg_core::hurt_volume::{HURT_BROAD_UNITS, family_plan};
    use mmorpg_greyhaven::{greyhaven_vale, redbrand_depths, seam_test};

    for content in [
        greyhaven_vale::content(),
        redbrand_depths::content(),
        seam_test::west(),
        seam_test::east(),
    ] {
        for template in content.creature_templates() {
            let half = template.half_extents;
            let plan = match template.prop() {
                Some(mmorpg_core::PropKind::TrainingDummy) => Some(BodyPlan::Dummy),
                Some(_) => None,
                None => family_plan(template.family),
            };
            let bound = match plan {
                Some(plan) => {
                    HurtBound::of_plan(plan, mmorpg_core::physics::Vec3i::ZERO, 2 * half[1])
                }
                None => HurtBound::of_box([0, 0, 0], half),
            };
            assert!(
                bound.radius <= HURT_BROAD_UNITS,
                "{} ({plan:?}, {half:?}) reaches {} units from its centre",
                template.name,
                bound.radius
            );
        }
    }
}
