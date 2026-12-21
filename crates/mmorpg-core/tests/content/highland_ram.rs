//! The Highland Ram (#999): two graze a smooth slope on the Crown Foothills, off the roads and
//! away from the foothills' other creatures. A player who comes within 7 m is a threat: it
//! stands head down and stamping through its `Alert`, rushes 1.6 m along its facing to
//! `Attack_B`'s butt, and stands winded through the rest of the clip. A butt that lands shoves
//! the player 1.2 m on along the rush, a forced move the world resolves, so a wall behind the
//! player stops it. Stepping aside as it rushes dodges it, and the same zone replays the fight
//! exactly, restored mid-rush too.
use crate::support;

use std::sync::Arc;

use mmorpg_core::physics::to_units;
use mmorpg_core::{
    CreatureAi, CreatureAttack, CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn,
    EntityRef, RAM_ALERT_TICKS, RAM_RECOVER_TICKS, RAM_RUSH_TICKS, RAM_RUSH_UNITS, RAM_SHOVE_UNITS,
    StaticCollider, ZoneAreas, ZoneCommand, ZoneContent, ZoneDefinition, ZoneEvent, ZoneId,
    ZoneSimulation, contact_ticks,
};
use mmorpg_greyhaven::greyhaven_vale::{self, area_at, ram, road_distance, units, wilds};
use support::arena::{self, NORTHWARD};

const RAM: CreatureId = CreatureId::new(3_220);
/// Yaw 32 768 faces -Z, toward the origin.
const TOWARD_ORIGIN: u16 = 32_768;
/// Where a placed player stands: 6 m south of the ram, inside its territory.
const PLACED: f32 = 1_400.0;

/// The real Highland Ram template on flat ground, 20 m north of the origin facing it; with
/// `wall`, a wall across the player's placed spot's back, 10 cm behind them, and the spawn
/// grid moved clear of it.
fn content(wall: bool) -> Arc<ZoneContent> {
    let template = greyhaven_vale::content()
        .creature_template(units::templates::HIGHLAND_RAM)
        .unwrap()
        .clone();
    let ground = arena::ground();
    let definition = if wall {
        let mut colliders = ground.colliders().to_vec();
        colliders.push(StaticCollider::over_footprint(
            2,
            [-500, 1_300],
            [500, 1_360],
            0,
            300,
        ));
        ZoneDefinition::with_spawn_grid(
            mmorpg_core::STANDARD_GRAVITY,
            mmorpg_core::SpawnGrid {
                origin: [0, -5_000],
                columns: 32,
                spacing: 100,
            },
            colliders,
        )
        .unwrap()
    } else {
        ground
    };
    Arc::new(
        ZoneContent::new(
            definition,
            ZoneAreas::default(),
            vec![template],
            vec![CreatureSpawn {
                levels: Some([3, 3]),
                facing: TOWARD_ORIGIN,
                ..arena::spawn(RAM.get(), units::templates::HIGHLAND_RAM, [0, 2_000])
            }],
            Vec::new(),
            arena::GRAVEYARD,
        )
        .unwrap(),
    )
}

fn ram_state(zone: &ZoneSimulation) -> mmorpg_core::CanonicalCreatureSnapshot {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|creature| creature.creature_id == RAM)
        .unwrap()
}

