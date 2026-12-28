//! Walking the region's roads on foot: shared by the farmland, highlands and marsh journeys.
use crate::support::route;

use mmorpg_core::ZoneSimulation;
use mmorpg_greyhaven::greyhaven_vale;

pub use route::feet;

/// Walks the player along `waypoints`. Panics if a waypoint is not reached in time.
pub fn walk(zone: &mut ZoneSimulation, sequence: &mut u32, waypoints: &[[i32; 2]]) {
    route::walk(zone, sequence, waypoints, 40.0, 1_500);
}

/// The designed road named `name` (#816).
pub fn road(name: &str) -> &'static [[i32; 2]] {
    greyhaven_vale::roads()
        .iter()
        .find(|road| road.name == name)
        .unwrap_or_else(|| panic!("no road {name}"))
        .points
}
