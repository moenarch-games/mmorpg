//! The Millbrook Badger (#998): it keeps a sett off Millbrook's field, away from the roads and
//! the field's marauders, and is neutral, so a player may watch it from 4 m. Crowding the sett
//! within 3 m starts a fight. From its reach it rises out of its guard into a flurry: one
//! `CreatureAttackBegan`, `Attack_A`'s claw on its contact, then `Attack_B`'s bite on its own,
//! holding its ground through both and an open recovery. Its front guard turns a Warden's swing
//! only while it hunkers between flurries; through a flurry and its recovery the same swing
//! lands. The same zone replays the fight exactly, restored between the claw and the bite too.
use crate::support;

use std::sync::Arc;

use mmorpg_core::physics::to_units;
use mmorpg_core::{
    BADGER_BITE_CONTACT_TICKS, BADGER_CLAW_CONTACT_TICKS, BADGER_RECOVER_TICKS, CreatureAi,
    CreatureAttack, CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, EntityRef,
    SETT_RADIUS_UNITS, ZoneAreas, ZoneCommand, ZoneContent, ZoneEvent, ZoneId, ZoneSimulation,
    contact_ticks, follow_up,
};
use mmorpg_greyhaven::greyhaven_vale::{self, area_at, badger, road_distance, units};
use support::arena::{self, NORTHWARD};

const BADGER: CreatureId = CreatureId::new(3_200);
const WARDEN: u8 = 0;
/// Yaw 32 768 faces -Z, toward the origin.
const TOWARD_ORIGIN: u16 = 32_768;
/// The sett's generated collider (`content/greyhaven/dressing/millbrook-sett.json`).
const SETT_COLLIDER: u32 = 65_146;

/// The real Millbrook Badger template, guard and all, on flat ground 20 m north of the origin,
/// facing it.
fn content() -> Arc<ZoneContent> {
    let template = greyhaven_vale::content()
        .creature_template(units::templates::MILLBROOK_BADGER)
        .unwrap()
        .clone();
    Arc::new(
        ZoneContent::new(
            arena::ground(),
            ZoneAreas::default(),
            vec![template],
            vec![CreatureSpawn {
                levels: Some([2, 2]),
                facing: TOWARD_ORIGIN,
                ..arena::spawn(BADGER.get(), units::templates::MILLBROOK_BADGER, [0, 2_000])
            }],
            Vec::new(),
            arena::GRAVEYARD,
        )
        .unwrap()
        .with_shielded(vec![units::templates::MILLBROOK_BADGER])
        .unwrap(),
    )
}

fn badger_state(zone: &ZoneSimulation) -> mmorpg_core::CanonicalCreatureSnapshot {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|creature| creature.creature_id == BADGER)
        .unwrap()
}

#[test]
fn the_millbrook_badger_keeps_a_sett_off_the_field_and_roads() {
    let content = greyhaven_vale::content();
    let badgers: Vec<_> = content
        .creature_spawns()
        .iter()
        .filter(|spawn| spawn.template == units::templates::MILLBROOK_BADGER)
        .collect();
    assert_eq!(badgers.len(), 1, "one badger, one sett");
    let spawn = badgers[0];
    let [x, z] = spawn.position;
    assert!(badger::SPAWN_IDS.contains(&spawn.id.get()));
    assert_eq!(area_at(x, z).unwrap().name(), "Millbrook Farm");
    assert!(road_distance(x, z) > 1_500, "it lies off the roads");
    for other in content.creature_spawns() {
        if other.id == spawn.id {
            continue;
        }
        let apart = (i64::from(other.position[0] - x).pow(2)
            + i64::from(other.position[1] - z).pow(2))
        .isqrt();
        assert!(
            apart > 1_500,
            "spawn {} stands {apart} from the badger",
            other.id.get()
        );
    }
    // The sett's mouth stands behind it, clear of everywhere it noses about.
    let template = content
        .creature_template(units::templates::MILLBROOK_BADGER)
        .unwrap();
    let definition = greyhaven_vale::greyhaven_vale_definition();
    let sett = definition
        .static_meshes()
        .iter()
        .find(|mesh| mesh.id == SETT_COLLIDER)
        .expect("the sett's collision is generated from its art")
        .bounds()
        .unwrap();
    let west_face = sett.position[0] - sett.half_extents[0];
    assert!(
        west_face > x + template.half_extents[0] + spawn.wander_radius,
        "the sett's bank at {west_face} stays clear of the badger's ground"
    );
    assert!(
        (sett.position[2] - z).abs() < 50,
        "it noses at the sett's mouth"
    );

    assert_eq!(template.family, CreatureFamily::Badger);
    assert_eq!(template.behaviour, CreatureBehaviour::Neutral);
    assert!(template.family.territorial() && template.family.guard_drops_to_attack());
    assert!(
        content.is_shielded(template.id),
        "it hunkers behind a guard"
    );
    assert!(
        mmorpg_greyhaven::loot_table(template.id).is_some(),
        "it drops loot"
    );
}

