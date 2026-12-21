//! Readable threats (#1770): a boar paws and stamps, then charges along its facing to its gore
//! on the contact tick; a player who steps out of the charge's line makes it miss, and the boar
//! stands winded for the punish window, still and starting nothing, taking the window's extra
//! damage. A dodge roll timed into the contact passes through the charge on its invulnerable
//! window (#1763); a roll outside the window escapes only by leaving the charge's path. The
//! same fight replays exactly, restored while the boar stands winded too.
use crate::support;

use std::sync::Arc;

use mmorpg_core::physics::to_units;
use mmorpg_core::{
    BOAR_RUSH_TICKS, CanonicalCreatureSnapshot, CreatureAi, CreatureAttack, CreatureBehaviour,
    CreatureFamily, CreatureId, CreatureSpawn, CreatureTemplate, EntityRef, ZoneCommand,
    ZoneContent, ZoneEvent, ZoneId, ZoneSimulation, contact_ticks,
};
use mmorpg_greyhaven::greyhaven_vale::combat_tuning;
use support::arena::{self, BOAR, NORTHWARD};

const TUSKER: CreatureId = CreatureId::new(1);

/// An aggressive boar 20 m north of the origin with health enough to outlast the fight, in
/// Greyhaven's movement feel, whose dodge roll has its invulnerable window (#1763).
fn content() -> Arc<ZoneContent> {
    let boar = CreatureTemplate {
        behaviour: CreatureBehaviour::Aggressive,
        health: 2_000,
        ..arena::boar()
    };
    let arena = arena::arena(
        vec![boar],
        vec![CreatureSpawn {
            facing: 32_768,
            ..arena::spawn(TUSKER.get(), BOAR, [0, 2_000])
        }],
        vec![],
    );
    Arc::new(Arc::unwrap_or_clone(arena).with_movement_feel(mmorpg_core::movement_feel().walk))
}

fn boar(zone: &ZoneSimulation) -> CanonicalCreatureSnapshot {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|creature| creature.creature_id == TUSKER)
        .unwrap()
}

/// What the player saw in a tick, and where the boar stood.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Tick {
    boar: [i32; 2],
    winded: u16,
    began: Option<(CreatureAttack, u16)>,
    hit: bool,
    missed: bool,
    /// Whether the player was rolling inside its invulnerable window (#1763).
    invulnerable: bool,
}

fn observe(zone: &mut ZoneSimulation) -> Tick {
    let state = boar(zone);
    let [x, _, z] = to_units(state.position);
    let source = EntityRef::Creature(TUSKER);
    let mut tick = Tick {
        boar: [x, z],
        winded: state.winded,
        began: None,
        hit: false,
        missed: false,
        invulnerable: zone.snapshot().unwrap().players[0]
            .combat
            .roll
            .invulnerable(zone.movement_feel()),
    };
    for event in &zone.snapshot_for_player(1).unwrap().events {
        match *event {
            ZoneEvent::CreatureAttackBegan {
                source: from,
                attack,
                contact,
            } if from == source => tick.began = Some((attack, contact)),
            ZoneEvent::DamageTaken { source: from, .. } if from == source => tick.hit = true,
            ZoneEvent::Miss { source: from, .. } if from == source => tick.missed = true,
            _ => {}
        }
    }
    tick
}

/// The player walks north until the boar engages, then stands for `ticks` ticks; with `dodge`
/// they step aside as each charge takes off. The zone, and what was seen after the engage.
fn fight(ticks: usize, dodge: bool) -> (ZoneSimulation, Vec<Tick>) {
    fight_reacting(ticks, |contact| {
        if !dodge || contact != BOAR_RUSH_TICKS + 1 {
            return Vec::new();
        }
        vec![ZoneCommand::Move {
            forward: 0,
            strafe: 1,
            facing: NORTHWARD,
        }]
    })
}

