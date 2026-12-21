#[path = "support/visibility_oracle.rs"]
mod visibility_oracle;

use std::sync::Arc;

use mmorpg_core::{
    CanonicalPlayerCombat, CanonicalPlayerSnapshot, INTEREST_RADIUS_UNITS,
    MAX_CONTENT_COORDINATE_UNITS, ZoneCommand, ZoneDefinition, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale_definition;
use mmorpg_protocol::encode_snapshot;
use visibility_oracle::exhaustive_projection;

/// Interest radius; cell width equals it, so layouts below scale with it.
const R: i32 = INTEREST_RADIUS_UNITS;

/// World-axis headings for forward movement: yaw 0 faces +Z, 90° faces +X.
const EAST: u16 = 16_384;
const SOUTH: u16 = 32_768;
const SOUTH_WEST: u16 = 40_960;

fn run(facing: u16) -> ZoneCommand {
    ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing,
    }
}

fn assert_wire_parity(zone: &ZoneSimulation) {
    let canonical = zone.snapshot().unwrap();
    for observer in &canonical.players {
        let expected = exhaustive_projection(&canonical, observer);
        let actual = zone.snapshot_for_player(observer.player_id).unwrap();
        assert_eq!(actual, expected, "observer {}", observer.player_id);
        // Positions beyond the compact wire range fail closed identically.
        assert_eq!(
            encode_snapshot(&actual),
            encode_snapshot(&expected),
            "observer {} at tick {}",
            observer.player_id,
            canonical.tick
        );
    }
}

fn zone_at(positions: &[[i32; 3]], definition: ZoneDefinition) -> ZoneSimulation {
    let empty = ZoneSimulation::with_definition(ZoneId::new(9), definition).unwrap();
    let mut canonical = empty.snapshot().unwrap();
    canonical.players = positions
        .iter()
        .enumerate()
        .map(|(index, &position)| CanonicalPlayerSnapshot {
            copper: 0,
            player_id: u32::try_from(positions.len() - index).unwrap(),
            position: mmorpg_core::physics::from_units(position),
            velocity: [0.0; 3],
            facing: 0,
            forward: 0,
            strafe: 0,
            jump_pending: false,
            rise: 0,
            breath: mmorpg_core::Breath::FULL,
            last_sequence: 3,
            spawn_slot: u16::try_from(index).unwrap(),
            inventory: mmorpg_core::Inventory::default(),
            inventory_revision: 1,
            equipment: mmorpg_core::Equipment::default(),
            combat: CanonicalPlayerCombat::default(),
            chat_ready_at: 0,
            chat: Vec::new(),
            quests: mmorpg_core::QuestLog::default(),
            waystones: mmorpg_core::WaystoneSet::EMPTY,
            discoveries: std::collections::BTreeSet::new(),
            mastery: mmorpg_core::WeaponMastery::default(),
            practice: Vec::new(),
            caches: std::collections::BTreeSet::new(),
            rares: std::collections::BTreeSet::new(),
            character: None,
            depths: mmorpg_core::DepthsRecord::default(),
            appearance: mmorpg_core::Appearance::DEFAULT,
            reset_cooldown: 0,
        })
        .collect();
    ZoneSimulation::from_snapshot(canonical, Arc::clone(empty.content())).unwrap()
}