#[test]
fn highland_rams_graze_a_foothill_slope_off_the_roads() {
    let content = greyhaven_vale::content();
    let definition = greyhaven_vale::greyhaven_vale_definition();
    let rams: Vec<_> = content
        .creature_spawns()
        .iter()
        .filter(|spawn| spawn.template == units::templates::HIGHLAND_RAM)
        .collect();
    assert_eq!(rams.len(), 2);
    for spawn in rams {
        let [x, z] = spawn.position;
        assert!(ram::SPAWN_IDS.contains(&spawn.id.get()));
        assert_eq!(area_at(x, z).unwrap().id(), wilds::CROWN_FOOTHILLS);
        assert!(
            road_distance(x, z) > 2_500,
            "spawn {} lies off the roads",
            spawn.id.get()
        );
        for other in content.creature_spawns() {
            if other.template == units::templates::HIGHLAND_RAM {
                continue;
            }
            let apart = (i64::from(other.position[0] - x).pow(2)
                + i64::from(other.position[1] - z).pow(2))
            .isqrt();
            assert!(
                apart > 2_500,
                "spawn {} stands {apart} from a ram",
                other.id.get()
            );
        }
        // A slope, not a cliff: across its grazing ground the grade stays walkable and the
        // footing even, so its rush and a player's retreat both have room.
        let here = definition.ground_at(x, z);
        let mut steepest = 0;
        for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            let reach = spawn.wander_radius + 800;
            let there = definition.ground_at(x + dx * reach, z + dz * reach);
            steepest = steepest.max((there - here).abs() * 100 / reach);
        }
        assert!(
            (5..=40).contains(&steepest),
            "spawn {} grazes a {steepest}% grade",
            spawn.id.get()
        );
    }
    let template = content
        .creature_template(units::templates::HIGHLAND_RAM)
        .unwrap();
    assert_eq!(template.family, CreatureFamily::Ram);
    assert_eq!(template.behaviour, CreatureBehaviour::Neutral);
    assert!(template.family.territorial() && template.family.shoves_on_contact());
    assert!(!template.is_large(), "a ram shoves only with its butt");
    assert!(
        mmorpg_greyhaven::loot_table(template.id).is_some(),
        "it drops loot"
    );
}

/// One tick of the fight: the ram's and the player's XZ feet, their distance and what the
/// player saw.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Tick {
    ram: [i32; 2],
    player: [i32; 2],
    apart: i64,
    health: u32,
    began: Option<(CreatureAttack, u16)>,
    hit: Option<(u16, bool)>,
    missed: bool,
}

fn observe(zone: &mut ZoneSimulation) -> Tick {
    let snapshot = zone.snapshot().unwrap();
    let [x, _, z] = to_units(ram_state(zone).position);
    let [px, _, pz] = to_units(snapshot.players[0].position);
    let source = EntityRef::Creature(RAM);
    let mut tick = Tick {
        ram: [x, z],
        player: [px, pz],
        apart: (i64::from(px - x).pow(2) + i64::from(pz - z).pow(2)).isqrt(),
        health: snapshot.players[0].combat.health,
        began: None,
        hit: None,
        missed: false,
    };
    for event in &zone.snapshot_for_player(1).unwrap().events {
        match *event {
            ZoneEvent::CreatureAttackBegan {
                source: from,
                attack,
                contact,
            } if from == source => tick.began = Some((attack, contact)),
            ZoneEvent::DamageTaken {
                source: from,
                amount,
                critical,
                ..
            } if from == source => tick.hit = Some((amount, critical)),
            ZoneEvent::Miss { source: from, .. } if from == source => tick.missed = true,
            _ => {}
        }
    }
    tick
}

/// The player walks up to the ram from the origin until it engages, then stands for `ticks`
/// ticks; with `dodge` they step aside as each rush takes off.
fn fight(ticks: usize, dodge: bool) -> Vec<Tick> {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content(false)).unwrap();
    zone.add_player(1).unwrap();
    let mut sequence = 1;
    let mut command = |zone: &mut ZoneSimulation, command: ZoneCommand| {
        zone.apply_command(1, sequence, command).unwrap();
        sequence += 1;
    };
    command(&mut zone, arena::walk(NORTHWARD));
    let mut engaged = false;
    let mut seen = Vec::new();
    for _ in 0..20_000 {
        if !engaged && ram_state(&zone).ai == CreatureAi::Engaged {
            engaged = true;
            command(&mut zone, arena::stand(NORTHWARD));
        }
        if dodge
            && ram_state(&zone)
                .attack
                .is_some_and(|attack| attack.contact == RAM_RUSH_TICKS + 1)
        {
            command(
                &mut zone,
                ZoneCommand::Move {
                    forward: 0,
                    strafe: 1,
                    facing: NORTHWARD,
                },
            );
        }
        zone.advance_tick().unwrap();
        if engaged {
            seen.push(observe(&mut zone));
            if seen.len() == ticks {
                return seen;
            }
        }
    }
    panic!("the ram never engaged");
}