/// [`fight`], with the player's answer to the boar's pending attack: `react` sees the ticks
/// left to its contact each tick and may send commands.
fn fight_reacting(
    ticks: usize,
    mut react: impl FnMut(u16) -> Vec<ZoneCommand>,
) -> (ZoneSimulation, Vec<Tick>) {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(7), content()).unwrap();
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
        if !engaged && boar(&zone).ai == CreatureAi::Engaged {
            engaged = true;
            command(&mut zone, arena::stand(NORTHWARD));
        }
        if engaged && let Some(attack) = boar(&zone).attack {
            for answer in react(attack.contact) {
                command(&mut zone, answer);
            }
        }
        zone.advance_tick().unwrap();
        if engaged {
            seen.push(observe(&mut zone));
            if seen.len() == ticks {
                return (zone, seen);
            }
        }
    }
    panic!("the boar never engaged");
}

#[test]
fn a_boar_stamps_then_charges_and_gores_on_its_contact() {
    let contact = contact_ticks(CreatureFamily::Boar, CreatureAttack::Quick).unwrap();
    // `Alert`'s 0.833 s, then `Attack_B`'s gore 0.625 s in.
    assert_eq!(contact, mmorpg_core::ticks_from_ms(1_458));
    assert!(mmorpg_core::lunge(CreatureFamily::Boar).is_some());
    let (_, seen) = fight(mmorpg_core::golden::t30(300) as usize, false);
    let start = seen
        .iter()
        .position(|tick| tick.began.is_some())
        .expect("it charges");
    assert_eq!(seen[start].began, Some((CreatureAttack::Quick, contact)));
    let land = start + usize::from(contact);
    let take_off = land - usize::from(BOAR_RUSH_TICKS);
    for alert in &seen[start..take_off] {
        assert_eq!(alert.boar, seen[start].boar, "it stands still as it stamps");
    }
    for between in &seen[start + 1..land] {
        assert!(!between.hit && !between.missed);
    }
    assert!(
        seen[land].hit || seen[land].missed,
        "it lands on its contact"
    );
}

#[test]
fn stepping_out_of_a_charge_leaves_the_boar_winded_and_still() {
    let winded = combat_tuning::winded();
    let (_, seen) = fight(mmorpg_core::golden::t30(300) as usize, true);
    let start = seen
        .iter()
        .position(|tick| tick.began.is_some())
        .expect("it charges");
    let contact = usize::from(contact_ticks(CreatureFamily::Boar, CreatureAttack::Quick).unwrap());
    let land = &seen[start + contact];
    assert!(land.missed && !land.hit, "the charge goes past");
    assert_eq!(land.winded, winded.charge_ticks, "a missed charge winds it");
    let window = &seen[start + contact..start + contact + usize::from(winded.charge_ticks)];
    for still in window {
        assert_eq!(still.boar, land.boar, "it stands winded in place");
        assert!(still.began.is_none(), "it begins nothing while winded");
    }
    let after = &seen[start + contact + usize::from(winded.charge_ticks)];
    assert_eq!(after.winded, 0, "and then has its breath back");
}

/// The first damage the player deals the boar in `zone` within two seconds, swinging at it.
fn first_blow(mut zone: ZoneSimulation, mut sequence: u32) -> u16 {
    let target = EntityRef::Creature(TUSKER);
    for _ in 0..120 {
        if let Some(command) = arena::swing_at(&zone, 1, target) {
            zone.apply_command(1, sequence, command).unwrap();
            sequence += 1;
        }
        zone.advance_tick().unwrap();
        for event in &zone.snapshot_for_player(1).unwrap().events {
            if let ZoneEvent::DamageDealt {
                target: hit,
                amount,
                ..
            } = *event
                && hit == target
            {
                return amount;
            }
        }
    }
    panic!("the player never struck the boar");
}

