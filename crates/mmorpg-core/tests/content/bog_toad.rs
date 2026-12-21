//! The Bog Toad (#1000): two squat on the Heron Pool's dry rim, away from the wetlands' other
//! creatures. At range a toad casts Bog Spit for `Attack_A`'s 0.542 s up to the spit, and a
//! green glob flies to the player, so the bolt lands only when the glob arrives, after the cast;
//! a wall in its way stops it. Close in it hops: it crouches through `Attack_B`, hops 0.6 m to
//! the slam on the clip's contact and sits still after it. The same zone replays the fight
//! exactly, restored with a glob in the air too.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids::BOG_SPIT;
use mmorpg_core::physics::to_units;
use mmorpg_core::{
    CreatureAttack, CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, EntityRef,
    ProjectileKind, SpawnGrid, StaticCollider, TOAD_HOP_TICKS, TOAD_HOP_UNITS, TOAD_RECOVER_TICKS,
    ZoneAreas, ZoneContent, ZoneDefinition, ZoneEvent, ZoneId, ZoneSimulation, ability_by_id,
    contact_ticks,
};
use mmorpg_greyhaven::greyhaven_vale::{self, area_at, marsh, toad, units};
use support::arena::{self, NORTHWARD};

const TOAD: CreatureId = CreatureId::new(3_240);
/// Yaw 32 768 faces -Z, toward the origin.
const TOWARD_ORIGIN: u16 = 32_768;

/// The real Bog Toad template and its Bog Spit on flat ground 20 m north of the origin; with
/// `wall`, a 60 m wall across the line between it and a player placed 8 m south of it.
fn content(wall: bool) -> Arc<ZoneContent> {
    let template = greyhaven_vale::content()
        .creature_template(units::templates::BOG_TOAD)
        .unwrap()
        .clone();
    let mut colliders = arena::ground().colliders().to_vec();
    if wall {
        colliders.push(StaticCollider::over_footprint(
            2,
            [-3_000, 1_580],
            [3_000, 1_620],
            0,
            300,
        ));
    }
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [0, -5_000],
            columns: 32,
            spacing: 100,
        },
        colliders,
    )
    .unwrap();
    Arc::new(
        ZoneContent::new(
            definition,
            ZoneAreas::default(),
            vec![template],
            vec![CreatureSpawn {
                levels: Some([3, 3]),
                facing: TOWARD_ORIGIN,
                wander_radius: 0,
                ..arena::spawn(TOAD.get(), units::templates::BOG_TOAD, [0, 2_000])
            }],
            Vec::new(),
            arena::GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(vec![(units::templates::BOG_TOAD, BOG_SPIT)])
        .unwrap(),
    )
}

fn toad_state(zone: &ZoneSimulation) -> mmorpg_core::CanonicalCreatureSnapshot {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|creature| creature.creature_id == TOAD)
        .unwrap()
}

#[test]
fn bog_toads_squat_on_the_heron_pools_dry_rim() {
    let content = greyhaven_vale::content();
    let definition = greyhaven_vale::greyhaven_vale_definition();
    let pool = marsh::WATERS
        .iter()
        .find(|water| water.name == "Heron Pool")
        .unwrap();
    assert_eq!(pool.centre, toad::HERON_POOL);
    let toads: Vec<_> = content
        .creature_spawns()
        .iter()
        .filter(|spawn| spawn.template == units::templates::BOG_TOAD)
        .collect();
    assert_eq!(toads.len(), 2);
    for spawn in toads {
        let [x, z] = spawn.position;
        assert!(toad::SPAWN_IDS.contains(&spawn.id.get()));
        assert_eq!(area_at(x, z).unwrap().name(), "Marsh-Lake Wetlands");
        // Beyond the shore all round its wander disc, and on even ground.
        let reach = spawn.wander_radius + 40;
        for [dx, dz] in [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]] {
            let at = [x + dx * reach, z + dz * reach];
            assert!(
                pool.distance_q10(at[0], at[1]) > 1_024,
                "spawn {} stays out of the pool",
                spawn.id.get()
            );
            assert!(
                (definition.ground_at(at[0], at[1]) - definition.ground_at(x, z)).abs() <= 30,
                "spawn {} squats on even ground",
                spawn.id.get()
            );
        }
        for other in content.creature_spawns() {
            if other.template == units::templates::BOG_TOAD {
                continue;
            }
            let apart = (i64::from(other.position[0] - x).pow(2)
                + i64::from(other.position[1] - z).pow(2))
            .isqrt();
            assert!(
                apart > 3_000,
                "spawn {} stands {apart} from a toad",
                other.id.get()
            );
        }
    }
    let template = content
        .creature_template(units::templates::BOG_TOAD)
        .unwrap();
    assert_eq!(template.family, CreatureFamily::Toad);
    assert_eq!(template.behaviour, CreatureBehaviour::Aggressive);
    assert_eq!(
        content.creature_ability_of(CreatureId::new(3_240), template.id),
        Some(BOG_SPIT)
    );
    assert!(
        mmorpg_greyhaven::loot_table(template.id).is_some(),
        "it drops loot"
    );
}

