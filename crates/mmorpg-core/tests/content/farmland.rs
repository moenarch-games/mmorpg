//! Farmland and Hamlets (#424) in the redesigned region (#816): from the Vale a player walks the
//! King's Road across the open downs to the landmark tower and back, and on to the region's
//! southern edge, all on the zone's own physics.
use super::road_walk::{feet, road, walk};

use std::sync::Arc;

use mmorpg_core::{ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale::{self, farmland};

fn player_at(feet: [i32; 2]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    let ground = zone.content().definition().ground_at(feet[0], feet[1]);
    state.players[0].position = mmorpg_core::physics::from_units([feet[0], ground + 100, feet[1]]);
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

#[test]
fn a_player_walks_the_kings_road_to_the_tower_and_back_into_the_vale() {
    let mut zone = player_at([0, 15_000]);
    let mut sequence = 0;
    // The King's Road leaves the Vale southward across the open downs (#816).
    let kings_road = road("King's Road");
    let to_tower: Vec<[i32; 2]> = kings_road
        .iter()
        .copied()
        .take_while(|point| point[1] <= 48_000)
        .collect();
    walk(&mut zone, &mut sequence, &to_tower);
    walk(&mut zone, &mut sequence, &[[2_000, 44_000]]);
    let tower = feet(&zone);
    assert_eq!(
        greyhaven_vale::area_at(tower[0] as i32, tower[2] as i32).map(|area| area.name()),
        Some("Farmland and Hamlets"),
        "{tower:?}"
    );
    // And back up into the Vale without a break.
    let home: Vec<[i32; 2]> = to_tower
        .iter()
        .rev()
        .copied()
        .chain([[0, 15_000]])
        .collect();
    walk(&mut zone, &mut sequence, &home);
    let home = feet(&zone);
    assert_eq!(
        greyhaven_vale::area_at(home[0] as i32, home[2] as i32).map(|area| area.name()),
        Some("Southmeadow Downs")
    );
}

#[test]
fn the_kings_road_runs_on_to_the_regions_southern_edge() {
    let kings_road = road("King's Road");
    let start = kings_road[kings_road.len() / 2];
    let mut zone = player_at(start);
    let mut sequence = 0;
    walk(
        &mut zone,
        &mut sequence,
        &kings_road[kings_road.len() / 2..],
    );
    let end = feet(&zone);
    assert!(end[2] > 90_000.0, "{end:?}");
    assert!(farmland::BOUNDS.max[1] < end[2] as i32);
}