#[test]
fn the_ram_stamps_rushes_butts_on_contact_and_stands_winded() {
    let contact = contact_ticks(CreatureFamily::Ram, CreatureAttack::Quick).unwrap();
    // `Alert`'s 1 s, then `Attack_B`'s butt 0.542 s in after 1.6 m of root travel from 0.25 s.
    assert_eq!(contact, mmorpg_core::ticks_from_ms(1_542));
    assert_eq!(
        RAM_RUSH_TICKS,
        contact - mmorpg_core::ticks_from_ms(1_250),
        "it rushes in the clip's root-travel window"
    );
    assert!(RAM_ALERT_TICKS + RAM_RUSH_TICKS <= contact);
    let template = content(false)
        .creature_template(units::templates::HIGHLAND_RAM)
        .unwrap()
        .clone();
    let [low, high] = template.damage_at(3);
    let reach = i64::from(
        mmorpg_core::attack_reach(CreatureFamily::Ram) + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[0],
    );

    let seen = fight(mmorpg_core::golden::t30(600) as usize, false);
    let (mut rushes, mut hits) = (0, 0);
    for (start, tick) in seen.iter().enumerate() {
        let Some((attack, ticks)) = tick.began else {
            continue;
        };
        assert_eq!(
            (attack, ticks),
            (CreatureAttack::Quick, contact),
            "only its rush"
        );
        let land = start + usize::from(contact);
        let Some(landed) = seen.get(land).filter(|landed| landed.health > 0) else {
            break;
        };
        assert!(tick.apart <= reach + i64::from(RAM_RUSH_UNITS) + 10);
        // Head down and still through the stamping, then the rush.
        let take_off = land - usize::from(RAM_RUSH_TICKS);
        for alert in &seen[start..take_off] {
            assert_eq!(alert.ram, tick.ram, "it stands still through its warning");
        }
        let rushed = (i64::from(landed.ram[0] - tick.ram[0]).pow(2)
            + i64::from(landed.ram[1] - tick.ram[1]).pow(2))
        .isqrt();
        let gap = (tick.apart - reach).max(0);
        assert!(
            rushed >= gap - 15 && rushed <= gap + 25,
            "rushed {rushed} over a {gap} gap"
        );
        for between in &seen[start + 1..land] {
            assert!(between.hit.is_none() && !between.missed);
        }
        assert!(
            landed.hit.is_some() || landed.missed,
            "it lands on its contact"
        );
        if let Some((amount, critical)) = landed.hit {
            let ceiling = if critical { high * 2 } else { high };
            assert!((low..=ceiling).contains(&amount), "a butt deals {amount}");
            hits += 1;
        }
        // It stands winded through its recovery: the opening to hit back.
        if let Some(window) = seen.get(land + 1..land + usize::from(RAM_RECOVER_TICKS)) {
            for still in window {
                assert_eq!(still.ram, seen[land].ram, "it recovers in place");
            }
        }
        rushes += 1;
    }
    assert!(rushes >= 4 && hits >= 1, "{rushes} rushes, {hits} hits");
}

