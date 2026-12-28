//! Magic missiles (#289): Firebolt carries a missile that ignores gravity. It flies straight
//! where the player faces (#517), at the unit it aims at in its cone (#884), so it hits what
//! stands in that line, misses what does not or stepped aside, and a wall in the way stops it.
use super::forced_movement::{Caster, creature};
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::golden::t30;
use mmorpg_core::{
    EntityRef, ProjectileKind, StaticCollider, ZoneAreas, ZoneContent, ZoneEvent, ZoneSimulation,
};
use support::arena::{self, NORTHWARD, WOLF};

const ARCANIST: u8 = 2;
/// A quarter turn: facing +X.
const EASTWARD: u16 = 16_384;

/// Flat ground plus `walls`, with sturdy neutral boars at `spawns`.
fn content(walls: Vec<StaticCollider>, spawns: &[[i32; 2]]) -> Arc<ZoneContent> {
    let spawns = spawns
        .iter()
        .zip(1..)
        .map(|(&at, id)| arena::spawn(id, WOLF, at))
        .collect();
    Arc::new(
        ZoneContent::new(
            arena::ground_with([-5_000, -5_000], walls),
            ZoneAreas::default(),
            vec![mmorpg_core::CreatureTemplate {
                behaviour: mmorpg_core::CreatureBehaviour::Neutral,
                ..arena::wolf(2_000, [1, 1])
            }],
            spawns,
            Vec::new(),
            arena::GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(Vec::new())
        .unwrap(),
    )
}

/// A level-6 Arcanist at the origin facing `facing`.
fn arcanist(content: Arc<ZoneContent>, facing: u16) -> Caster {
    let mut arcanist = Caster::new(content, ARCANIST);
    arcanist.send(arena::stand(facing));
    arcanist.tick();
    arcanist
}

impl Caster {
    fn firebolt(&mut self, target: Option<EntityRef>) {
        self.use_ability(ids::FIREBOLT, target);
    }

    /// How many of the player's blows landed on `unit`.
    fn hits(&self, unit: EntityRef) -> usize {
        self.events
            .iter()
            .filter(
                |event| matches!(event, ZoneEvent::DamageDealt { target, .. } if *target == unit),
            )
            .count()
    }

    fn missiles(&self) -> Vec<mmorpg_core::Projectile> {
        self.zone
            .snapshot()
            .unwrap()
            .projectiles
            .into_iter()
            .filter(|projectile| projectile.kind == ProjectileKind::Missile)
            .collect()
    }
}

#[test]
fn a_firebolt_flies_level_and_lands_after_its_flight() {
    let mut caster = arcanist(content(Vec::new(), &[[0, 2_000]]), NORTHWARD);
    caster.firebolt(Some(creature(1)));
    caster.ticks(t30(60));
    let missiles = caster.missiles();
    assert_eq!(missiles.len(), 1, "the cast released a missile");
    let missile = missiles[0];
    // Straight at the boar's centre, 30 m/s, no drop.
    let speed = missile.velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!(
        (speed - mmorpg_core::MISSILE_SPEED_UNITS).abs() < 0.01,
        "speed {speed}"
    );
    assert!(missile.velocity[1].abs() < 5.0, "{:?}", missile.velocity);
    assert!(caster.hits(creature(1)) == 0, "not yet");
    caster.ticks(t30(30));
    assert_eq!(caster.hits(creature(1)), 1, "{:?}", caster.events);
    assert!(caster.missiles().iter().all(|missile| missile.is_stuck()));
}

#[test]
fn a_firebolt_ignores_a_selected_target_off_its_line() {
    // Boar 1 straight north, boar 2 east: facing north, the bolt at boar 2 hits boar 1 (#517).
    let mut caster = arcanist(content(Vec::new(), &[[0, 2_000], [2_000, 0]]), NORTHWARD);
    caster.firebolt(Some(creature(2)));
    caster.ticks(t30(100));
    assert_eq!(caster.hits(creature(1)), 1, "{:?}", caster.events);
    assert!(caster.hits(creature(2)) == 0);
}

#[test]
fn a_free_firebolt_flies_straight_hits_what_is_in_line_and_misses_the_rest() {
    // Boar 1 straight east, boar 2 north-east, off the line.
    let mut caster = arcanist(content(Vec::new(), &[[2_000, 0], [1_500, 1_500]]), EASTWARD);
    caster.firebolt(None);
    caster.ticks(t30(60));
    let missile = caster.missiles()[0];
    // Along the facing, tilting slightly toward boar 1's torso (#884, #1539).
    assert!(
        missile.velocity[0] > mmorpg_core::MISSILE_SPEED_UNITS - 1.0
            && missile.velocity[1].abs() < 1.0,
        "{:?}",
        missile.velocity
    );
    caster.ticks(t30(40));
    assert_eq!(caster.hits(creature(1)), 1);
    assert!(caster.hits(creature(2)) == 0);

    // Released at boar 2, which steps aside while the missile flies: it misses (the aim is taken
    // at release, #884).
    let mut caster = arcanist(content(Vec::new(), &[[1_500, 1_500]]), 8_192);
    caster.firebolt(None);
    caster.ticks(t30(62));
    assert_eq!(caster.missiles().len(), 1, "released");
    caster.restore(|state| {
        state.creatures[0].position[0] += 300.0;
        state.creatures[0].position[2] -= 300.0;
    });
    caster.ticks(t30(80));
    assert!(caster.hits(creature(1)) == 0, "dodged");
    assert!(caster.missiles().is_empty(), "it flew on and vanished");
}

#[test]
fn a_wall_stops_a_free_firebolt() {
    let wall = StaticCollider {
        id: 2,
        position: [1_000, 200, 0],
        half_extents: [30, 300, 500],
    };
    let mut caster = arcanist(content(vec![wall], &[[2_000, 0]]), EASTWARD);
    caster.firebolt(None);
    caster.ticks(t30(100));
    assert!(caster.hits(creature(1)) == 0);
    let missiles = caster.missiles();
    assert_eq!(missiles.len(), 1);
    assert!(missiles[0].is_stuck());
    assert!(
        (missiles[0].position[0] - 970.0).abs() < 0.5,
        "stuck in the wall's face: {:?}",
        missiles[0].position
    );
    assert_eq!(caster.creature_at(1)[0], 2_000.0);
}

#[test]
fn a_restored_zone_continues_a_missile_exactly() {
    let mut caster = arcanist(content(Vec::new(), &[[0, 2_500]]), NORTHWARD);
    caster.firebolt(Some(creature(1)));
    caster.ticks(t30(65));
    assert_eq!(caster.missiles().len(), 1);
    let mut restored = ZoneSimulation::from_snapshot(
        caster.zone.snapshot().unwrap(),
        Arc::clone(caster.zone.content()),
    )
    .unwrap();
    for _ in 0..t30(40) {
        caster.zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        assert_eq!(
            caster.zone.snapshot().unwrap(),
            restored.snapshot().unwrap()
        );
    }
}
