//! The grass field's tiles (#1760): thick on Barrowdown's green, never inside a house, on a lane
//! or in water, rooted on the drawn ground; the Outpost's composed ground grows where its cards
//! stood and nowhere else.
use mmorpg_greyhaven::greyhaven_vale::settlements::{self, Building};
use mmorpg_presentation::{
    StaticScene,
    grass::{FIELD_STEP, FieldTile, GRASS_CARDS, Grass},
};
use mmorpg_scenery::greyhaven_vale_scenery;

/// Every lattice sample of `tile`: where it stands (metres) and its coverage.
fn samples(tile: &FieldTile) -> impl Iterator<Item = (f64, f64, f32, [u8; 4])> + '_ {
    let n = tile.samples as usize;
    let step = f64::from(tile.size) / (n - 1) as f64;
    (0..n * n).map(move |i| {
        let (k, l) = (i % n, i / n);
        (
            f64::from(tile.origin[0]) + k as f64 * step,
            f64::from(tile.origin[1]) + l as f64 * step,
            tile.heights[i],
            tile.coverage[i],
        )
    })
}

fn units(v: f64) -> i32 {
    (v * 100.).round() as i32
}

/// The tile whose square holds `(x, z)` metres, if any.
fn tile_at(grass: &Grass, x: f64, z: f64) -> Option<usize> {
    (0..grass.tile_count()).find(|&index| {
        let [x0, z0, x1, z1] = grass.tile_rect(index);
        (x0..x1).contains(&x) && (z0..z1).contains(&z)
    })
}

#[test]
fn the_field_grows_round_barrowdown_but_not_in_its_houses_on_its_lanes_or_in_water() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    let grass = Grass::new(&scene, &scenery);
    let houses: Vec<_> = scenery
        .props
        .iter()
        .filter(|prop| {
            prop.collider
                .is_some_and(|id| settlements::building(id) == Some(Building::House))
        })
        .map(|prop| prop.footprint())
        .collect();
    let index = tile_at(&grass, 530., 650.).unwrap();
    let tile = grass.tile(index).expect("Barrowdown grows grass");
    let n = tile.samples as usize;
    assert_eq!(tile.heights.len(), n * n);
    assert_eq!(tile.coverage.len(), n * n);
    assert!((f64::from(tile.size) / (n - 1) as f64 - FIELD_STEP).abs() < 1e-6);
    let mut grown = 0;
    for (i, (x, z, y, cover)) in samples(&tile).enumerate() {
        // Every root lies on the drawn ground.
        if i % 31 == 0 {
            assert!(
                (f64::from(y) - scene.surface_y(x, z)).abs() < 1e-3,
                "({x}, {z}) floats"
            );
        }
        if cover.iter().all(|&c| c == 0) {
            continue;
        }
        grown += 1;
        let at = [units(x), units(z)];
        assert!(
            houses.iter().all(|house| house.distance(at) > 0),
            "grass at {at:?} grows in a house"
        );
        assert!(
            scenery.road_distance(at) > 0,
            "grass at {at:?} grows on a lane"
        );
        assert!(
            scenery.water_distance(at) > 0,
            "grass at {at:?} grows in water"
        );
    }
    assert!(
        grown > n * n / 3,
        "only {grown} samples grow grass round Barrowdown"
    );
}

#[test]
fn the_outposts_composed_ground_grows_where_its_cards_stood() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    let grass = Grass::new(&scene, &scenery);
    let cards: Vec<[f64; 2]> = mmorpg_presentation::world_dressing::placed(&scenery)
        .iter()
        .filter(|p| GRASS_CARDS.contains(&p.asset.as_str()))
        .map(|p| [p.position[0], p.position[2]].map(|v| f64::from(v) / 100.))
        .collect();
    let outpost: Vec<[f64; 2]> = mmorpg_presentation::world_dressing::placed(&scenery)
        .iter()
        .filter(|p| {
            p.id.starts_with("outpost-ground:cover:") && GRASS_CARDS.contains(&p.asset.as_str())
        })
        .map(|p| [p.position[0], p.position[2]].map(|v| f64::from(v) / 100.))
        .collect();
    assert!(outpost.len() > 200, "{} Outpost grass cards", outpost.len());
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for card in &outpost {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(card[axis]);
            hi[axis] = hi[axis].max(card[axis]);
        }
    }
    let nearest = |x: f64, z: f64| {
        cards
            .iter()
            .map(|c| (c[0] - x).hypot(c[1] - z))
            .fold(f64::MAX, f64::min)
    };
    let (mut beside, mut grown) = (0, 0);
    for index in 0..grass.tile_count() {
        let [x0, z0, x1, z1] = grass.tile_rect(index);
        if x1 < lo[0] || z1 < lo[1] || x0 > hi[0] || z0 > hi[1] {
            continue;
        }
        let Some(tile) = grass.tile(index) else {
            continue;
        };
        for (x, z, _, cover) in samples(&tile) {
            let inside = (lo[0] + 6.0..=hi[0] - 6.0).contains(&x)
                && (lo[1] + 6.0..=hi[1] - 6.0).contains(&z);
            if !inside {
                continue;
            }
            let near = nearest(x, z);
            let green = cover.iter().any(|&c| c > 0);
            // No turf of its own: away from every card the composed ground stays bare.
            assert!(
                near < 2.6 || !green,
                "grass at ({x}, {z}), {near:.1} m from any card"
            );
            if near < 0.5 {
                beside += 1;
                grown += usize::from(green);
            }
        }
    }
    assert!(
        beside > 100 && grown * 3 > beside * 2,
        "{grown} of {beside} samples beside a card grow"
    );
}

#[test]
fn nothing_grows_on_the_fields() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    let grass = Grass::new(&scene, &scenery);
    let fields = scenery.farmland();
    assert!(!fields.is_empty());
    let mut checked = 0;
    for field in fields.iter().take(4) {
        let centre =
            [field.min[0] + field.max[0], field.min[1] + field.max[1]].map(|v| f64::from(v) / 200.);
        let Some(tile) = tile_at(&grass, centre[0], centre[1]).and_then(|index| grass.tile(index))
        else {
            continue;
        };
        for (x, z, _, cover) in samples(&tile) {
            if field.distance([units(x), units(z)]) == 0 {
                checked += 1;
                assert_eq!(cover, [0; 4], "grass on a field at ({x}, {z})");
            }
        }
    }
    assert!(checked > 100, "only {checked} samples on fields");
}
