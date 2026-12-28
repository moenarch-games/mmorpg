//! One creature's fight as its player sees it, tick by tick, and a fight restored mid-attack:
//! shared by the wildlife's own files.
use crate::support::{
    self,
    arena::{self, NORTHWARD},
};

use std::sync::Arc;

use mmorpg_core::physics::to_units;
use mmorpg_core::{
    CreatureAi, CreatureAttack, CreatureId, EntityRef, PendingAttack, ZoneEvent, ZoneSimulation,
};

/// One tick of the fight: the creature's and the player's XZ feet, their distance, the player's
/// health and what they saw of the creature's attack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tick {
    pub feet: [i32; 2],
    pub player: [i32; 2],
    pub apart: i64,
    pub health: u32,
    pub began: Option<(CreatureAttack, u16)>,
    pub hit: Option<(u16, bool)>,
    pub missed: bool,
}

impl Tick {
    /// Its attack came to its contact, hit or miss.
    pub fn landed(&self) -> bool {
        self.hit.is_some() || self.missed
    }
}

pub fn observe(zone: &ZoneSimulation, creature: CreatureId) -> Tick {
    let state = zone.snapshot().unwrap();
    let [x, _, z] = to_units(support::creature(zone, creature).position);
    let [px, _, pz] = to_units(state.players[0].position);
    let source = EntityRef::Creature(creature);
    let mut tick = Tick {
        feet: [x, z],
        player: [px, pz],
        apart: (i64::from(px - x).pow(2) + i64::from(pz - z).pow(2)).isqrt(),
        health: state.players[0].combat.health,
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

/// The player walks north until `creature` engages and stands there; the zone once `reached`
/// holds for its pending attack.
pub fn mid_attack(
    mut zone: ZoneSimulation,
    creature: CreatureId,
    reached: impl Fn(PendingAttack) -> bool,
) -> ZoneSimulation {
    zone.apply_command(1, 1, arena::walk(NORTHWARD)).unwrap();
    let mut engaged = false;
    for _ in 0..10_000 {
        if !engaged && support::creature(&zone, creature).ai == CreatureAi::Engaged {
            engaged = true;
            zone.apply_command(1, 2, arena::stand(NORTHWARD)).unwrap();
        }
        zone.advance_tick().unwrap();
        if support::creature(&zone, creature)
            .attack
            .is_some_and(&reached)
        {
            return zone;
        }
    }
    panic!("creature {} never attacked", creature.get());
}

/// `zone` and the zone restored from its snapshot go on exactly alike for 4 s, through the landing of
/// the attack pending as it was taken.
pub fn replays_restored<T: PartialEq + std::fmt::Debug>(
    mut zone: ZoneSimulation,
    observe: impl Fn(&mut ZoneSimulation) -> T,
    landed: impl Fn(&T) -> bool,
) {
    let content = Arc::clone(zone.content());
    let mut restored = ZoneSimulation::from_snapshot(zone.snapshot().unwrap(), content).unwrap();
    let mut seen_landing = false;
    for _ in 0..mmorpg_core::golden::t30(120) {
        zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        let seen = observe(&mut zone);
        seen_landing |= landed(&seen);
        assert_eq!(seen, observe(&mut restored));
        assert_eq!(zone.snapshot().unwrap(), restored.snapshot().unwrap());
    }
    assert!(seen_landing, "the pending attack landed after the restore");
}

/// [`replays_restored`] with `creature`'s attack pending.
pub fn restores_mid_attack(zone: ZoneSimulation, creature: CreatureId) {
    replays_restored(zone, |zone| observe(zone, creature), Tick::landed);
}
