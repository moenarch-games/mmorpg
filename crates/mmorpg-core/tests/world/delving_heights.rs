//! Delving Heights on foot (#1394): along the Delving Track over the Delving Run's footbridge,
//! then off the road up the open hillside to the Delving Mine's pad and on to its eastern
//! slope. Walked on the zone's own physics, so it holds for the accepted ground and, in a
//! candidate build (`docs/TERRAIN_CANDIDATE.md`), for the candidate's.
//!
//! `MMORPG_ROUTE_TRAIL=<file>` writes the walked trail as CSV for the review's route profile.
use crate::support::route::walk;

use std::sync::Arc;

use mmorpg_core::{ZoneId, ZoneSimulation};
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

pub(super) fn player_at(feet: [i32; 2]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    let ground = zone.content().definition().ground_at(feet[0], feet[1]);
    state.players[0].position = mmorpg_core::physics::from_units([feet[0], ground + 100, feet[1]]);
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

#[test]
fn the_track_bridge_and_hillside_are_walked_on_the_ground() {
    let mut zone = player_at(BRIDGE[0]);
    let mut sequence = 0;
    let mut trail = walk(&mut zone, &mut sequence, &BRIDGE[1..], 150.0, 2_400);
    trail.extend(walk(&mut zone, &mut sequence, &HILLSIDE, 150.0, 2_400));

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