/// One tick of the fight: the badger's XZ feet, its distance to the player, the player's
/// health and what the player saw.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Tick {
    badger: [i32; 2],
    apart: i64,
    health: u32,
    began: Option<(CreatureAttack, u16)>,
    hit: Option<(u16, bool)>,
    missed: bool,
}

fn observe(zone: &mut ZoneSimulation) -> Tick {
    let snapshot = zone.snapshot().unwrap();
    let [x, _, z] = to_units(badger_state(zone).position);
    let [px, _, pz] = to_units(snapshot.players[0].position);
    let source = EntityRef::Creature(BADGER);
    let mut tick = Tick {
        badger: [x, z],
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

/// The player walks to 4 m from the badger and watches it for 10 s, then walks on until it
/// engages and stands there for `ticks` ticks: the distance it engaged at and what followed.
fn fight(ticks: usize) -> (i64, Vec<Tick>) {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content()).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    while observe(&mut zone).apart > 400 {
        zone.advance_tick().unwrap();
    }
    zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
    for _ in 0..mmorpg_core::golden::t30(300) {
        zone.advance_tick().unwrap();
        assert!(
            matches!(badger_state(&zone).ai, CreatureAi::Idle { .. }),
            "a badger lets a player watch it from 4 m"
        );
    }
    zone.apply_command(1, 3, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = None;
    let mut seen = Vec::new();
    for _ in 0..20_000 {
        if engaged.is_none() && badger_state(&zone).ai == CreatureAi::Engaged {
            engaged = Some(observe(&mut zone).apart);
            zone.apply_command(1, 4, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        if let Some(at) = engaged {
            seen.push(observe(&mut zone));
            if seen.len() == ticks {
                return (at, seen);
            }
        }
    }
    panic!("the badger never engaged");
}

#[test]
fn crowding_the_sett_starts_a_claw_then_bite_flurry_on_the_clips_contacts() {
    // `Attack_A`'s claw 0.292 s in, then `Attack_B`'s bite 0.458 s into a clip played straight
    // after `Attack_A`'s 0.667 s, and the rest of `Attack_B` (0.917 s) as its recovery.
    let claw = contact_ticks(CreatureFamily::Badger, CreatureAttack::Quick).unwrap();
    let bite = contact_ticks(CreatureFamily::Badger, CreatureAttack::Heavy).unwrap();
    assert_eq!(claw, mmorpg_core::ticks_from_ms(292));
    assert_eq!(bite, mmorpg_core::ticks_from_ms(667 + 458));
    assert_eq!(
        (claw, bite),
        (BADGER_CLAW_CONTACT_TICKS, BADGER_BITE_CONTACT_TICKS)
    );
    assert_eq!(
        follow_up(CreatureFamily::Badger, CreatureAttack::Quick),
        Some((CreatureAttack::Heavy, bite - claw))
    );
    assert_eq!(
        BADGER_BITE_CONTACT_TICKS + BADGER_RECOVER_TICKS,
        mmorpg_core::ticks_from_ms(667 + 917)
    );
    let template = content()
        .creature_template(units::templates::MILLBROOK_BADGER)
        .unwrap()
        .clone();
    assert!(
        template.swing_ticks > bite + BADGER_RECOVER_TICKS,
        "it hunkers again between flurries"
    );
    let [low, high] = template.damage_at(2);

    let (engaged_at, seen) = fight(mmorpg_core::golden::t30(600) as usize);
    assert!(
        engaged_at <= i64::from(SETT_RADIUS_UNITS) && engaged_at > 200,
        "it took a player at {engaged_at} for a threat"
    );
    let (claw, bite) = (usize::from(claw), usize::from(bite));
    let mut flurries = 0;
    let mut hits = [0, 0];
    for (start, tick) in seen.iter().enumerate() {
        let Some(began) = tick.began else {
            continue;
        };
        assert_eq!(
            began,
            (CreatureAttack::Quick, BADGER_CLAW_CONTACT_TICKS),
            "one began opens the flurry at its claw"
        );
        // A player who stands and takes every flurry falls in the end; the fight up to then.
        let Some(window) = seen
            .get(start..=start + bite + usize::from(BADGER_RECOVER_TICKS))
            .filter(|window| window.iter().all(|step| step.health > 0))
        else {
            break;
        };
        for (offset, step) in window.iter().enumerate().skip(1) {
            let lands = step.hit.is_some() || step.missed;
            assert_eq!(
                lands,
                offset == claw || offset == bite,
                "the flurry lands only on its claw and bite, not {offset} ticks in"
            );
            assert!(step.began.is_none(), "no second began inside a flurry");
            assert_eq!(
                step.badger, tick.badger,
                "it holds its ground through the flurry"
            );
        }
        for (blow, ([low, high], at)) in [([low, high], claw), ([low * 3 / 2, high * 3 / 2], bite)]
            .into_iter()
            .enumerate()
        {
            if let Some((amount, critical)) = window[at].hit {
                let ceiling = if critical { high * 2 } else { high };
                assert!(
                    (low..=ceiling).contains(&amount),
                    "blow {blow} dealt {amount}, outside {low}..={ceiling}"
                );
                hits[blow] += 1;
            }
        }
        flurries += 1;
    }
    assert!(
        flurries >= 4 && hits[0] >= 1 && hits[1] >= 1,
        "{flurries} flurries, {hits:?} claw and bite hits"
    );
}

/// Whether the badger stands open: winding a blow of its flurry, or in the recovery after it.
fn open(state: &mmorpg_core::CanonicalCreatureSnapshot, swing_ticks: u16) -> bool {
    state.attack.is_some()
        || swing_ticks.saturating_sub(state.swing_timer)
            < BADGER_BITE_CONTACT_TICKS + BADGER_RECOVER_TICKS
}

/// A level-1 Warden standing at `at` (XZ units) swings at the badger whenever they may, for
/// `seconds`: each landed (`true`) or turned (`false`) swing, with whether the badger stood
/// open on its tick, and the zone at the end.
fn swings_from(at: [f32; 2], seconds: u64) -> (Vec<(bool, bool)>, ZoneSimulation) {
    let content = content();
    let swing_ticks = content
        .creature_template(units::templates::MILLBROOK_BADGER)
        .unwrap()
        .swing_ticks;
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(
        1,
        1,
        ZoneCommand::ChooseClass {
            class: WARDEN,
            sex: 0,
        },
    )
    .unwrap();
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [at[0], 90.0, at[1]];
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    let target = EntityRef::Creature(BADGER);
    let (mut outcomes, mut sequence) = (Vec::new(), 1);
    for _ in 0..mmorpg_core::golden::t30(30 * seconds) {
        if let Some(swing) = arena::swing_at(&zone, 1, target) {
            sequence += 1;
            zone.apply_command(1, sequence, swing).unwrap();
        }
        let before = open(&badger_state(&zone), swing_ticks);
        zone.advance_tick().unwrap();
        let after = open(&badger_state(&zone), swing_ticks);
        for event in zone.snapshot_for_player(1).unwrap().events {
            match event {
                ZoneEvent::Blocked { target: hit, .. } if hit == target => {
                    assert!(
                        !(before && after),
                        "a swing turned while the badger stood open"
                    );
                    outcomes.push((false, before || after));
                }
                ZoneEvent::DamageDealt { target: hit, .. } if hit == target => {
                    outcomes.push((true, before || after));
                }
                _ => {}
            }
        }
    }
    (outcomes, zone)
}

#[test]
fn its_guard_turns_blows_between_flurries_and_drops_through_them() {
    let full =
        badger_state(&ZoneSimulation::with_content(ZoneId::new(9), content()).unwrap()).health;
    // Head-on, at its sett: a swing that finds it hunkered is turned (`swings_from` checks it
    // never stood open), and one into a flurry or its recovery lands.
    let (front, zone) = swings_from([0.0, 1_880.0], 8);
    let turned = front.iter().filter(|&&(landed, _)| !landed).count();
    let landed: Vec<_> = front.iter().filter(|&&(landed, _)| landed).collect();
    assert!(turned >= 2 && landed.len() >= 2, "{front:?}");
    assert!(
        landed.iter().all(|&&(_, open)| open),
        "a head-on swing lands only while it stands open: {front:?}"
    );
    assert!(badger_state(&zone).health < full);
    // Behind it, the first swing lands before it can come round.
    let (rear, _) = swings_from([0.0, 2_120.0], 2);
    assert_eq!(
        rear.first().map(|&(landed, _)| landed),
        Some(true),
        "{rear:?}"
    );
    // Exact replay.
    assert_eq!(
        swings_from([0.0, 1_880.0], 8).1.snapshot().unwrap(),
        zone.snapshot().unwrap()
    );
}

#[test]
fn a_badger_fight_replays_exactly_and_restores_between_claw_and_bite() {
    let length = mmorpg_core::golden::t30(300) as usize;
    assert_eq!(fight(length), fight(length));

    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content()).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = false;
    let half = (BADGER_BITE_CONTACT_TICKS - BADGER_CLAW_CONTACT_TICKS) / 2;
    let checkpoint = loop {
        if !engaged && badger_state(&zone).ai == CreatureAi::Engaged {
            engaged = true;
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        observe(&mut zone);
        if badger_state(&zone)
            .attack
            .is_some_and(|attack| attack.attack == CreatureAttack::Heavy && attack.contact == half)
        {
            break zone.snapshot().unwrap();
        }
        assert!(
            zone.snapshot().unwrap().tick < 10_000,
            "the badger never bit"
        );
    };
    let mut restored = ZoneSimulation::from_snapshot(checkpoint, content()).unwrap();
    let mut bitten = false;
    for _ in 0..mmorpg_core::golden::t30(120) {
        zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        let seen = observe(&mut zone);
        bitten |= seen.hit.is_some() || seen.missed;
        assert_eq!(seen, observe(&mut restored));
        assert_eq!(zone.snapshot().unwrap(), restored.snapshot().unwrap());
    }
    assert!(bitten, "the pending bite landed after the restore");
}