#[test]
fn multi_tick_membership_transitions_match_exhaustive_wire_output() {
    let mut zone = zone_at(
        &[
            [R - 10, 50, 0],
            [-R + 1, 50, -R + 1],
            [3 * R, 50, 3 * R],
            [0, 50, R],
            [3 * R / 5, 50, 4 * R / 5],
        ],
        ZoneDefinition::default(),
    );
    assert_wire_parity(&zone);
    zone.advance_tick().unwrap(); // stationary
    assert_wire_parity(&zone);
    zone.apply_command(3, 4, run(EAST)).unwrap(); // same cell
    zone.advance_tick().unwrap();
    assert_wire_parity(&zone);
    zone.apply_command(5, 4, run(EAST)).unwrap();
    zone.apply_command(4, 4, run(SOUTH_WEST)).unwrap(); // crosses both negative axes
    for tick in 0..18 {
        zone.advance_tick().unwrap();
        assert_wire_parity(&zone);
        if tick == 6 {
            let checkpoint = zone.snapshot().unwrap();
            zone = ZoneSimulation::from_snapshot(checkpoint.clone(), Arc::clone(zone.content()))
                .unwrap();
            assert_eq!(zone.snapshot().unwrap(), checkpoint);
            assert_wire_parity(&zone);
        }
    }
    assert!(zone.remove_player(2));
    assert_wire_parity(&zone);
    zone.add_player(2).unwrap();
    assert_wire_parity(&zone);
    zone.advance_tick().unwrap();
    assert_wire_parity(&zone);
}

#[test]
fn collision_corrections_and_extreme_bodies_preserve_reference_parity() {
    // Player 2 runs from the hub plaza into the keep's south face at z = 700.
    let mut colliding = zone_at(
        &[[-1_550, 90, 1_250], [450, 90, 1_250]],
        greyhaven_vale_definition(),
    );
    colliding.apply_command(2, 4, run(SOUTH)).unwrap();
    for _ in 0..mmorpg_core::golden::t30(120) {
        colliding.advance_tick().unwrap();
        assert_wire_parity(&colliding);
    }
    assert_eq!(
        mmorpg_core::physics::to_units(
            colliding
                .snapshot()
                .unwrap()
                .players
                .iter()
                .find(|player| player.player_id == 2)
                .unwrap()
                .position
        ),
        // The keep collides as the fort art draws it (#683): its portal's jamb turns the walker east.
        [-1_533, 90, 735],
        "the shared physics collider must correct the nominal movement"
    );

    let mut edge = zone_at(
        &[[i32::MAX - 50, 50, 0], [i32::MIN + 31, 50, 0]],
        ZoneDefinition::default(),
    );
    edge.apply_command(2, 4, run(EAST)).unwrap();
    for _ in 0..mmorpg_core::golden::t30(3) {
        edge.advance_tick().unwrap();
        assert_wire_parity(&edge);
    }
}

#[test]
fn players_running_on_unenclosed_content_stay_encodable() {
    // Default content has no walls, no ground and no gravity. Two players who
    // see each other run east until the 4 km world limits stop them (#424).
    let mut zone = ZoneSimulation::new(ZoneId::new(9));
    for player_id in [1, 2] {
        zone.add_player(player_id).unwrap();
        zone.apply_command(player_id, 1, run(EAST)).unwrap();
    }
    for _ in 0..mmorpg_core::golden::t30(19_600) {
        zone.advance_tick().unwrap();
        for viewer in [1, 2] {
            let projection = zone.snapshot_for_player(viewer).unwrap();
            assert_eq!(projection.entities.len(), 2);
            encode_snapshot(&projection).unwrap();
        }
    }
    let positions: Vec<_> = zone
        .snapshot()
        .unwrap()
        .players
        .iter()
        .map(|player| mmorpg_core::physics::to_units(player.position))
        .collect();
    // Player 2 spawned 2 m ahead and rests against the limit; player 1 caught up, slid
    // around it (#273) and rests against the limit beside it.
    let front = MAX_CONTENT_COORDINATE_UNITS - 30;
    assert_eq!(positions[1], [front, 90, 0]);
    assert_eq!([positions[0][0], positions[0][1]], [front, 90]);
    // The side chosen at the touching-body tie is backend-specific. Both capsules must
    // stop beside each other, separated by their diameter and at most the outward nudge.
    let diameter = 2 * mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[2];
    assert!((diameter..=diameter + 2).contains(&positions[0][2].abs()));
    assert_wire_parity(&zone);
}
