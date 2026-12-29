//! Bandit Highlands (#425): from the Redbrand camp at the Greyfang cave's north mouth a player
//! walks the Greyfang Road up through the Highland Pass onto the high ground, along it into the
//! bandit stronghold and back into the Vale, all on the zone's own physics (#816).
use super::road_walk::{feet, road, walk};

use std::sync::Arc;

use mmorpg_core::{ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale::{self, design, highlands, terrain};

/// The walking route tested on bare terrain: the region's Redbrand garrison (#502) has its own
/// test, and a level 1 walker would not survive it.
fn player_at(feet: [i32; 2]) -> ZoneSimulation {
    let definition = greyhaven_vale::greyhaven_vale_definition();
    let mut zone = ZoneSimulation::with_definition(ZoneId::new(1), definition).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    let ground = zone.content().definition().ground_at(feet[0], feet[1]);
    state.players[0].position = mmorpg_core::physics::from_units([feet[0], ground + 100, feet[1]]);
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

/// The Greyfang Road through the pass, the Lookout Path out to the lookout's knoll and back,
/// on through the stronghold's gate to its campfire and home to the Vale (#528, #816).
#[test]
fn a_player_walks_the_roads_to_the_lookout_and_the_stronghold_and_back() {
    let lookout = road("Lookout Path");
    let greyfang = road("Greyfang Road");
    let fork = greyfang
        .iter()
        .position(|point| (point[0] - lookout[0][0]).abs() + (point[1] - lookout[0][1]).abs() < 800)
        .expect("the Lookout Path leaves the Greyfang Road");
    let climb = &greyfang[..=fork];
    let mut zone = player_at(climb[0]);
    let mut sequence = 0;
    walk(&mut zone, &mut sequence, climb);
    walk(&mut zone, &mut sequence, lookout);
    let knoll = feet(&zone);
    assert_grounded_near(&knoll, lookout[lookout.len() - 1]);
    assert!(knoll[1] > highlands::PLATEAU_Y as f32 - 100.0, "{knoll:?}");
    let back: Vec<[i32; 2]> = lookout.iter().rev().copied().collect();
    walk(&mut zone, &mut sequence, &back);
    // Along the Greyfang Road to the stronghold's gate.
    let to_gate = to_stronghold_gate();
    walk(&mut zone, &mut sequence, &to_gate[fork..]);
    assert_grounded_near(&feet(&zone), to_gate[to_gate.len() - 1]);
    // Through the gate to the campfire, 300 m beyond the Vale's old northern wall.
    walk(&mut zone, &mut sequence, &[[-800, -52_000]]);
    let camp = feet(&zone);
    assert!(camp[2] < -50_000.0, "{camp:?}");
    assert!(camp[1] > highlands::PLATEAU_Y as f32, "{camp:?}");
    assert_eq!(area(camp), Some("Bandit Highlands"));
    // Home the same way, down through the pass.
    let back: Vec<[i32; 2]> = to_gate.iter().rev().copied().collect();
    walk(&mut zone, &mut sequence, &back);
    assert_grounded_near(&feet(&zone), climb[0]);
    assert_eq!(area(feet(&zone)), Some("Greyfang Ridge"));
}

fn area(at: [f32; 3]) -> Option<&'static str> {
    greyhaven_vale::area_at(at[0] as i32, at[2] as i32).map(|area| area.name())
}

/// From the Greyfang Road's start through the Highland Pass to where the Stronghold Way leaves
/// it, then along the Stronghold Way through the stronghold's gate.
fn to_stronghold_gate() -> Vec<[i32; 2]> {
    let way = road("Stronghold Way");
    let fork = way[0];
    let greyfang = road("Greyfang Road");
    let until = greyfang
        .iter()
        .position(|point| (point[0] - fork[0]).abs() + (point[1] - fork[1]).abs() < 1_500)
        .unwrap_or(greyfang.len() - 1);
    greyfang[..=until].iter().chain(way).copied().collect()
}

fn assert_grounded_near(at: &[f32; 3], goal: [i32; 2]) {
    let ground = greyhaven_vale::greyhaven_vale_definition().ground_at(at[0] as i32, at[2] as i32);
    assert!(
        (at[1] - ground as f32).abs() < 60.0,
        "floating or sunken at {at:?} near {goal:?} (ground {ground})"
    );
}

/// Whether the grid step from `a` to `b` is walkable: no steeper than the controller's 45°.
fn walkable_step(a: i32, b: i32) -> bool {
    (a - b).abs() <= terrain::STEP
}

#[test]
fn the_sculpted_landforms_vary_and_stay_walkable_and_connected() {
    let grid = greyhaven_vale::authored_terrain();
    let (columns, rows) = (i32::from(grid.columns), i32::from(grid.rows));
    let index = |column: i32, row: i32| usize::try_from(row * columns + column).unwrap();
    let position = |column: i32, row: i32| {
        [
            terrain::ORIGIN[0] + column * terrain::STEP,
            terrain::ORIGIN[1] + row * terrain::STEP,
        ]
    };
    let cell = |[x, z]: [i32; 2]| {
        [
            (x - terrain::ORIGIN[0]) / terrain::STEP,
            (z - terrain::ORIGIN[1]) / terrain::STEP,
        ]
    };

    // The high ground proper: inside the walls, north of the Highland Pass.
    let on_high_ground = |[x, z]: [i32; 2]| {
        x > highlands::BOUNDS.min[0]
            && x < highlands::BOUNDS.max[0]
            && z > highlands::BOUNDS.min[1]
            && z <= -30_000
    };

    let mut reachable = vec![false; grid.heights.len()];
    let [start_column, start_row] = cell([0, -47_000]);
    let mut frontier = vec![(start_column, start_row)];
    reachable[index(start_column, start_row)] = true;
    while let Some((column, row)) = frontier.pop() {
        for (dc, dr) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (c, r) = (column + dc, row + dr);
            if !(0..columns).contains(&c) || !(0..rows).contains(&r) {
                continue;
            }
            let next = index(c, r);
            if reachable[next]
                || !on_high_ground(position(c, r))
                || !walkable_step(grid.heights[index(column, row)], grid.heights[next])
            {
                continue;
            }
            reachable[next] = true;
            frontier.push((c, r));
        }
    }

    let mut total = 0;
    let mut stranded = 0;
    let (mut lowest, mut highest) = (i32::MAX, i32::MIN);
    for row in 0..rows {
        for column in 0..columns {
            let at = position(column, row);
            if !on_high_ground(at) || design::on_pad(at[0], at[1], 400) {
                continue;
            }
            total += 1;
            stranded += i32::from(!reachable[index(column, row)]);
            lowest = lowest.min(grid.heights[index(column, row)]);
            highest = highest.max(grid.heights[index(column, row)]);
        }
    }
    assert!(
        stranded * 100 <= total * 3,
        "{stranded} of {total} high-ground samples are cut off"
    );
    // The high ground rises from the escarpment towards the mountains (#816).
    assert!(
        highest - lowest >= 1_200 && lowest >= highlands::PLATEAU_Y,
        "relief spans {lowest}..{highest}"
    );

    // Every route point, spawn and ledge of the high ground is on the connected walkable ground.
    let content = greyhaven_vale::content();
    let garrison = content
        .creature_spawns()
        .iter()
        .filter(|spawn| (1_000..1_100).contains(&spawn.id.get()))
        .map(|spawn| spawn.position);
    // The designed roads over the old highlands' high ground (#816) and the garrison's posts.
    let roads = ["Greyfang Road", "Stronghold Way", "Lookout Path"]
        .into_iter()
        .flat_map(|name| road(name).iter().copied())
        .filter(|point| point[1] > highlands::BOUNDS.min[1] + 2_000);
    for at in roads.chain(garrison).filter(|&at| on_high_ground(at)) {
        let [column, row] = cell(at);
        assert!(reachable[index(column, row)], "{at:?} is cut off");
    }
}
