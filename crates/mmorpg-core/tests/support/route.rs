//! Walking a route on foot through the zone's own physics.
#![allow(dead_code)]

use mmorpg_core::{ZoneCommand, ZoneSimulation};

pub fn feet(zone: &ZoneSimulation) -> [f32; 3] {
    let [x, y, z] = zone.snapshot().unwrap().players[0].position;
    [x, y - 90.0, z]
}

/// The heading from `from` toward `to`: 0 faces +Z, 16 384 faces +X.
fn heading(from: [f32; 3], to: [i32; 2]) -> u16 {
    let angle = (to[0] as f32 - from[0]).atan2(to[1] as f32 - from[2]);
    (angle.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * 65_536.0) as u32 as u16
}

/// Walks the player to within `reach` of each of `waypoints`, returning every tick's feet.
/// Panics when a waypoint takes longer than `limit` ticks (at 30 Hz) or the player moves more
/// than half a metre in one tick.
pub fn walk(
    zone: &mut ZoneSimulation,
    sequence: &mut u32,
    waypoints: &[[i32; 2]],
    reach: f32,
    limit: u64,
) -> Vec<[f32; 3]> {
    let mut trail = vec![feet(zone)];
    for &goal in waypoints {
        let mut ticks: u64 = 0;
        loop {
            let at = feet(zone);
            if (goal[0] as f32 - at[0]).hypot(goal[1] as f32 - at[2]) < reach {
                break;
            }
            assert!(
                ticks < mmorpg_core::golden::t30(limit),
                "stuck at {at:?} on the way to {goal:?}"
            );
            *sequence += 1;
            let step = ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: heading(at, goal),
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