/// One tick: the toad's feet, the distance to the player, the player's health, what the player
/// saw and whether a glob is in flight.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Tick {
    toad: [i32; 2],
    apart: i64,
    health: u32,
    cast: Option<u16>,
    spat: bool,
    began: Option<(CreatureAttack, u16)>,
    hit: Option<u16>,
    missed: bool,
    glob: bool,
}

fn observe(zone: &mut ZoneSimulation) -> Tick {
    let snapshot = zone.snapshot().unwrap();
    let [x, _, z] = to_units(toad_state(zone).position);
    let [px, _, pz] = to_units(snapshot.players[0].position);
    let source = EntityRef::Creature(TOAD);
    let mut tick = Tick {
        toad: [x, z],
        apart: (i64::from(px - x).pow(2) + i64::from(pz - z).pow(2)).isqrt(),
        health: snapshot.players[0].combat.health,
        cast: None,
        spat: false,
        began: None,
        hit: None,
        missed: false,
        glob: snapshot
            .projectiles
            .iter()
            .any(|shot| shot.owner == source && shot.kind == ProjectileKind::Nature),
    };
    for event in &zone.snapshot_for_player(1).unwrap().events {
        match *event {
            ZoneEvent::CastStarted {
                source: from,
                ability,
                ticks,
                ..
            } if from == source && ability == BOG_SPIT => tick.cast = Some(ticks),
            ZoneEvent::AbilityUsed {
                source: from,
                ability,
                ..
            } if from == source && ability == BOG_SPIT => tick.spat = true,
            ZoneEvent::CreatureAttackBegan {
                source: from,
                attack,
                contact,
            } if from == source => tick.began = Some((attack, contact)),
            ZoneEvent::DamageTaken {
                source: from,
                amount,
                ..
            } if from == source => tick.hit = Some(amount),
            ZoneEvent::Miss { source: from, .. } if from == source => tick.missed = true,
            _ => {}
        }
    }
    tick
}

/// A player placed `south` units south of the toad, standing for `ticks` ticks.
fn stand_off(wall: bool, south: f32, ticks: usize) -> Vec<Tick> {
    let content = content(wall);
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [0.0, 90.0, 2_000.0 - south];
    let mut zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    zone.apply_command(1, 1, arena::stand(NORTHWARD)).unwrap();
    (0..ticks)
        .map(|_| {
            zone.advance_tick().unwrap();
            observe(&mut zone)
        })
        .collect()
}

#[test]
fn at_range_it_spits_a_glob_that_lands_after_its_flight() {
    let spit = ability_by_id(BOG_SPIT).unwrap();
    // `Attack_A`'s spit 0.542 s in.
    assert_eq!(spit.cast.ticks(), mmorpg_core::ticks_from_ms(542));
    assert_eq!(spit.projectile, Some(ProjectileKind::Nature));
    let seen = stand_off(false, 800.0, mmorpg_core::golden::t30(300) as usize);
    let start = seen
        .iter()
        .position(|tick| tick.cast.is_some())
        .expect("it spits at a player 8 m off");
    assert_eq!(seen[start].cast, Some(spit.cast.ticks()));
    // A creature's cast resolves on its last tick, one short of its length: within a tick of
    // the clip's spit.
    let release = (start..seen.len())
        .find(|&at| seen[at].spat)
        .expect("the glob leaves");
    let wound = release - start;
    assert!(
        wound.abs_diff(usize::from(spit.cast.ticks())) <= 1,
        "the glob leaves {wound} ticks into the cast"
    );
    assert!(
        seen[start..release]
            .iter()
            .all(|tick| tick.hit.is_none() && !tick.glob),
        "nothing flies during the wind-up"
    );
    let landed = (release..seen.len())
        .find(|&at| seen[at].hit.is_some())
        .expect("the glob reaches the player");
    assert!(landed > release, "it lands after a visible flight");
    assert!(seen[release..landed].iter().all(|tick| tick.glob));
    let [low, high] = match spit.effect {
        mmorpg_core::AbilityEffect::Bolt { damage, .. } => damage,
        _ => unreachable!(),
    };
    let amount = u32::from(seen[landed].hit.unwrap());
    assert!(
        (u32::from(low)..=u32::from(high) * 2).contains(&amount),
        "{amount}"
    );
}

#[test]
fn a_wall_in_the_way_stops_the_spit() {
    let seen = stand_off(true, 800.0, mmorpg_core::golden::t30(150) as usize);
    assert!(
        seen.iter().all(|tick| tick.hit.is_none()),
        "no glob passes the wall"
    );
}

