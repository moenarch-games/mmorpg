//! The Southwood Stag (#997): it grazes Southwood's western meadow and is neutral, so a player
//! may watch it from a few metres. A player who comes within 7 m is a threat: it stands head up
//! through its `Alert`, then charges 2 m along its facing to `Attack_A`'s contact and stands
//! blown through the rest of the clip. Stepping aside as it charges dodges it, and the same
//! zone replays the fight exactly, restored mid-charge too.
use super::creature_fight::{Tick, mid_attack, observe, restores_mid_attack};
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CreatureAi, CreatureAttack, CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn,
    STAG_ALERT_TICKS, STAG_CHARGE_TICKS, STAG_CHARGE_UNITS, STAG_RECOVER_TICKS, ZoneCommand,
    ZoneContent, ZoneId, ZoneSimulation, contact_ticks,
};
use mmorpg_greyhaven::greyhaven_vale::{self, area_at, design, roads, units, wilds};
use support::arena::{self, NORTHWARD};

const STAG: CreatureId = CreatureId::new(3_180);

/// The real Southwood Stag template on flat ground, 20 m north of the player.
fn content() -> Arc<ZoneContent> {
    let greyhaven = greyhaven_vale::content();
    let template = greyhaven
        .creature_template(units::templates::SOUTHWOOD_STAG)
        .unwrap()
        .clone();
    arena::arena(
        vec![template],
        vec![CreatureSpawn {
            levels: Some([3, 3]),
            ..arena::spawn(STAG.get(), units::templates::SOUTHWOOD_STAG, [0, 2_000])
        }],
        vec![],
    )
}

/// The player walks up to 8 m from the stag and watches it for 10 s, then walks on until it
/// engages, and stands for `ticks` ticks; with `dodge` it steps aside as each charge takes off.
fn fight(ticks: usize, dodge: bool) -> Vec<Tick> {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content()).unwrap();
    zone.add_player(1).unwrap();
    // A player of the creature's band outlasts the attacks the test watches (#1765).
    let mut zone = support::classes::at_level(zone, 1, 5);
    let mut sequence = 1;
    let mut command = |zone: &mut ZoneSimulation, command: ZoneCommand| {
        zone.apply_command(1, sequence, command).unwrap();
        sequence += 1;
    };
    command(&mut zone, arena::walk(NORTHWARD));
    while observe(&zone, STAG).apart > 800 {
        zone.advance_tick().unwrap();
    }
    command(&mut zone, arena::stand(NORTHWARD));
    for _ in 0..mmorpg_core::golden::t30(300) {
        zone.advance_tick().unwrap();
        assert!(
            matches!(support::creature(&zone, STAG).ai, CreatureAi::Idle { .. }),
            "a stag lets a player watch it from 8 m"
        );
    }
    command(&mut zone, arena::walk(NORTHWARD));
    let mut engaged = false;
    let mut seen = Vec::new();
    for _ in 0..20_000 {
        if !engaged && support::creature(&zone, STAG).ai == CreatureAi::Engaged {
            engaged = true;
            command(&mut zone, arena::stand(NORTHWARD));
        }
        if dodge
            && support::creature(&zone, STAG)
                .attack
                .is_some_and(|attack| attack.contact == STAG_CHARGE_TICKS + 1)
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
            seen.push(observe(&zone, STAG));
            if seen.len() == ticks {
                return seen;
            }
        }
    }
    panic!("the stag never engaged");
}

#[test]
fn southwood_stags_graze_the_western_meadow_off_the_roads() {
    let content = greyhaven_vale::content();
    let stags: Vec<_> = content
        .creature_spawns()
        .iter()
        .filter(|spawn| spawn.template == units::templates::SOUTHWOOD_STAG)
        .collect();
    assert_eq!(stags.len(), 2);
    for spawn in stags {
        let [x, z] = spawn.position;
        assert_eq!(area_at(x, z).unwrap().id(), wilds::SOUTHWOOD);
        assert!(
            design::forest_at(x, z).is_none_or(|forest| forest.cover < 20),
            "spawn {} grazes in the open",
            spawn.id.get()
        );
        let road = roads()
            .iter()
            .map(|road| design::polyline_distance(road.points, x, z).0)
            .min()
            .unwrap();
        assert!(
            road > 2_500,
            "spawn {} lies {road} from a road",
            spawn.id.get()
        );
    }
    let template = content
        .creature_template(units::templates::SOUTHWOOD_STAG)
        .unwrap();
    assert_eq!(template.family, CreatureFamily::Stag);
    assert_eq!(template.behaviour, CreatureBehaviour::Neutral);
    assert!(template.family.territorial() && !template.is_large());
}

