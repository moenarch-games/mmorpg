//! Deterministic work sample of the zone's water lookups by position (#2096), printed as the
//! `operations` part of `coding-tooling/work-evidence/v1` for `.performance/contract.json`
//! (`scripts/operation-work.py` merges it with the others). Nothing here is timed.
//!
//! Every tick asks the water under each player (breath, swimming, current, leaps, carried
//! loads) and under each creature and debris piece (`ZoneContent::waters_over`), and both
//! clients ask it for each drawn player every frame. The lookup reads the volumes whose bounds
//! touch the point's 32 m bucket, then the callers test those volumes' footprints until one
//! contains the point. Counted at every point of a 10.03 m grid over each zone's water and 50 m
//! round it: the most bounds and footprints one lookup tests. The linear scan it replaced, on
//! stderr for comparison, tested every volume's bounds on dry land.

use mmorpg_core::{WaterVolume, ZoneContent};

/// The most bounds and footprints one lookup tested over the grid, by the index and by the
/// linear scan, and the volumes.
fn sample(content: &ZoneContent) -> ([usize; 2], [usize; 2], usize) {
    let waters = content.waters();
    let mut area = [i32::MAX, i32::MIN, i32::MAX, i32::MIN];
    for water in waters {
        let points = water
            .channel
            .as_ref()
            .map_or_else(|| vec![water.centre], |channel| channel.points.clone());
        let reach = water.radii[0].max(water.radii[1]) + 5_000;
        for [x, z] in points {
            area = [
                area[0].min(x - reach),
                area[1].max(x + reach),
                area[2].min(z - reach),
                area[3].max(z + reach),
            ];
        }
    }
    let footprints = |list: &[WaterVolume], x: i32, z: i32| {
        list.iter()
            .position(|water| water.contains(x, z))
            .map_or(list.len(), |at| at + 1)
    };
    let (mut indexed, mut linear) = ([0, 0], [0, 0]);
    for z in (area[2]..=area[3]).step_by(1_003) {
        for x in (area[0]..=area[1]).step_by(1_003) {
            let [(near, near_bounds), (all, all_bounds)] = content.waters_over_counted(x, z);
            indexed = [
                indexed[0].max(near_bounds),
                indexed[1].max(footprints(near, x, z)),
            ];
            linear = [
                linear[0].max(all_bounds),
                linear[1].max(footprints(all, x, z)),
            ];
        }
    }
    (indexed, linear, waters.len())
}

fn main() {
    mmorpg_greyhaven::install();
    let zones = [
        (1, mmorpg_greyhaven::greyhaven_vale::content()),
        (2, mmorpg_greyhaven::isendale::content()),
    ];
    let samples: Vec<String> = zones
        .iter()
        .map(|(zone, content)| {
            let ([bounds, footprints], [linear_bounds, linear_footprints], volumes) =
                sample(content);
            eprintln!(
                "zone {zone}: {volumes} volumes; indexed {bounds} bounds, {footprints} footprints; \
                 linear {linear_bounds} bounds, {linear_footprints} footprints"
            );
            format!(
                "{{\"dimensions\":{{\"zone\":{zone}}},\"metrics\":{{\"largest_lookup_bounds_tests\":{bounds},\"largest_lookup_footprint_tests\":{footprints},\"water_volumes\":{volumes}}}}}"
            )
        })
        .collect();
    println!(
        "{{\"operations\":[{{\"id\":\"zone-water-lookup\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
}
