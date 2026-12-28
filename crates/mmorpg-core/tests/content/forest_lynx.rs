//! The Forest Lynx (#989): it lies up on Southwood's edge, stalks a player who comes close and
//! pounces from a leap out. Its wind-up holds it still, its leap carries it in on the lunge's
//! take-off, its pounce lands on the clip's contact with the template's damage, it holds still
//! through its recovery, and the same zone replays it exactly, restored mid-pounce too.
use super::creature_fight::{Tick, mid_attack, observe, restores_mid_attack};
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CreatureAi, CreatureAttack, CreatureFamily, CreatureId, CreatureSpawn, POUNCE_LEAP_TICKS,
    POUNCE_LEAP_UNITS, POUNCE_RECOVER_TICKS, ZoneContent, ZoneId, ZoneSimulation, contact_ticks,
};
use mmorpg_greyhaven::greyhaven_vale::{self, area_at, units, wilds};
use support::arena::{self, NORTHWARD};

const LYNX: CreatureId = CreatureId::new(3_100);

/// The real Forest Lynx template on flat ground, 20 m north of the player.
fn content() -> Arc<ZoneContent> {
    let greyhaven = greyhaven_vale::content();
    let template = greyhaven
        .creature_template(units::templates::FOREST_LYNX)
        .unwrap()
        .clone();
    arena::arena(
        vec![template],
        vec![CreatureSpawn {
            levels: Some([2, 2]),
            ..arena::spawn(LYNX.get(), units::templates::FOREST_LYNX, [0, 2_000])
        }],
        vec![],
    )
}

/// The player walks north until the lynx engages, then stands for `ticks` ticks.
fn fight(ticks: usize) -> Vec<Tick> {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content()).unwrap();
    zone.add_player(1).unwrap();
    // A player of the creature's band outlasts the attacks the test watches (#1765).
    let mut zone = support::classes::at_level(zone, 1, 5);
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = None;
    let mut seen = Vec::new();
    for tick in 0..10_000 {
        if engaged.is_none() && support::creature(&zone, LYNX).ai == CreatureAi::Engaged {
            engaged = Some(tick);
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        if engaged.is_some() {
            seen.push(observe(&zone, LYNX));
            if seen.len() == ticks {
                return seen;
            }
        }
    }
    panic!("the lynx never engaged");
}

#[test]
fn forest_lynxes_lie_up_on_the_southwood_edge() {
    let content = greyhaven_vale::content();
    let lynxes: Vec<_> = content
        .creature_spawns()
        .iter()
        .filter(|spawn| spawn.template == units::templates::FOREST_LYNX)
        .collect();
    assert_eq!(lynxes.len(), 3);
    for spawn in lynxes {
        let area = area_at(spawn.position[0], spawn.position[1]).unwrap();
        assert_eq!(area.id(), wilds::SOUTHWOOD, "spawn {}", spawn.id.get());
    }
    let template = content
        .creature_template(units::templates::FOREST_LYNX)
        .unwrap();
    assert_eq!(template.family, CreatureFamily::Lynx);
    assert!(template.family.ambushes());
}

#[test]
fn the_lynx_winds_up_leaps_lands_on_contact_and_recovers() {
    let contact = contact_ticks(CreatureFamily::Lynx, CreatureAttack::Quick).unwrap();
    // `Pounce_Windup`'s 0.5 s and `Pounce_Lunge`'s contact 0.333 s in.
    assert_eq!(contact, mmorpg_core::ticks_from_ms(833));
    let template = content()
        .creature_template(units::templates::FOREST_LYNX)
        .unwrap()
        .clone();
    let [low, high] = template.damage_at(2);
    let reach = i64::from(
        mmorpg_core::attack_reach(CreatureFamily::Lynx) + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[0],
    );

    let seen = fight(mmorpg_core::golden::t30(600) as usize);
    let mut pounces = 0;
    let mut hits = 0;
    for (start, tick) in seen.iter().enumerate() {
        let Some((attack, ticks)) = tick.began else {
            continue;
        };
        assert_eq!(
            (attack, ticks),
            (CreatureAttack::Quick, contact),
            "only its pounce"
        );
        let land = start + usize::from(contact);
        let Some(landed) = seen.get(land) else {
            break;
        };
        // It begins within a leap of its reach: the first from beyond it, after a stalk.
        assert!(tick.apart <= reach + i64::from(POUNCE_LEAP_UNITS) + 10);
        assert!(
            pounces > 0 || tick.apart > reach,
            "it opens from a leap out"
        );
        // Crouched still through the wind-up, then the leap closes the gap.
        let take_off = land - usize::from(POUNCE_LEAP_TICKS);
        for crouched in &seen[start..take_off] {
            assert_eq!(
                crouched.feet, tick.feet,
                "it holds still through its wind-up"
            );
        }
        let leapt = (i64::from(landed.feet[0] - tick.feet[0]).pow(2)
            + i64::from(landed.feet[1] - tick.feet[1]).pow(2))
        .isqrt();
        // The leap closes the gap to its reach and no further.
        let gap = (tick.apart - reach).max(0);
        assert!(
            leapt >= gap - 15 && leapt <= gap + 40,
            "leapt {leapt} over a {gap} gap"
        );
        if pounces == 0 {
            assert!(leapt >= 100, "the opening leap carried it in {leapt} units");
        }
        // The pounce resolves on the contact tick and no other.
        for between in &seen[start + 1..land] {
            assert!(between.hit.is_none() && !between.missed);
        }
        assert!(
            landed.hit.is_some() || landed.missed,
            "it lands on its contact"
        );
        if let Some((amount, critical)) = landed.hit {
            let ceiling = if critical { high * 2 } else { high };
            assert!((low..=ceiling).contains(&amount), "a pounce deals {amount}");
            hits += 1;
        }
        // It holds still through its recovery.
        let recovered = land + usize::from(POUNCE_RECOVER_TICKS);
        if let Some(window) = seen.get(land + 1..recovered) {
            for still in window {
                assert_eq!(still.feet, seen[land].feet, "it recovers in place");
            }
        }
        pounces += 1;
    }
    assert!(pounces >= 4 && hits >= 1, "{pounces} pounces, {hits} hits");
}

#[test]
fn a_lynx_fight_replays_exactly_and_restores_mid_pounce() {
    let length = mmorpg_core::golden::t30(300) as usize;
    assert_eq!(
        fight(length),
        fight(length),
        "the same zone pounces the same way"
    );

    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content()).unwrap();
    zone.add_player(1).unwrap();
    let zone = mid_attack(zone, LYNX, |attack| attack.contact == POUNCE_LEAP_TICKS / 2);
    restores_mid_attack(zone, LYNX);
}
