//! The boulder trap (#299): walking contact rolls a boulder slowly, a Shield Bash sends it fast,
//! a fast boulder hurts and knocks back what it hits and a slow one does not, an idle boulder
//! returns to its spawn, a restored zone continues a roll exactly and Greyhaven's boulder, on the
//! Redbrand quarry's south spur, rolls off its rim into the gateway below (#1195).
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    CreatureId, CreatureLife, EntityRef, IMPACT_SPEED, RETURN_TICKS, WALK_PUSH_SPEED, ZoneCommand,
    ZoneContent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;
use support::solo::{Solo, solo};
use support::{arena, props};

const WARDEN: u8 = 0;
const BOULDER_ID: CreatureId = CreatureId::new(1);
const BOAR_ID: CreatureId = CreatureId::new(2);

/// Flat ground, a boulder 2 m north of the origin and a boar `boar_at` further north, if any.
fn content(boar_at: Option<i32>) -> Arc<ZoneContent> {
    let mut spawns = vec![arena::spawn(1, props::BOULDER, [0, 200])];
    if let Some(z) = boar_at {
        spawns.push(arena::spawn(2, arena::BOAR, [0, z]));
    }
    let templates = vec![props::boulder(), arena::boar()];
    Arc::new(props::clear_ground(
        Vec::new(),
        templates,
        spawns,
        Vec::new(),
    ))
}

solo!(Scene);

impl Scene {
    fn new(content: Arc<ZoneContent>) -> Self {
        Self(Solo::hero(content, WARDEN, 6, Some([0.0, 0.0]), arena::NORTHWARD).charged())
    }

    fn boulder(&self) -> ([f32; 3], [f32; 3]) {
        record(&self.zone, BOULDER_ID)
    }
}

fn record(zone: &ZoneSimulation, id: CreatureId) -> ([f32; 3], [f32; 3]) {
    let state = zone.snapshot().unwrap();
    let creature = state
        .creatures
        .iter()
        .find(|creature| creature.creature_id == id)
        .unwrap();
    (creature.position, creature.velocity)
}

fn health(zone: &ZoneSimulation, id: CreatureId) -> u32 {
    let state = zone.snapshot().unwrap();
    state
        .creatures
        .iter()
        .find(|creature| creature.creature_id == id)
        .unwrap()
        .health
}

fn speed([x, y, z]: [f32; 3]) -> f32 {
    (x * x + y * y + z * z).sqrt()
}

#[test]
fn walking_into_a_boulder_rolls_it_slowly() {
    let mut scene = Scene::new(content(None));
    let (start, _) = scene.boulder();
    scene.send(arena::walk(arena::NORTHWARD));
    // Reach it (about 12 ticks of walking), then shoulder it for a second.
    scene.ticks(72);
    let (rolled, velocity) = scene.boulder();
    assert!(
        rolled[2] > start[2] + 5.0,
        "the walk moved it: {start:?} -> {rolled:?}"
    );
    assert!(
        speed(velocity) <= WALK_PUSH_SPEED * 1.5,
        "a shoulder is slow: {velocity:?}"
    );
    assert!(
        rolled[2] < start[2] + 150.0,
        "and the player keeps it slow: {rolled:?}"
    );
    let player = scene.zone.snapshot().unwrap().players[0].position;
    assert!(
        player[2] < rolled[2] - 70.0,
        "units meet its sphere and stay behind it: {player:?} vs {rolled:?}"
    );
    // Stopping leaves it to stop too.
    scene.send(arena::stand(arena::NORTHWARD));
    scene.ticks(180);
    let (_, velocity) = scene.boulder();
    assert_eq!(velocity, [0.0; 3], "it comes to rest");
}

#[test]
fn a_shield_bash_sends_it_much_faster_than_a_walk() {
    let mut scene = Scene::new(content(None));
    scene.use_ability(ids::SHIELD_BASH, Some(EntityRef::Creature(BOULDER_ID)));
    scene.ticks(2);
    let (_, velocity) = scene.boulder();
    assert!(
        speed(velocity) > WALK_PUSH_SPEED * 3.0,
        "a bash launches it far faster than a walk: {velocity:?}"
    );
}