#[test]
fn a_landed_butt_shoves_the_player_on_along_the_rush_and_a_miss_does_not() {
    let seen = fight(mmorpg_core::golden::t30(600) as usize, false);
    let settle = usize::from(mmorpg_core::KNOCKBACK_TICKS) + 4;
    let (mut shoves, mut misses) = (0, 0);
    for (at, tick) in seen.iter().enumerate() {
        if tick.hit.is_none() && !tick.missed {
            continue;
        }
        let Some(after) = seen.get(at + settle).filter(|after| after.health > 0) else {
            break;
        };
        let before = seen[at - 1].player;
        // The ram faces the player down -Z; the shove carries them on that way.
        let along = before[1] - after.player[1];
        let across = (after.player[0] - before[0]).abs();
        if tick.hit.is_some() {
            assert!(
                (RAM_SHOVE_UNITS - 20..=RAM_SHOVE_UNITS + 20).contains(&along) && across < 20,
                "a landed butt shoved the player {along} along and {across} across"
            );
            shoves += 1;
        } else {
            assert!(
                along.abs() < 5 && across < 5,
                "a miss moved the player {along}"
            );
            misses += 1;
        }
    }
    assert!(shoves >= 1, "{shoves} shoves, {misses} misses");
}

/// A player placed 6 m south of the ram, standing; with `wall`, a wall 10 cm behind them. The
/// player's feet after the first landed butt has settled, and where they stood before it.
fn first_shove(wall: bool) -> ([i32; 2], [i32; 2]) {
    let content = content(wall);
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [0.0, 90.0, PLACED];
    let mut zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    zone.apply_command(1, 1, arena::stand(NORTHWARD)).unwrap();
    let mut before = observe(&mut zone).player;
    for _ in 0..10_000 {
        zone.advance_tick().unwrap();
        let tick = observe(&mut zone);
        if tick.hit.is_some() {
            for _ in 0..usize::from(mmorpg_core::KNOCKBACK_TICKS) + 4 {
                zone.advance_tick().unwrap();
            }
            return (before, observe(&mut zone).player);
        }
        before = tick.player;
    }
    panic!("the ram never landed a butt");
}

#[test]
fn a_wall_behind_the_player_stops_the_shove() {
    let (before, after) = first_shove(false);
    assert!(
        before[1] - after[1] >= RAM_SHOVE_UNITS - 20,
        "{before:?} -> {after:?}"
    );
    let (before, after) = first_shove(true);
    assert!(
        before[1] - after[1] <= 15 && after[1] >= 1_360,
        "the wall at z = 1360 held: {before:?} -> {after:?}"
    );
}

#[test]
fn stepping_aside_as_it_rushes_dodges_the_butt() {
    let contact = usize::from(contact_ticks(CreatureFamily::Ram, CreatureAttack::Quick).unwrap());
    let seen = fight(mmorpg_core::golden::t30(200) as usize, true);
    let start = seen.iter().position(|tick| tick.began.is_some()).unwrap();
    let landed = &seen[start + contact];
    assert!(landed.missed && landed.hit.is_none(), "the rush goes past");
}

#[test]
fn a_ram_fight_replays_exactly_and_restores_mid_rush() {
    let length = mmorpg_core::golden::t30(300) as usize;
    assert_eq!(fight(length, false), fight(length, false));

    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content(false)).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = false;
    let checkpoint = loop {
        if !engaged && ram_state(&zone).ai == CreatureAi::Engaged {
            engaged = true;
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        observe(&mut zone);
        if ram_state(&zone)
            .attack
            .is_some_and(|attack| attack.contact == RAM_RUSH_TICKS / 2)
        {
            break zone.snapshot().unwrap();
        }
        assert!(
            zone.snapshot().unwrap().tick < 10_000,
            "the ram never rushed"
        );
    };
    let mut restored = ZoneSimulation::from_snapshot(checkpoint, content(false)).unwrap();
    let mut landed = false;
    for _ in 0..mmorpg_core::golden::t30(120) {
        zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        let seen = observe(&mut zone);
        landed |= seen.hit.is_some() || seen.missed;
        assert_eq!(seen, observe(&mut restored));
        assert_eq!(zone.snapshot().unwrap(), restored.snapshot().unwrap());
    }
    assert!(landed, "the pending rush landed after the restore");
}
