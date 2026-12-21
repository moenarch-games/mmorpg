//! Delving Heights on foot (#1394): along the Delving Track over the Delving Run's footbridge,
//! then off the road up the open hillside to the Delving Mine's pad and on to its eastern
//! slope. Walked on the zone's own physics, so it holds for the accepted ground and, in a
//! candidate build (`docs/TERRAIN_CANDIDATE.md`), for the candidate's.
//!
//! `MMORPG_ROUTE_TRAIL=<file>` writes the walked trail as CSV for the review's route profile.
use std::sync::Arc;

use mmorpg_core::{ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;

/// The Delving Run's footbridge and the road either side of it.
const BRIDGE: [[i32; 2]; 5] = [
    [64_781, -62_138],
    [67_688, -61_700],
    [70_156, -61_400],
    [72_563, -61_500],
    [75_469, -61_975],
];
/// Off the road: up the hillside north-east of the Track to the pad's western apron, round its
/// south and down the eastern slope.
const HILLSIDE: [[i32; 2]; 7] = [
    [79_000, -62_750],
    [84_000, -66_500],
    [89_000, -70_500],
    [95_000, -76_000],
    [102_500, -75_000],
    [108_000, -64_500],
    [115_000, -60_000],
];
/// The bridge deck's reach along the Track, in units: off the ground by design.
const DECK: [i32; 2] = [68_000, 72_400];

fn player_at(feet: [i32; 2]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    let ground = zone.content().definition().ground_at(feet[0], feet[1]);
    state.players[0].position = mmorpg_core::physics::from_units([feet[0], ground + 100, feet[1]]);
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

fn feet(zone: &ZoneSimulation) -> [f32; 3] {
    let [x, y, z] = zone.snapshot().unwrap().players[0].position;
    [x, y - 90.0, z]
}

/// The heading from `from` toward `to`: 0 faces +Z, 16 384 faces +X.
fn heading(from: [f32; 3], to: [i32; 2]) -> u16 {
    let angle = (to[0] as f32 - from[0]).atan2(to[1] as f32 - from[2]);
    (angle.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * 65_536.0) as u32 as u16
}

/// Walks the player through `waypoints`, returning every tick's feet. Panics when a waypoint is
/// not reached in time or the player moves more than half a metre in one tick.
fn walk(zone: &mut ZoneSimulation, sequence: &mut u32, waypoints: &[[i32; 2]]) -> Vec<[f32; 3]> {
    let mut trail = vec![feet(zone)];
    for &goal in waypoints {
        let mut ticks: u64 = 0;
        loop {
            let at = feet(zone);
            if (goal[0] as f32 - at[0]).hypot(goal[1] as f32 - at[2]) < 150.0 {
                break;
            }
            assert!(
                ticks < mmorpg_core::golden::t30(2_400),
                "stuck at {at:?} on the way to {goal:?}"
            );
            *sequence += 1;
            let facing = heading(at, goal);
            let step = ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing,
            };
            zone.apply_command(1, *sequence, step).unwrap();
            zone.advance_tick().unwrap();
            let next = feet(zone);
            assert!(
                (next[0] - at[0]).hypot(next[2] - at[2]) <= 50.0 && (next[1] - at[1]).abs() <= 50.0,
                "{at:?} -> {next:?}"
            );
            trail.push(next);
            ticks += 1;
        }
    }
    trail
}

#[test]
fn the_track_bridge_and_hillside_are_walked_on_the_ground() {
    let mut zone = player_at(BRIDGE[0]);
    let mut sequence = 0;
    let mut trail = walk(&mut zone, &mut sequence, &BRIDGE[1..]);
    trail.extend(walk(&mut zone, &mut sequence, &HILLSIDE));

    let definition = zone.content().definition();
    let mut rows = String::from("x,z,feet,ground\n");
    let mut worst: f32 = 0.0;
    for &[x, y, z] in &trail {
        let ground = definition.ground_at(x.round() as i32, z.round() as i32) as f32;
        rows.push_str(&format!("{x:.0},{z:.0},{y:.0},{ground:.0}\n"));
        let on_deck =
            (DECK[0] as f32..=DECK[1] as f32).contains(&x) && (z + 61_400.0).abs() < 800.0;
        if !on_deck {
            worst = worst.max((y - ground).abs());
        }
    }
    if let Some(path) = std::env::var_os("MMORPG_ROUTE_TRAIL") {
        std::fs::write(path, rows).unwrap();
    }
    // The collider and the ground the game reads agree: the capsule stands on what
    // `ground_at` reports, within a slope's contact offset.
    assert!(
        worst <= 80.0,
        "feet up to {worst} units from the ground off the bridge"
    );
}