#[test]
fn up_close_it_hops_onto_its_target_on_the_clips_contact() {
    let contact = contact_ticks(CreatureFamily::Toad, CreatureAttack::Quick).unwrap();
    // `Attack_B`'s slam 0.583 s in, after 0.6 m of root travel from 0.25 s.
    assert_eq!(contact, mmorpg_core::ticks_from_ms(583));
    assert_eq!(TOAD_HOP_TICKS, contact - mmorpg_core::ticks_from_ms(250));
    assert_eq!(TOAD_RECOVER_TICKS, mmorpg_core::ticks_from_ms(1_000 - 583));
    let reach = i64::from(
        mmorpg_core::attack_reach(CreatureFamily::Toad) + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[0],
    );
    let seen = stand_off(false, 250.0, mmorpg_core::golden::t30(300) as usize);
    let mut hops = 0;
    for (start, tick) in seen.iter().enumerate() {
        let Some(began) = tick.began else {
            continue;
        };
        assert_eq!(began, (CreatureAttack::Quick, contact), "only its hop");
        let land = start + usize::from(contact);
        let Some(landed) = seen.get(land).filter(|landed| landed.health > 0) else {
            break;
        };
        assert!(tick.apart <= reach + i64::from(TOAD_HOP_UNITS) + 10);
        let take_off = land - usize::from(TOAD_HOP_TICKS);
        for crouch in &seen[start..take_off] {
            assert_eq!(crouch.toad, tick.toad, "it crouches still before the hop");
        }
        let hopped = (i64::from(landed.toad[0] - tick.toad[0]).pow(2)
            + i64::from(landed.toad[1] - tick.toad[1]).pow(2))
        .isqrt();
        assert!(hopped <= i64::from(TOAD_HOP_UNITS) + 10, "hopped {hopped}");
        assert!(
            landed.hit.is_some() || landed.missed,
            "it slams on its contact"
        );
        if let Some(window) = seen.get(land + 1..land + usize::from(TOAD_RECOVER_TICKS)) {
            for still in window {
                assert_eq!(still.toad, seen[land].toad, "it sits still after the slam");
            }
        }
        hops += 1;
    }
    assert!(hops >= 2, "{hops} hops");
}

#[test]
fn a_toad_fight_replays_exactly_and_restores_with_a_glob_in_the_air() {
    let length = mmorpg_core::golden::t30(300) as usize;
    assert_eq!(
        stand_off(false, 800.0, length),
        stand_off(false, 800.0, length)
    );

    let content = content(false);
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [0.0, 90.0, 1_200.0];
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    zone.apply_command(1, 1, arena::stand(NORTHWARD)).unwrap();
    let checkpoint = loop {
        zone.advance_tick().unwrap();
        if observe(&mut zone).glob {
            break zone.snapshot().unwrap();
        }
        assert!(
            zone.snapshot().unwrap().tick < 10_000,
            "the toad never spat"
        );
    };
    let mut restored = ZoneSimulation::from_snapshot(checkpoint, content).unwrap();
    let mut landed = false;
    for _ in 0..mmorpg_core::golden::t30(60) {
        zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        let seen = observe(&mut zone);
        landed |= seen.hit.is_some();
        assert_eq!(seen, observe(&mut restored));
        assert_eq!(zone.snapshot().unwrap(), restored.snapshot().unwrap());
    }
    assert!(landed, "the glob in the air landed after the restore");
}

/// A hop the player steps back out of misses and leaves the toad winded (#1770): through that
/// punish window it begins nothing, its Bog Spit neither (#1792), and spits only once its
/// breath is back.
#[test]
fn a_winded_toad_spits_only_once_its_breath_is_back() {
    let content = content(false);
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [0.0, 90.0, 2_000.0 - 150.0];
    let mut zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    let mut sequence = 1;
    zone.apply_command(1, sequence, arena::stand(NORTHWARD))
        .unwrap();
    let mut winded_ticks = 0;
    let mut spat_after = false;
    for _ in 0..mmorpg_core::golden::t30(300) {
        zone.advance_tick().unwrap();
        let seen = observe(&mut zone);
        let winded = toad_state(&zone).winded;
        // Back out of the hop as it begins, then stand where it missed.
        if seen.began.is_some() || seen.missed {
            sequence += 1;
            let command = if seen.missed {
                arena::stand(NORTHWARD)
            } else {
                arena::walk(TOWARD_ORIGIN)
            };
            zone.apply_command(1, sequence, command).unwrap();
        }
        if winded > 0 {
            winded_ticks += 1;
            assert_eq!(seen.cast, None, "a winded toad begins no spit");
        } else if winded_ticks > 0 && seen.cast.is_some() {
            spat_after = true;
        }
    }
    assert!(winded_ticks > 0, "the missed hop winded it");
    assert!(spat_after, "it spits once its breath is back");
}
