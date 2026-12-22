//! Creature attacks with a wind-up (#889): a beast begins its attack in view, bites on its
//! family's contact tick, draws its quick and heavy attacks from its own stream, and a zone
//! restored mid-wind-up bites exactly as the original.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CreatureAi, CreatureAttack, CreatureFamily, CreatureId, EntityRef, ThreatEntry, ZoneContent,
    ZoneEvent, ZoneId, ZoneSimulation, contact_ticks,
};
use support::arena::{self, NORTHWARD, WOLF};

const HUNTER: CreatureId = CreatureId::new(1);

fn content() -> Arc<ZoneContent> {
    // A weak bite, so the player outlasts many attacks.
    arena::arena(
        vec![arena::wolf(500, [1, 1])],
        vec![arena::spawn(1, WOLF, [0, 2_000])],
        vec![],
    )
}

/// What the player saw a tick: a wolf attack beginning, or its bite landing or missing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Seen {
    Began(CreatureAttack, u16),
    Landed,
}

/// A player walks toward the wolf until it engages and then stands still for `ticks` ticks;
/// returns the zone and what the player saw, by tick.
fn fight(ticks: u64) -> (ZoneSimulation, Vec<(u64, Seen)>) {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(5), content()).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut seen = Vec::new();
    let mut engaged = false;
    for tick in 0..ticks {
        if !engaged && creature_ai(&zone) == CreatureAi::Engaged {
            engaged = true;
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        seen.extend(observe(&mut zone).into_iter().map(|event| (tick, event)));
    }
    (zone, seen)
}

fn creature_ai(zone: &ZoneSimulation) -> CreatureAi {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|creature| creature.creature_id == HUNTER)
        .unwrap()
        .ai
}