#[test]
fn a_winded_boar_takes_the_punish_windows_extra_damage() {
    let winded = combat_tuning::winded();
    assert!(winded.damage_percent > 100);
    let (_, seen) = fight(mmorpg_core::golden::t30(300) as usize, true);
    // The moment the boar stood winded, a seasoned player put a step south of it.
    let missed = seen.iter().position(|tick| tick.missed).expect("a miss");
    let (zone, _) = fight(missed + 1, true);
    assert_eq!(boar(&zone).winded, winded.charge_ticks);
    let mut state = zone.snapshot().unwrap();
    let [x, _, z] = to_units(boar(&zone).position);
    let [_, y, _] = to_units(state.players[0].position);
    state.players[0].position = mmorpg_core::physics::from_units([x, y, z - 90]);
    // A seasoned player, whose blows are large enough to show the bonus.
    state.players[0].combat.level = 10;
    let sequence = state.players[0].last_sequence + 1;
    let punished = first_blow(
        ZoneSimulation::from_snapshot(state.clone(), content()).unwrap(),
        sequence,
    );
    let mut calm = state;
    for creature in &mut calm.creatures {
        creature.winded = 0;
    }
    let base = first_blow(
        ZoneSimulation::from_snapshot(calm, content()).unwrap(),
        sequence,
    );
    assert_eq!(u32::from(punished), winded.punish(u32::from(base)));
    assert!(punished > base, "{punished} against {base}");
}

#[test]
fn a_boar_fight_replays_exactly_and_restores_while_winded() {
    let length = mmorpg_core::golden::t30(300) as usize;
    let (zone, seen) = fight(length, true);
    assert_eq!(seen, fight(length, true).1);
    drop(zone);
    let at = seen
        .iter()
        .position(|tick| tick.winded > 0)
        .expect("it stands winded");
    let (mut zone, _) = fight(at + 1, true);
    let mut restored = ZoneSimulation::from_snapshot(zone.snapshot().unwrap(), content()).unwrap();
    for _ in 0..mmorpg_core::golden::t30(90) {
        zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        assert_eq!(observe(&mut zone), observe(&mut restored));
        assert_eq!(zone.snapshot().unwrap(), restored.snapshot().unwrap());
    }
}

/// The player rolls along `forward`/`strafe` (facing the boar) when its first charge has `left`
/// ticks to its contact: what they saw at the contact tick.
fn roll_into_charge(left: u16, forward: i8, strafe: i8) -> Tick {
    let contact = usize::from(contact_ticks(CreatureFamily::Boar, CreatureAttack::Quick).unwrap());
    let mut pressed = false;
    let (_, seen) = fight_reacting(mmorpg_core::golden::t30(300) as usize, |ticks| {
        if pressed || ticks != left {
            return Vec::new();
        }
        pressed = true;
        vec![
            ZoneCommand::Move {
                forward,
                strafe,
                facing: NORTHWARD,
            },
            ZoneCommand::Roll,
        ]
    });
    let start = seen
        .iter()
        .position(|tick| tick.began.is_some())
        .expect("it charges");
    seen[start + contact].clone()
}

#[test]
fn a_roll_timed_into_the_contact_passes_through_the_charge() {
    // Rolling at the boar, the player stays in its path: only the invulnerable window saves it.
    let through = roll_into_charge(12, 1, 0);
    assert!(
        through.invulnerable,
        "the contact falls inside the roll's window"
    );
    assert!(
        through.missed && !through.hit,
        "the charge passes through: {through:?}"
    );
    let winded = combat_tuning::winded();
    assert_eq!(
        through.winded, winded.charge_ticks,
        "and the boar stands winded"
    );
}

#[test]
fn a_roll_outside_its_window_avoids_the_charge_only_by_leaving_its_path() {
    // Too late: the roll has not reached its window at the contact.
    let late = roll_into_charge(2, 1, 0);
    assert!(!late.invulnerable);
    assert!(
        late.hit && !late.missed,
        "a late roll at the boar is gored: {late:?}"
    );
    // Early and sideways: the roll is over by the contact, but it carried the player out of
    // the charge's path.
    let aside = roll_into_charge(60, 0, 1);
    assert!(!aside.invulnerable);
    assert!(
        aside.missed && !aside.hit,
        "an early roll aside escapes: {aside:?}"
    );
}