#[test]
fn the_stag_alerts_charges_lands_on_contact_and_stands_blown() {
    let contact = contact_ticks(CreatureFamily::Stag, CreatureAttack::Quick).unwrap();
    // `Alert`'s 1 s and `Attack_A`'s contact 0.625 s in.
    assert_eq!(contact, mmorpg_core::ticks_from_ms(1_625));
    assert!(STAG_ALERT_TICKS + STAG_CHARGE_TICKS < contact);
    let template = content()
        .creature_template(units::templates::SOUTHWOOD_STAG)
        .unwrap()
        .clone();
    let [low, high] = template.damage_at(3);
    let reach = i64::from(
        mmorpg_core::attack_reach(CreatureFamily::Stag) + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[0],
    );

    let seen = fight(mmorpg_core::golden::t30(600) as usize, false);
    let mut charges = 0;
    let mut hits = 0;
    for (start, tick) in seen.iter().enumerate() {
        let Some((attack, ticks)) = tick.began else {
            continue;
        };
        assert_eq!(
            (attack, ticks),
            (CreatureAttack::Quick, contact),
            "only its charge"
        );
        let land = start + usize::from(contact);
        let Some(landed) = seen.get(land) else {
            break;
        };
        assert!(tick.apart <= reach + i64::from(STAG_CHARGE_UNITS) + 10);
        assert!(
            charges > 0 || tick.apart > reach,
            "it opens from a charge out"
        );
        // Head up and still through the alert and the antlers' lowering, then the charge.
        let take_off = land - usize::from(STAG_CHARGE_TICKS);
        for alert in &seen[start..take_off] {
            assert_eq!(alert.feet, tick.feet, "it stands still through its alert");
        }
        let charged = (i64::from(landed.feet[0] - tick.feet[0]).pow(2)
            + i64::from(landed.feet[1] - tick.feet[1]).pow(2))
        .isqrt();
        let gap = (tick.apart - reach).max(0);
        assert!(
            charged >= gap - 15 && charged <= gap + 25,
            "charged {charged} over a {gap} gap"
        );
        if charges == 0 {
            assert!(
                charged >= 100,
                "the opening charge carried it in {charged} units"
            );
        }
        for between in &seen[start + 1..land] {
            assert!(between.hit.is_none() && !between.missed);
        }
        assert!(
            landed.hit.is_some() || landed.missed,
            "it lands on its contact"
        );
        if let Some((amount, critical)) = landed.hit {
            let ceiling = if critical { high * 2 } else { high };
            assert!((low..=ceiling).contains(&amount), "a charge deals {amount}");
            hits += 1;
        }
        // It stands blown through its recovery: the opening to hit back.
        let recovered = land + usize::from(STAG_RECOVER_TICKS);
        if let Some(window) = seen.get(land + 1..recovered) {
            for still in window {
                assert_eq!(still.feet, seen[land].feet, "it recovers in place");
            }
        }
        charges += 1;
    }
    assert!(charges >= 4 && hits >= 1, "{charges} charges, {hits} hits");
}

#[test]
fn stepping_aside_as_it_charges_dodges_the_antlers() {
    let contact = usize::from(contact_ticks(CreatureFamily::Stag, CreatureAttack::Quick).unwrap());
    let seen = fight(mmorpg_core::golden::t30(200) as usize, true);
    let start = seen.iter().position(|tick| tick.began.is_some()).unwrap();
    let landed = &seen[start + contact];
    assert!(
        landed.missed && landed.hit.is_none(),
        "the charge goes past"
    );
}

#[test]
fn a_stag_fight_replays_exactly_and_restores_mid_charge() {
    let length = mmorpg_core::golden::t30(300) as usize;
    assert_eq!(fight(length, false), fight(length, false));

    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content()).unwrap();
    zone.add_player(1).unwrap();
    let zone = mid_attack(zone, STAG, |attack| attack.contact == STAG_CHARGE_TICKS / 2);
    restores_mid_attack(zone, STAG);
}
