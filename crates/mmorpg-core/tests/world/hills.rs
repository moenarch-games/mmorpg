//! The land round the Vale's heart (#159, #816): the region's designed landscape, joined to the
//! heart's authored rim without a seam, which the zone's physics walks units on.
use super::delving_heights::player_at;
use crate::support::route::walk;

use mmorpg_greyhaven::greyhaven_vale::{self, SPAWN_PLAZA, design, terrain};

fn ground_at(x: i32, z: i32) -> i32 {
    greyhaven_vale::content().definition().ground_at(x, z)
}

#[test]
fn the_outposts_floor_stays_level_and_the_land_round_the_heart_rolls_walkably() {
    let grid = greyhaven_vale::authored_terrain();
    assert_eq!((grid.columns, grid.rows), (terrain::COLUMNS, terrain::ROWS));
    let at = |column: i32, row: i32| {
        grid.heights[usize::try_from(row * i32::from(grid.columns) + column).unwrap()]
    };
    let (mut lowest, mut highest, mut steepest) = (i32::MAX, i32::MIN, 0_i64);
    for row in 0..i32::from(grid.rows) {
        for column in 0..i32::from(grid.columns) - 1 {
            let [x, z] = [
                terrain::ORIGIN[0] + column * terrain::STEP,
                terrain::ORIGIN[1] + row * terrain::STEP,
            ];
            if SPAWN_PLAZA.contains(x, z) {
                assert_eq!(at(column, row), 0, "the plaza stays level at {x}, {z}");
            }
            // The designed land round the heart, within the Vale's old square, off its rivers.
            let round_heart = x.abs().max(z.abs()) <= 20_400
                && greyhaven_vale::beyond_core(x, z) > 0
                && greyhaven_vale::beyond_core(x + terrain::STEP, z) > 0
                && design::river_distance(x, z) > 600
                && design::river_distance(x + terrain::STEP, z) > 600;
            if !round_heart {
                continue;
            }
            lowest = lowest.min(at(column, row));
            highest = highest.max(at(column, row));
            steepest = steepest.max(i64::from((at(column + 1, row) - at(column, row)).abs()));
        }
    }
    assert!(
        highest - lowest >= 600,
        "the land rolls {lowest}..{highest}"
    );
    // At most a 35° rise between neighbouring samples: walkable for the controller (45°).
    assert!(
        steepest * 1_000 <= i64::from(terrain::STEP) * 700,
        "steepest step {steepest}"
    );
}

#[test]
fn a_player_walks_from_the_heart_out_along_the_westmere_road() {
    let road = greyhaven_vale::roads()
        .iter()
        .find(|road| road.name == "Westmere Road")
        .expect("the Westmere Road leaves the heart")
        .points;
    // From the top of the Wolfrun Climb out across the heart's edge, about 150 m.
    let route: Vec<[i32; 2]> = road
        .iter()
        .copied()
        .take_while(|point| point[0] > -20_000)
        .collect();
    assert!(greyhaven_vale::beyond_core(route[0][0], route[0][1]) < 0);
    assert!(greyhaven_vale::beyond_core(route[route.len() - 1][0], route[route.len() - 1][1]) > 0);
    let mut zone = player_at(route[0]);
    let trail = walk(&mut zone, &mut 0, &route[1..], 40.0, 600);
    for at in trail.iter().step_by(10) {
        let ground = ground_at(at[0].round() as i32, at[2].round() as i32) as f32;
        assert!(
            (at[1] - ground).abs() <= 40.0,
            "feet {at:?} follow the ground {ground}"
        );
    }
}