fn observe(zone: &mut ZoneSimulation) -> Vec<Seen> {
    let wolf = EntityRef::Creature(HUNTER);
    zone.snapshot_for_player(1)
        .unwrap()
        .events
        .iter()
        .filter_map(|event| match *event {
            ZoneEvent::CreatureAttackBegan {
                source,
                attack,
                contact,
            } if source == wolf => Some(Seen::Began(attack, contact)),
            ZoneEvent::DamageTaken { source, .. } | ZoneEvent::Miss { source, .. }
                if source == wolf =>
            {
                Some(Seen::Landed)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_wolf_bites_on_its_contact_tick() {
    let (_, seen) = fight(mmorpg_core::golden::t30(1_200));
    let mut began = None;
    let mut bites = 0;
    for &(tick, event) in &seen {
        match event {
            Seen::Began(attack, contact) => {
                assert_eq!(
                    Some(contact),
                    contact_ticks(CreatureFamily::Wolf, attack),
                    "the event carries the family's authored contact"
                );
                assert!(began.is_none(), "one attack at a time");
                began = Some((tick, contact));
            }
            Seen::Landed => {
                let (start, contact) = began.take().expect("every bite was wound up in view");
                assert_eq!(
                    tick - start,
                    u64::from(contact),
                    "the bite lands on its contact tick"
                );
                bites += 1;
            }
        }
    }
    assert!(bites >= 8, "the wolf bit {bites} times");
}

#[test]
fn quick_and_heavy_attacks_come_from_the_wolfs_own_stream() {
    let attacks = |seen: &[(u64, Seen)]| -> Vec<CreatureAttack> {
        seen.iter()
            .filter_map(|&(_, event)| match event {
                Seen::Began(attack, _) => Some(attack),
                Seen::Landed => None,
            })
            .collect()
    };
    let first = attacks(&fight(mmorpg_core::golden::t30(1_200)).1);
    assert!(first.contains(&CreatureAttack::Quick));
    assert!(first.contains(&CreatureAttack::Heavy));
    assert!(
        first
            .iter()
            .filter(|&&a| a == CreatureAttack::Quick)
            .count()
            > first
                .iter()
                .filter(|&&a| a == CreatureAttack::Heavy)
                .count(),
        "the quick attack is the common one: {first:?}"
    );
    assert_eq!(
        first,
        attacks(&fight(mmorpg_core::golden::t30(1_200)).1),
        "the same zone draws the same attacks"
    );
}

#[test]
fn a_zone_restored_mid_wind_up_bites_like_the_original() {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(5), content()).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = false;
    let checkpoint = loop {
        if !engaged && creature_ai(&zone) == CreatureAi::Engaged {
            engaged = true;
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        observe(&mut zone);
        let snapshot = zone.snapshot().unwrap();
        let wolf = snapshot
            .creatures
            .iter()
            .find(|creature| creature.creature_id == HUNTER)
            .unwrap();
        if wolf.attack.is_some_and(|attack| attack.contact > 2) {
            break snapshot;
        }
        assert!(snapshot.tick < 10_000, "the wolf never wound up");
    };
    let mut restored = ZoneSimulation::from_snapshot(checkpoint, content()).unwrap();
    let mut bitten = false;
    for _ in 0..mmorpg_core::golden::t30(150) {
        zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        let seen = observe(&mut zone);
        bitten |= seen.contains(&Seen::Landed);
        assert_eq!(seen, observe(&mut restored));
        assert_eq!(zone.snapshot().unwrap(), restored.snapshot().unwrap());
    }
    assert!(bitten, "the pending bite landed after the restore");
}

#[test]
fn a_zone_recovers_while_a_wolf_winds_up_at_a_player_who_is_gone() {
    // The wolf fights on with player 2, so the attack it began at player 1 runs to its contact
    // tick after player 1 left. A host may checkpoint on any of those ticks.
    let mut zone = ZoneSimulation::with_content(ZoneId::new(5), content()).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = false;
    let mut checkpoint = loop {
        if !engaged && creature_ai(&zone) == CreatureAi::Engaged {
            engaged = true;
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        let snapshot = zone.snapshot().unwrap();
        if snapshot.creatures[0]
            .attack
            .is_some_and(|attack| attack.contact > 2)
        {
            break snapshot;
        }
        assert!(snapshot.tick < 10_000, "the wolf never wound up");
    };
    checkpoint.creatures[0].threat.push(ThreatEntry {
        entity: EntityRef::Player(2),
        threat: 1,
    });
    let mut second = checkpoint.players[0].clone();
    second.player_id = 2;
    second.spawn_slot += 1;
    second.position[0] += 120.0;
    second.combat.target = None;
    checkpoint.players.push(second);
    let mut zone = ZoneSimulation::from_snapshot(checkpoint, content()).unwrap();

    zone.remove_player(1);
    let mut winding = 0;
    loop {
        let checkpoint = zone.snapshot().unwrap();
        let restored = ZoneSimulation::from_snapshot(checkpoint.clone(), content()).unwrap();
        assert_eq!(restored.snapshot().unwrap(), checkpoint);
        if checkpoint.creatures[0].attack.is_none() {
            break;
        }
        winding += 1;
        zone.advance_tick().unwrap();
    }
    assert!(winding > 1, "the wolf dropped its attack at once");
    assert_eq!(creature_ai(&zone), CreatureAi::Engaged);
}

/// The zone the tick a wolf's attack begins, with the wolf turned `turn` from its facing then.
fn turned_at_wind_up(turn: u16) -> (ZoneSimulation, u16) {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(5), content()).unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = false;
    for _ in 0..mmorpg_core::golden::t30(600) {
        if !engaged && creature_ai(&zone) == CreatureAi::Engaged {
            engaged = true;
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        if let Some(contact) = observe(&mut zone).into_iter().find_map(|seen| match seen {
            Seen::Began(_, contact) => Some(contact),
            Seen::Landed => None,
        }) {
            let mut state = zone.snapshot().unwrap();
            let wolf = state
                .creatures
                .iter_mut()
                .find(|creature| creature.creature_id == HUNTER)
                .unwrap();
            wolf.facing = wolf.facing.wrapping_add(turn);
            return (
                ZoneSimulation::from_snapshot(state, content()).unwrap(),
                contact,
            );
        }
    }
    panic!("the wolf never attacked");
}

/// What reached the player from the wolf over `ticks` ticks: damage, and misses.
fn outcome(zone: &mut ZoneSimulation, ticks: u16) -> (bool, bool) {
    let wolf = EntityRef::Creature(HUNTER);
    let (mut damaged, mut missed) = (false, false);
    for _ in 0..ticks {
        zone.advance_tick().unwrap();
        for event in &zone.snapshot_for_player(1).unwrap().events {
            match *event {
                ZoneEvent::DamageTaken { source, .. } if source == wolf => damaged = true,
                ZoneEvent::Miss { source, .. } if source == wolf => missed = true,
                _ => {}
            }
        }
    }
    (damaged, missed)
}

#[test]
fn a_wolf_misses_a_player_behind_it_at_the_contact_tick() {
    // Facing the player as it wound up, the bite lands.
    let (mut zone, contact) = turned_at_wind_up(0);
    assert_eq!(outcome(&mut zone, contact), (true, false));
    // Turned away (the player circled behind it, #949), the same bite misses: its turn back at
    // 120°/s does not come round within the wind-up.
    let (mut zone, contact) = turned_at_wind_up(32_768);
    assert_eq!(outcome(&mut zone, contact), (false, true));
}
