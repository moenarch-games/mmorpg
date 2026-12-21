//! Ramps (#59): Greyhaven's mill loading dock has a shallow cart ramp a player walks up and
//! down, grounded on its slope, and a steep chute nobody can climb; both stand clear of every
//! other collider, flush against the dock, and collide as their drawn wedges (#683).

use std::sync::Arc;

use mmorpg_core::{RampRise, ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale::{self, MILL_RAMPS, ids};

/// Yaw 0 faces +Z; a quarter turn faces +X.
const EAST: u16 = 16_384;
const WEST: u16 = 49_152;
const NORTH_FACING_PLUS_Z: u16 = 0;
/// The dock stands on Millbrook Farm's terrace (#423).
const TERRACE: f32 = greyhaven_vale::basin::TERRACE_Y as f32;

struct Walker {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Walker {
    fn at(feet: [f32; 2]) -> Self {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
        zone.add_player(1).unwrap();
        let mut state = zone.snapshot().unwrap();
        state.players[0].position = [feet[0], TERRACE + 90.0, feet[1]];
        Self {
            zone: ZoneSimulation::from_snapshot(state, content).unwrap(),
            sequence: 0,
        }
    }

    fn walk(&mut self, facing: u16, ticks: usize) -> Vec<[f32; 3]> {
        self.sequence += 1;
        self.zone
            .apply_command(
                1,
                self.sequence,
                ZoneCommand::Move {
                    forward: 1,
                    strafe: 0,
                    facing,
                },
            )
            .unwrap();
        (0..ticks)
            .map(|_| {
                self.zone.advance_tick().unwrap();
                self.zone.snapshot().unwrap().players[0].position
            })
            .collect()
    }
}

/// The top of the loading dock's plank deck: the top of its generated collision (#683).
fn dock_top() -> f32 {
    let dock = greyhaven_vale::content()
        .definition()
        .static_meshes()
        .iter()
        .find(|mesh| mesh.id == ids::MILL_DOCK)
        .cloned()
        .expect("the dock collides as its art");
    #[allow(clippy::cast_precision_loss)]
    let top = (dock.position[1] + dock.vertices.iter().map(|v| v[1]).max().unwrap()) as f32;
    top
}

#[test]
fn a_player_walks_up_the_cart_ramp_onto_the_dock_and_back_down() {
    let ramp = MILL_RAMPS[0];
    assert_eq!(ramp.rises, RampRise::PosX);
    assert!((15.0..=20.0).contains(&ramp.slope_degrees()));
    // From 3 m west of the ramp's foot, east up the ramp and onto the dock.
    let mut walker = Walker::at([7_300.0, 1_950.0]);
    let path = walker.walk(EAST, mmorpg_core::golden::t30(44) as _);
    for [x, y, z] in &path {
        #[allow(clippy::cast_possible_truncation)]
        if let Some(top) = ramp.top_at(x.round() as i32, z.round() as i32) {
            let feet = f64::from(*y) - 90.0 - f64::from(TERRACE);
            // The capsule touches the slope uphill of its centre: at most its radius times
            // the slope above the surface under the centre.
            assert!(
                feet >= top - 0.5 && feet <= top + 30.0 * 150.0 / 500.0 + 1.0,
                "on the ramp at {x}: feet {feet}, top {top}"
            );
        }
    }
    // On the dock's plank deck, which collides as its art draws it (#683).
    let deck = dock_top();
    let [x, y, _] = *path.last().unwrap();
    assert!(
        x > 8_150.0 && (y - 90.0 - deck).abs() < 0.5,
        "on the dock: {x} {y}, deck {deck}"
    );
    // And back down to the ground.
    let [x, y, _] = *walker
        .walk(WEST, mmorpg_core::golden::t30(60) as _)
        .last()
        .unwrap();
    assert!(
        x < 7_550.0 && (y - TERRACE - 90.0).abs() < 0.5,
        "down again: {x} {y}"
    );
}

#[test]
fn nobody_climbs_the_steep_chute() {
    let chute = MILL_RAMPS[1];
    assert!(chute.slope_degrees() > 55.0);
    // 2 m north of the chute, walking south into it (+Z) for 3 s.
    let mut walker = Walker::at([8_250.0, 1_500.0]);
    let path = walker.walk(NORTH_FACING_PLUS_Z, mmorpg_core::golden::t30(90) as _);
    let [_, y, z] = *path.last().unwrap();
    assert!(
        z < 1_800.0 && y < TERRACE + 90.0 + 75.0,
        "held below the dock: {z} {y}"
    );
    assert!(
        path.iter().all(|[_, y, _]| *y < TERRACE + 90.0 + 150.0),
        "never on the dock"
    );
}

#[test]
fn the_ramps_stand_flush_against_the_dock_and_clear_of_everything_else() {
    let content = greyhaven_vale::content();
    // Greyhaven's ramps are placements that collide as their drawn wedges (#683): no ramp
    // bodies, but a generated mesh in each one's box, up to its top.
    assert!(content.ramps().is_empty());
    for ramp in greyhaven_vale::ramps() {
        let mesh = content
            .definition()
            .static_meshes()
            .iter()
            .find(|mesh| mesh.id == ramp.body)
            .unwrap_or_else(|| panic!("ramp {} collides as drawn", ramp.body));
        let bounds = mesh.bounds().unwrap();
        for axis in [0, 2] {
            assert_eq!(bounds.position[axis], ramp.position[axis], "{}", ramp.body);
            assert_eq!(
                bounds.half_extents[axis], ramp.half_extents[axis],
                "{}",
                ramp.body
            );
        }
        // Drawn on the terrain under it, a centimetre or two off its box's top.
        let top = bounds.position[1] + bounds.half_extents[1];
        assert!(
            (top - ramp.position[1] - ramp.half_extents[1]).abs() <= 2,
            "ramp {} tops out at {top}, not its box's",
            ramp.body
        );
    }
    let dock = content
        .definition()
        .colliders()
        .iter()
        .find(|collider| collider.id == ids::MILL_DOCK)
        .unwrap();
    for ramp in MILL_RAMPS {
        // The high end touches the dock's side and tops out at its height.
        let [dx, dz] = ramp.rises.direction();
        let high_end = [
            ramp.position[0] + dx * ramp.half_extents[0],
            ramp.position[2] + dz * ramp.half_extents[2],
        ];
        let dock_side = [
            dock.position[0] - dx * dock.half_extents[0],
            dock.position[2] - dz * dock.half_extents[2],
        ];
        if dx != 0 {
            assert_eq!(high_end[0], dock_side[0]);
        } else {
            assert_eq!(high_end[1], dock_side[1]);
        }
        // Its top meets the dock's deck, which the art draws on the terrain a few centimetres
        // below the ramp's top: a step down, never up.
        let step =
            ramp.position[1] + ramp.half_extents[1] - dock.position[1] - dock.half_extents[1];
        assert!(
            (0..=10).contains(&step),
            "ramp {} tops out {step} above the dock",
            ramp.body
        );
        for collider in content.definition().colliders() {
            // Its own generated wedge's bounds.
            if collider.id == ramp.body {
                continue;
            }
            let overlaps = (0..3).all(|axis| {
                collider.position[axis] - collider.half_extents[axis]
                    < ramp.position[axis] + ramp.half_extents[axis]
                    && collider.position[axis] + collider.half_extents[axis]
                        > ramp.position[axis] - ramp.half_extents[axis]
            });
            assert!(
                !overlaps,
                "ramp {} overlaps collider {}",
                ramp.body, collider.id
            );
        }
    }
}