#[test]
fn a_fast_boulder_hurts_and_knocks_back_a_slow_one_stops() {
    // Fast: 8 units per tick, northward, from 2 m south of the boar.
    let mut fast = Scene::new(content(Some(600)));
    fast.restore(|state| {
        state.creatures[0].velocity = [0.0, 0.0, 8.0];
        state.boulders[0].state.pusher = Some(1);
    });
    let boar_health = health(&fast.zone, BOAR_ID);
    let (boar_before, _) = record(&fast.zone, BOAR_ID);
    fast.ticks(90);
    assert!(
        health(&fast.zone, BOAR_ID) < boar_health,
        "a fast boulder hurts what it hits"
    );
    let (boar_after, _) = record(&fast.zone, BOAR_ID);
    assert!(
        boar_after[2] > boar_before[2] + 50.0,
        "and knocks it back: {boar_before:?} -> {boar_after:?}"
    );

    // Slow: below impact speed, the same boar stops it, unhurt.
    let mut slow = Scene::new(content(Some(330)));
    slow.restore(|state| {
        state.creatures[0].velocity = [0.0, 0.0, IMPACT_SPEED * 0.6];
        state.boulders[0].state.pusher = Some(1);
    });
    let boar_health = health(&slow.zone, BOAR_ID);
    let (boar_before, _) = record(&slow.zone, BOAR_ID);
    slow.ticks(60);
    assert_eq!(
        health(&slow.zone, BOAR_ID),
        boar_health,
        "a slow boulder does no harm"
    );
    let (boar_after, _) = record(&slow.zone, BOAR_ID);
    assert!(
        (boar_after[2] - boar_before[2]).abs() < 5.0,
        "and no knockback: {boar_before:?} -> {boar_after:?}"
    );
    let (rolled, _) = slow.boulder();
    assert!(
        rolled[2] < boar_after[2] - 70.0 && rolled[2] > 205.0,
        "it reaches the boar and is stopped by it: {rolled:?}, boar {boar_after:?}"
    );
}

#[test]
fn a_boulder_cannot_be_broken() {
    let mut scene = Scene::new(content(None));
    scene.restore(|state| state.creatures[0].health = 1);
    scene.use_ability(ids::SHIELD_BASH, Some(EntityRef::Creature(BOULDER_ID)));
    scene.ticks(30);
    let state = scene.zone.snapshot().unwrap();
    assert_eq!(state.creatures[0].life, CreatureLife::Alive);
    assert_eq!(state.creatures[0].health, 1, "attacks never reduce it");
}

#[test]
fn an_idle_boulder_returns_to_its_spawn_after_the_timer() {
    let mut scene = Scene::new(content(None));
    let (start, _) = scene.boulder();
    scene.restore(|state| {
        state.creatures[0].position = [400.0, 70.0, 900.0];
        state.boulders[0].state.idle = RETURN_TICKS - 5;
    });
    assert_eq!(scene.boulder().0[2], 900.0, "it stayed where it was left");
    scene.ticks(10);
    let (back, velocity) = scene.boulder();
    assert_eq!(back, start, "it returned to its spot");
    assert_eq!(velocity, [0.0; 3], "at rest");
    let state = scene.zone.snapshot().unwrap();
    assert_eq!(state.boulders[0].state.idle, 0, "its timer is cleared");
}

#[test]
fn a_restored_zone_continues_the_roll_exactly() {
    let mut original = Scene::new(content(Some(600)));
    original.send(arena::walk(arena::NORTHWARD));
    original.ticks(40);
    original.use_ability(ids::SHIELD_BASH, Some(EntityRef::Creature(BOULDER_ID)));
    original.ticks(1);
    let snapshot = original.zone.snapshot().unwrap();
    assert!(
        snapshot.boulders[0].state.spin != [0.0; 3] || snapshot.creatures[0].velocity != [0.0; 3]
    );
    let mut restored = Scene(Solo::new(support::restored(&original.zone, |_| ())));
    original.ticks(120);
    restored.ticks(120);
    let (left, right) = (
        original.zone.snapshot().unwrap(),
        restored.zone.snapshot().unwrap(),
    );
    assert_eq!(left.creatures, right.creatures, "identical continuation");
    assert_eq!(left.boulders, right.boulders, "spin and timers too");
}

#[test]
fn greyhavens_boulder_rolls_off_the_spur_into_the_gateway() {
    let content = greyhaven_vale::content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    let boulder_id = CreatureId::new(925);
    let boulder = state
        .creatures
        .iter()
        .find(|creature| creature.creature_id == boulder_id)
        .unwrap()
        .position;
    // South of the boulder on the spur's rim: uphill, with the gateway to the north (-Z).
    state.players[0].position = [boulder[0], boulder[1] + 40.0, boulder[2] + 140.0];
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    let mut sequence = 1;
    zone.apply_command(
        1,
        sequence,
        ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 32_768, // -Z
        },
    )
    .unwrap();
    sequence += 1;
    let (start, _) = record(&zone, boulder_id);
    let mut peak = 0.0_f32;
    for tick in 0..240 {
        zone.advance_tick().unwrap();
        let (position, velocity) = record(&zone, boulder_id);
        peak = peak.max(speed(velocity));
        if tick == 10 {
            // A single shoulder is enough to dislodge it.
            zone.apply_command(
                1,
                sequence,
                ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing: 32_768,
                },
            )
            .unwrap();
        }
        if position[2] < start[2] - 500.0 {
            break;
        }
    }
    let (position, _) = record(&zone, boulder_id);
    assert!(
        peak >= IMPACT_SPEED,
        "rolling downhill makes it dangerous: peak {peak}"
    );
    assert!(
        position[2] < start[2] - 100.0,
        "it left the rim toward the gateway: {start:?} -> {position:?}"
    );
}
