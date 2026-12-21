//! Greyhaven Vale scenery: deterministic, derived from core colliders, never
//! intersecting physical content it does not visualise, and flat wherever
//! units walk on structures, roads, the plaza or water.
use std::collections::BTreeMap;
use strum::VariantArray;

use mmorpg_core::{Area, MAX_PLAYERS_PER_ZONE, StaticCollider};
use mmorpg_greyhaven::greyhaven_vale::{self, PLAYABLE_BOUNDS, SPAWN_GRID, SPAWN_PLAZA, ids};
use mmorpg_greyhaven::greyhaven_vale_definition;
use mmorpg_scenery::{
    Biome, FAR_PEAK_UNITS, FAR_TERRAIN_BOUNDS, LAKE_BED_COLOR, PLAZA_COLOR, PropKind, ROAD_COLOR,
    Rect, SNOW_COLOR, SNOW_LINE_UNITS, Scenery, TERRAIN_BOUNDS, WALKABLE_RELIEF_UNITS,
    greyhaven_vale_scenery, visual_kind,
};

/// The golden [`Scenery::stable_hash`]: any change to placement, roads, water or
/// relief must update it deliberately (`MMORPG_UPDATE_FIXTURES=1`, or
/// `scripts/rerecord.sh`). It leaves out the content revision, which is checked
/// exactly on its own.
const STABLE_HASH: &str = "fixtures/scenery/greyhaven-stable-hash.txt";

// Authored mesh bounds are broad-phase metadata, not solid boxes. Their actual
// surfaces and client dressing are covered by authored collision/presentation tests.
fn is_authored_mesh(id: u32) -> bool {
    static IDS: std::sync::OnceLock<std::collections::BTreeSet<u32>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        greyhaven_vale_definition()
            .static_meshes()
            .iter()
            .map(|mesh| mesh.id)
            .collect()
    })
    .contains(&id)
}

/// The vale's colliders as scenery sees structures: the walk-in inn's and Elden's house's walls and furniture
/// (#158) stand for one building, anchored by its footprint.
fn vale_colliders() -> &'static [StaticCollider] {
    static COLLIDERS: std::sync::OnceLock<Vec<StaticCollider>> = std::sync::OnceLock::new();
    COLLIDERS.get_or_init(inn_aware_colliders)
}

fn inn_aware_colliders() -> Vec<StaticCollider> {
    // The structures that collide as they are drawn (#683) stand at their placements.
    let mut colliders: Vec<_> = greyhaven_vale::placements(greyhaven_vale_definition().colliders())
        .iter()
        .filter(|collider| {
            !ids::INN_PARTS.contains(&collider.id)
                && !ids::MARSHAL_HOUSE_PARTS.contains(&collider.id)
        })
        .cloned()
        .collect();
    // Elden's house (#158) likewise.
    colliders.push(mmorpg_scenery::marshal_house_anchor());
    colliders.push(StaticCollider {
        id: ids::INN,
        position: [
            greyhaven_vale::inn::ORIGIN[0],
            greyhaven_vale::inn::FOOTPRINT_HALF_EXTENTS[1],
            greyhaven_vale::inn::ORIGIN[2],
        ],
        half_extents: greyhaven_vale::inn::FOOTPRINT_HALF_EXTENTS,
    });
    colliders
}

fn is_terrain(collider: &StaticCollider) -> bool {
    collider.id == ids::GROUND || ids::BOUNDARY_WALLS.contains(&collider.id)
}

/// The market square's collision proxies (#577): drawn by its kit at
/// shared world dressing, not as scenery props.
fn is_market(collider: &StaticCollider) -> bool {
    ids::MARKET.contains(&collider.id)
}

/// The Lakeshore dock's deck (#577), which reaches out over the shallows.
fn is_dock(collider: &StaticCollider) -> bool {
    greyhaven_vale::dressing::piece(collider.id)
        .is_some_and(|piece| piece.kind == greyhaven_vale::dressing::Kind::Dock)
}

fn footprint(collider: &StaticCollider) -> Rect {
    Rect::around(
        [collider.position[0], collider.position[2]],
        [collider.half_extents[0], collider.half_extents[2]],
    )
}

/// Outside the boundary walls along the region's outline (#810).
fn beyond_walls(x: i32, z: i32) -> bool {
    !greyhaven_vale::inside_walls(x, z)
}

/// The hosted scenery, in one go or stepped (`SceneryBuild`, as the browser's page builds it,
/// #855), is the layout composed over the hosted definition and validated on its own.
#[test]
fn stepped_and_hosted_scenery_match_the_plain_composition() {
    mmorpg_greyhaven::install();
    let plain = mmorpg_scenery::layout::compose(
        greyhaven_vale::layout::SOURCE,
        &greyhaven_vale_definition(),
    )
    .expect("committed scenery layout is valid");
    let mut build = mmorpg_scenery::SceneryBuild::default();
    let zone = mmorpg_core::ZoneId::new(1);
    let stepped = std::iter::repeat_with(|| build.advance(zone))
        .take(3)
        .flatten()
        .next()
        .expect("three steps build Greyhaven's scenery");
    assert_eq!(stepped, plain);
    assert_eq!(greyhaven_vale_scenery(), plain);
}

#[test]
fn scenery_is_deterministic_with_a_stable_hash() {
    mmorpg_greyhaven::install();
    let first = greyhaven_vale_scenery();
    let second = greyhaven_vale_scenery();
    assert_eq!(first, second);
    assert_eq!(first.content_revision, greyhaven_vale::content().revision());
    let hash = first.stable_hash();
    assert_eq!(hash, second.stable_hash());
    let actual = format!("{hash:016x}\n");
    let recorded = mmorpg_core::golden::golden(
        mmorpg_core::golden::workspace_root().join(STABLE_HASH),
        &actual,
    );
    assert_eq!(
        actual, recorded,
        "scenery changed; rerun with MMORPG_UPDATE_FIXTURES=1 to record it"
    );
}

#[test]
fn authored_grass_retains_stable_ids_and_clears_the_selected_approach() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let clearing = Rect {
        min: [-2_800, 800],
        max: [-1_800, 1_600],
    };
    let placements: Vec<_> = mmorpg_scenery::outpost_grass_placements().collect();
    assert_eq!(placements.len(), 55);
    let mut ids: Vec<_> = placements.iter().map(|(id, _)| *id).collect();
    let ordered = ids.clone();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(
        ids, ordered,
        "saved IDs remain unique and in accepted order"
    );
    let market: Vec<_> = vale_colliders()
        .iter()
        .filter(|collider| is_market(collider))
        .map(footprint)
        .collect();
    for (_, mut prop) in placements {
        prop.position[1] = scenery.ground_at(prop.position[0], prop.position[2]);
        // One saved tuft stood under a market stall, which now collides (#577).
        let under_market = market.iter().any(|area| prop.footprint().intersects(*area))
            || scenery
                .props
                .iter()
                .filter(|solid| {
                    solid.collider.is_some_and(|id| {
                        (103..=106).contains(&id) || (60_000..65_000).contains(&id)
                    }) || matches!(solid.kind, PropKind::Lamp | PropKind::Signpost)
                })
                .any(|solid| prop.footprint().intersects(solid.footprint()));
        assert_eq!(
            scenery.props.contains(&prop),
            !under_market && !greyhaven_vale::brook::wet_ground(prop.position[0], prop.position[2]),
            "{prop:?}"
        );
        assert!(prop.collider.is_none());
        assert!(!prop.footprint().intersects(clearing));
    }
}

#[test]
fn every_structure_collider_has_exactly_one_visual_and_vice_versa() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let mut visuals: BTreeMap<u32, Vec<PropKind>> = BTreeMap::new();
    for prop in &scenery.props {
        if let Some(id) = prop.collider {
            visuals.entry(id).or_default().push(prop.kind);
        }
    }
    let colliders: BTreeMap<_, _> = vale_colliders()
        .iter()
        .map(|collider| (collider.id, collider))
        .collect();
    let ramps: Vec<u32> = greyhaven_vale::ramps()
        .iter()
        .map(|ramp| ramp.body)
        .collect();
    for collider in vale_colliders() {
        let kinds = visuals.get(&collider.id);
        if ramps.contains(&collider.id) {
            // A ramp (#59) collides as its drawn wedge (#683): its placement is drawn as a ramp.
            assert!(visual_kind(collider).is_none());
            assert_eq!(
                kinds.map(Vec::as_slice),
                Some(&[PropKind::Ramp][..]),
                "ramp {}",
                collider.id
            );
        } else if is_market(collider) {
            assert!(visual_kind(collider).is_none());
            assert!(
                kinds.is_none(),
                "market collider {} has a prop",
                collider.id
            );
        } else if is_terrain(collider)
            || (is_authored_mesh(collider.id) && visual_kind(collider).is_none())
            || (greyhaven_vale::brook::BRIDGE..=greyhaven_vale::brook::SINK_ROCK)
                .contains(&collider.id)
            // A footbridge (#828) and a walk-in cottage's walls and furniture (#843) are drawn by
            // their dressing.
            || greyhaven_vale::crossings::is_crossing(collider.id)
            || greyhaven_vale::cottages::is_cottage(collider.id)
            || greyhaven_vale::village_props::is_village_prop(collider.id)
        {
            assert!(visual_kind(collider).is_none());
            assert!(
                kinds.is_none(),
                "terrain collider {} has a prop",
                collider.id
            );
        } else {
            assert_eq!(
                kinds.map(Vec::as_slice),
                Some(
                    &[visual_kind(collider)
                        .unwrap_or_else(|| panic!("missing visual owner for {}", collider.id))][..]
                ),
                "collider {}",
                collider.id
            );
        }
    }
    for (id, kinds) in &visuals {
        assert!(colliders.contains_key(id), "prop for missing collider {id}");
        assert_eq!(kinds.len(), 1);
    }
    for prop in scenery.props.iter().filter(|prop| prop.collider.is_some()) {
        let collider = colliders[&prop.collider.unwrap()];
        assert_eq!(prop.footprint(), footprint(collider));
        if mmorpg_scenery::is_dressing(collider.id) {
            // Solid dressing (#577) turns by quarter turns inside its box, feet on its bottom
            // (the dock's deck floats above its feet).
            assert_eq!(prop.yaw % 16_384, 0);
            if prop.kind != PropKind::Dock {
                assert_eq!(prop.half_extents[1], collider.half_extents[1]);
                assert_eq!(
                    prop.position[1],
                    collider.position[1] - collider.half_extents[1]
                );
            }
        } else if prop.kind != PropKind::Ramp {
            // A ramp's box is given before the yaw it rises along; its footprint is its box.
            assert_eq!(prop.half_extents, collider.half_extents);
            assert_eq!(prop.yaw, 0);
        }
    }
}

#[test]
fn no_prop_intersects_a_collider_it_does_not_visualise() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let structures: Vec<_> = vale_colliders()
        .iter()
        .filter(|collider| !is_terrain(collider) && !is_authored_mesh(collider.id))
        .collect();
    for prop in &scenery.props {
        if prop.collider.is_none() {
            // Decorations stand on the physical ground (#159) before relief.
            assert_eq!(
                prop.position[1],
                scenery.ground_at(prop.position[0], prop.position[2]),
                "feet rest on the ground before relief: {prop:?}"
            );
        }
        if prop
            .collider
            .is_some_and(|id| is_authored_mesh(id) || scenery.rock(id).is_some())
        {
            continue;
        }
        let area = prop.footprint();
        for collider in &structures {
            // The cave's roof slab rests on its walls.
            let cave = |id: u32| {
                id == ids::CAVE_ROOF || id == ids::CAVE_THRESHOLD || ids::CAVE_WALLS.contains(&id)
            };
            // The Sunken Shrine's roof slabs cover its walls and altar, and its arch's lintel
            // rests on its pillars (#274).
            let sunken = |id: u32| {
                ids::SHRINE_RUINS.contains(&id)
                    || ids::SHRINE_CAVE_WALLS.contains(&id)
                    || ids::SHRINE_CAVE_ROOF.contains(&id)
            };
            let roofed = (cave(collider.id) && prop.collider.is_some_and(cave))
                || (sunken(collider.id) && prop.collider.is_some_and(sunken));
            let vertically_separate = prop.position[1]
                >= collider.position[1] + collider.half_extents[1]
                || prop.position[1] + 2 * prop.half_extents[1]
                    <= collider.position[1] - collider.half_extents[1];
            // The walk-in inn's clutter (#891) furnishes it.
            let furnishing =
                prop.collider == Some(ids::INN) && ids::SETTLEMENT_PROPS.contains(&collider.id);
            if prop.collider != Some(collider.id) && !roofed && !vertically_separate && !furnishing
            {
                assert!(
                    !area.intersects(footprint(collider)),
                    "{prop:?} intersects {collider:?}, rock={:?}",
                    scenery.rock(collider.id)
                );
            }
        }
    }
}

#[test]
fn walkable_water_has_no_colliders() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    // Stillwater Lake, then the wetlands' lake and pools (#426) beyond the Vale, then the
    // region's designed lakes (#816).
    let [lake, rest @ ..] = &scenery.water[..] else {
        panic!("the vale has a lake");
    };
    let (wetlands, designed) = rest.split_at(greyhaven_vale::marsh::WATERS.len());
    assert_eq!(designed.len(), greyhaven_vale::design::data().lakes.len());
    for water in wetlands {
        assert_eq!(
            greyhaven_vale::area_at(water.centre[0], water.centre[1]).map(Area::id),
            Some(greyhaven_vale::marsh::MARSH_LAKE_WETLANDS)
        );
    }
    assert!(lake.contains(-8_700, -5_300));
    assert_eq!(
        greyhaven_vale::area_at(lake.centre[0], lake.centre[1]).map(Area::id),
        Some(greyhaven_vale::vale::STILLWATER_LAKE)
    );
    // The Sunken Shrine (#274) lies on the deep lake's floor, not in its walkable shallows.
    let sunken = |id: u32| {
        ids::SHRINE_RUINS.contains(&id)
            || ids::SHRINE_CAVE_WALLS.contains(&id)
            || ids::SHRINE_CAVE_ROOF.contains(&id)
    };
    for collider in vale_colliders()
        .iter()
        .filter(|c| !is_terrain(c) && !sunken(c.id) && !is_dock(c) && !is_authored_mesh(c.id))
    {
        // The nearest footprint point to the centre is the clamped centre.
        let rect = footprint(collider);
        let nearest = [
            lake.centre[0].clamp(rect.min[0], rect.max[0]),
            lake.centre[1].clamp(rect.min[1], rect.max[1]),
        ];
        assert!(
            !lake.contains(nearest[0], nearest[1]),
            "collider {}",
            collider.id
        );
    }
}

#[test]
fn relief_is_flat_under_structures_roads_plaza_spawns_and_water() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let flat = |x: i32, z: i32| scenery.height_at(x, z) == 0;
    // Solid dressing and the market square (#577) stand on the drawn surface, like the
    // scatter they replaced; units beside them are drawn raised by the same relief.
    for collider in vale_colliders().iter().filter(|c| {
        !is_terrain(c)
            && !is_market(c)
            && !mmorpg_scenery::is_dressing(c.id)
            && !is_authored_mesh(c.id)
    }) {
        let rect = footprint(collider);
        let xs = [rect.min[0], (rect.min[0] + rect.max[0]) / 2, rect.max[0]];
        let zs = [rect.min[1], (rect.min[1] + rect.max[1]) / 2, rect.max[1]];
        for x in xs {
            for z in zs {
                assert!(flat(x, z), "collider {} at ({x}, {z})", collider.id);
            }
        }
    }
    // Added cosmetic tracks follow relief; core routes retain their flat aprons.
    for road in scenery.roads.iter().filter(|road| {
        greyhaven_vale::roads()
            .iter()
            .any(|core| core.name == road.name)
    }) {
        for segment in road.points.windows(2) {
            let [a, b] = [segment[0], segment[1]];
            let steps = (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) / 50;
            for step in 0..=steps {
                let x = a[0] + (b[0] - a[0]) * step / steps.max(1);
                let z = a[1] + (b[1] - a[1]) * step / steps.max(1);
                for offset in [-100, 0, 100] {
                    assert!(
                        flat(x + offset, z) && flat(x, z + offset),
                        "{} at ({x}, {z})",
                        road.name
                    );
                }
            }
        }
    }
    for x in (SPAWN_PLAZA.min[0]..=SPAWN_PLAZA.max[0]).step_by(100) {
        for z in (SPAWN_PLAZA.min[1]..=SPAWN_PLAZA.max[1]).step_by(100) {
            assert!(flat(x, z), "plaza ({x}, {z})");
        }
    }
    for slot in 0..MAX_PLAYERS_PER_ZONE {
        let feet = SPAWN_GRID.feet(u16::try_from(slot).unwrap()).unwrap();
        assert!(flat(feet[0], feet[2]));
    }
    // The drawn lake bed lies under the water. Greyhaven ground 4 (#1598) raises the shore just
    // past the water's edge above the surface, inside the lake volume's ellipse; there the drawn
    // ground adds no relief over the zone's own.
    let lake = scenery.water[0];
    let terrain = greyhaven_vale::terrain();
    for x in (lake.centre[0] - lake.radii[0]..=lake.centre[0] + lake.radii[0]).step_by(100) {
        for z in (lake.centre[1] - lake.radii[1]..=lake.centre[1] + lake.radii[1]).step_by(100) {
            if lake.contains(x, z) {
                assert!(
                    scenery.surface_at(x, z) <= lake.surface.max(terrain.height_at(x, z)),
                    "lake bed ({x}, {z})"
                );
            }
        }
    }
}

#[test]
fn relief_is_gentle_inside_and_mountains_rise_beyond_the_walls() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let mut rolling = 0;
    for x in (PLAYABLE_BOUNDS.min[0]..=PLAYABLE_BOUNDS.max[0]).step_by(800) {
        for z in (PLAYABLE_BOUNDS.min[1]..=PLAYABLE_BOUNDS.max[1]).step_by(800) {
            if beyond_walls(x, z) {
                continue;
            }
            let height = scenery.height_at(x, z);
            assert!(
                height.abs() <= WALKABLE_RELIEF_UNITS,
                "({x}, {z}) = {height}"
            );
            rolling += usize::from(height != 0);
        }
    }
    assert!(rolling > 5_000, "the meadows are not flat: {rolling}");
    // Beyond the walls the region's own terrain rises into the mountains (#810).
    let grid = scenery.terrain_grid(2_000);
    let peak = (0..grid.rows)
        .flat_map(|row| (0..grid.columns).map(move |column| (column, row)))
        .filter_map(|(column, row)| grid.vertex(column, row))
        .filter(|(vertex, _)| beyond_walls(vertex[0], vertex[2]))
        .map(|(vertex, _)| vertex[1])
        .max()
        .unwrap();
    assert!(peak >= 25_000, "mountains peak at {peak}");
}

#[test]
fn terrain_grid_samples_relief_and_biomes() {
    mmorpg_greyhaven::install();
    let scenery: Scenery = greyhaven_vale_scenery();
    let grid = scenery.terrain_grid(200);
    assert_eq!(grid.step, 200);
    assert_eq!((grid.columns, grid.rows), (1901, 1381));
    assert_eq!(grid.origin, TERRAIN_BOUNDS.min);
    assert_eq!(grid.heights.len(), 1901 * 1381);
    assert_eq!(grid.colors.len(), 1901 * 1381);
    for (column, row) in [(0, 0), (100, 100), (37, 158), (200, 200)] {
        let (vertex, _) = grid.vertex(column, row).unwrap();
        assert_eq!(vertex[1], scenery.surface_at(vertex[0], vertex[2]));
    }
    assert!(grid.vertex(1901, 0).is_none());
    let color = |x: i32, z: i32| {
        let column = usize::try_from((x - TERRAIN_BOUNDS.min[0]) / 200).unwrap();
        let row = usize::try_from((z - TERRAIN_BOUNDS.min[1]) / 200).unwrap();
        grid.vertex(column, row).unwrap().1
    };
    // Road dirt, the plaza, the lake bed, meadows, then rock and snow on the peaks.
    assert_eq!(color(0, -3_000), ROAD_COLOR);
    assert_eq!(color(0, 8_000), ROAD_COLOR);
    assert_eq!(color(-400, 1_600), PLAZA_COLOR);
    assert_eq!(color(-8_800, -5_400), LAKE_BED_COLOR);
    for meadow in [
        // On the basin's floor in front of the rim's rock band (#1195), which now covers the old
        // meadow under the south-western cliff.
        color(1_600, 7_000),
        color(9_000, -1_000),
        color(-7_000, 3_000),
    ] {
        assert!(![ROAD_COLOR, PLAZA_COLOR, LAKE_BED_COLOR, SNOW_COLOR].contains(&meadow));
        assert!(
            meadow[1] > meadow[0] && meadow[1] > meadow[2],
            "green: {meadow:?}"
        );
    }
    // The mountains beyond the region's walls (#810) and the distant ranges carry snow.
    let highest = (0..grid.heights.len())
        .max_by_key(|&index| grid.heights[index])
        .unwrap();
    assert_eq!(grid.biomes[highest], Biome::Snow);
    let far = scenery.far_terrain_grid(2_000);
    let highest = (0..far.heights.len())
        .max_by_key(|&index| far.heights[index])
        .unwrap();
    assert_eq!(far.colors[highest], SNOW_COLOR);
}

#[test]
fn terrain_biomes_name_every_vertex_colour() {
    mmorpg_greyhaven::install();
    let ids: Vec<u8> = Biome::VARIANTS.iter().map(|biome| biome.id()).collect();
    assert_eq!(
        ids,
        (0..13).collect::<Vec<u8>>(),
        "ids follow declaration order"
    );
    let mut names: Vec<_> = Biome::VARIANTS.iter().map(|biome| biome.name()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Biome::VARIANTS.len(), "names are unique");

    let scenery = greyhaven_vale_scenery();
    let grid = scenery.terrain_grid(200);
    assert_eq!(grid.biomes.len(), grid.heights.len());
    let at = |x: i32, z: i32| {
        let column = usize::try_from((x - TERRAIN_BOUNDS.min[0]) / 200).unwrap();
        let row = usize::try_from((z - TERRAIN_BOUNDS.min[1]) / 200).unwrap();
        let index = row * grid.columns + column;
        (grid.biomes[index], grid.colors[index])
    };
    for (point, biome) in [
        ([0, -3_000], Biome::Road),
        ([-400, 1_600], Biome::Plaza),
        ([-8_800, -5_400], Biome::LakeBed),
        ([-7_000, 3_000], Biome::Woods),
        ([9_000, -1_000], Biome::Meadow),
        ([7_000, 7_000], Biome::Farmland),
        ([2_000, -10_000], Biome::Hollow),
    ] {
        assert_eq!(at(point[0], point[1]).0, biome, "{point:?}");
    }
    // Uniform biomes use their base colour; tinted ones stay within the
    // ±8 tint (value noise / 128) of it.
    for (biome, color) in grid.biomes.iter().zip(&grid.colors) {
        let base = biome.base_color();
        if matches!(
            biome,
            Biome::Road | Biome::Plaza | Biome::LakeBed | Biome::Snow
        ) {
            assert_eq!(*color, base, "{biome:?}");
        } else {
            let offsets: Vec<i32> = (0..3)
                .map(|channel| i32::from(color[channel]) - i32::from(base[channel]))
                .collect();
            assert!(offsets.iter().all(|offset| offset.abs() <= 8), "{biome:?}");
        }
    }
    let far = scenery.far_terrain_grid(2_000);
    // Beyond the walls biomes follow the drawn surface's height (#810).
    let surface = |grid: &mmorpg_scenery::TerrainGrid| grid.heights.clone();
    let (near_relief, far_relief) = (surface(&grid), surface(&far));
    let beyond: Vec<_> = grid
        .biomes
        .iter()
        .zip(&near_relief)
        .chain(far.biomes.iter().zip(&far_relief))
        .filter(|(biome, _)| {
            matches!(
                biome,
                Biome::Foothills | Biome::Highland | Biome::Rock | Biome::Snow
            )
        })
        .collect();
    for band in [Biome::Foothills, Biome::Highland, Biome::Rock, Biome::Snow] {
        assert!(beyond.iter().any(|(biome, _)| **biome == band), "{band:?}");
    }
    assert!(
        beyond
            .iter()
            .all(|(biome, height)| (**biome == Biome::Snow) == (**height >= SNOW_LINE_UNITS))
    );
}

#[test]
fn prop_counts_stay_within_their_budgets() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let mut counts: BTreeMap<PropKind, usize> = BTreeMap::new();
    let mut background_trees = 0;
    for prop in &scenery.props {
        *counts.entry(prop.kind).or_default() += 1;
        let [x, _, z] = prop.position;
        assert!(
            (TERRAIN_BOUNDS.min[0]..=TERRAIN_BOUNDS.max[0]).contains(&x)
                && (TERRAIN_BOUNDS.min[1]..=TERRAIN_BOUNDS.max[1]).contains(&z)
        );
        if matches!(prop.kind, PropKind::Tree(_)) && prop.collider.is_none() {
            background_trees += 1;
            assert!(
                [(0, 0), (-400, 0), (400, 0), (0, -400), (0, 400)]
                    .iter()
                    .all(|(dx, dz)| beyond_walls(x + dx, z + dz)),
                "background trees stay outside"
            );
        } else {
            assert!(
                greyhaven_vale::inside_walls(x, z),
                "{:?} at ({x}, {z})",
                prop.kind
            );
        }
    }
    // The structures, and the ramps that collide as their drawn wedges (#683).
    let structures = vale_colliders()
        .iter()
        .filter(|collider| visual_kind(collider).is_some())
        .count()
        + greyhaven_vale::ramps().len();
    let derived = scenery
        .props
        .iter()
        .filter(|prop| prop.collider.is_some())
        .count();
    assert_eq!(derived, structures);
    let count = |kind| counts.get(&kind).copied().unwrap_or(0);
    // The region beyond the original valley gathers its own grass, flowers and scrub from the
    // land itself (#816).
    assert!(
        (2_200..=3_200).contains(&count(PropKind::GrassTuft)),
        "{counts:?}"
    );
    assert!((2_600..=3_400).contains(&count(PropKind::Flowers)));
    // The region's designed forests add their undergrowth (#816).
    assert!(
        (14_000..=16_500).contains(&count(PropKind::Bush)),
        "{counts:?}"
    );
    // Stillwater Lake's shore, then every marsh water's (#426).
    assert!((300..=400).contains(&count(PropKind::Reeds)), "{counts:?}");
    // The mountains' wooded slopes beyond the region's wall (#816).
    assert!(
        (1_500..=1_800).contains(&background_trees),
        "{background_trees}"
    );
    // Millbrook's 13 rows, then 14 in each of the farmland's eleven fields.
    assert_eq!(count(PropKind::CropRow), 13 + 11 * 14 - 5);
    assert_eq!(count(PropKind::Lamp), 4);
    assert_eq!(count(PropKind::Signpost), 3);
    // The settlements (#818) bring their own barrels, carts, towers and houses.
    assert_eq!(count(PropKind::Barrel), 8);
    assert_eq!(count(PropKind::Cart), 5);
    assert_eq!(count(PropKind::Dock), 1);
    // The Eastwater watchtower and the Southmeadow ruins join the keep and houses (#159), and
    // the farmland's tower and hamlet houses join them (#424), and the highlands' stronghold
    // and lookout towers (#425), and the wetlands' drowned watchtower and ruined cottage (#426).
    assert_eq!(count(PropKind::Keep), 12);
    // The sixteen walk-in cottages (#843, #847) are the Outpost kit's, not house props.
    assert_eq!(count(PropKind::House), 11);
    // The highlands and wetlands add about a tenth each; #644 adds the extended woodland
    // and hideout. The region's designed forests, rock fields and undergrowth (#816) bring the
    // content to 36,780 scenery props.
    assert!(scenery.props.len() <= 38_000, "{}", scenery.props.len());
}

#[test]
fn prop_kind_names_are_unique_and_cover_every_placed_kind() {
    mmorpg_greyhaven::install();
    let mut names: Vec<_> = PropKind::all().iter().map(|kind| kind.name()).collect();
    assert!(names.iter().all(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
    }));
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), PropKind::all().len(), "names are unique");
    let scenery = greyhaven_vale_scenery();
    for prop in &scenery.props {
        assert!(PropKind::all().contains(&prop.kind), "{:?}", prop.kind);
    }
}

#[test]
fn the_far_ring_continues_the_same_relief_into_distant_ranges() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let far = scenery.far_terrain_grid(2_000);
    assert_eq!((far.columns, far.rows), (231, 179));
    assert_eq!(far.origin, FAR_TERRAIN_BOUNDS.min);
    let near = scenery.terrain_grid(2_000);
    let offset =
        usize::try_from((TERRAIN_BOUNDS.min[0] - FAR_TERRAIN_BOUNDS.min[0]) / 2_000).unwrap();
    let mut peak = i32::MIN;
    for row in 0..far.rows {
        for column in 0..far.columns {
            let (vertex, color) = far.vertex(column, row).unwrap();
            assert_eq!(vertex[1], scenery.surface_at(vertex[0], vertex[2]));
            assert!(
                (-WALKABLE_RELIEF_UNITS..=FAR_PEAK_UNITS)
                    .contains(&scenery.height_at(vertex[0], vertex[2]))
            );
            if let (Some(inner_column), Some(inner_row)) =
                (column.checked_sub(offset), row.checked_sub(offset))
                && let Some(inner) = near.vertex(inner_column, inner_row)
            {
                assert_eq!(
                    (vertex, color),
                    inner,
                    "the far ring samples the same relief"
                );
            }
            peak = peak.max(vertex[1]);
        }
    }
    assert!(
        peak > 8_000,
        "distant ranges tower over the near mountains: {peak}"
    );
    // No cliff at the terrain grid's edge: the ranges start from nothing.
    for z in (TERRAIN_BOUNDS.min[1]..=TERRAIN_BOUNDS.max[1]).step_by(500) {
        let edge = scenery.height_at(TERRAIN_BOUNDS.max[0], z);
        let beyond = scenery.height_at(TERRAIN_BOUNDS.max[0] + 100, z);
        assert!((beyond - edge).abs() <= 200, "z {z}: {edge} -> {beyond}");
    }
}

/// The Outpost kit's buildings collide as they are drawn (#683): every module the world dressing
/// places for a closed house, the smithy, a walk-in cottage or a farmhouse stands exactly where
/// its composition puts it in the frame the zone places the composition's generated collision
/// at, turned with it.
#[test]
fn outpost_kit_buildings_are_drawn_where_they_collide() {
    use greyhaven_vale::{cottages, kit_buildings};
    let definition = greyhaven_vale_definition();
    let mut frames = BTreeMap::new();
    for mesh in definition.static_meshes() {
        if kit_buildings::is_closed(mesh.id) {
            let frame = kit_buildings::Frame {
                origin: mesh.position,
                quarters: kit_buildings::closed_quarters(mesh.id, mesh.position[2]),
            };
            frames.insert(mesh.id, (kit_buildings::closed_template(mesh.id), frame));
        }
    }
    for cottage in cottages::cottages() {
        frames.insert(cottage.house, (cottage.plan.template(), cottage.frame()));
    }
    let compositions: serde_json::Value = serde_json::from_str(include_str!(
        "../../../content/greyhaven/authoring/outpost-buildings.json"
    ))
    .unwrap();
    let mut checked = 0;
    for file in [
        include_str!("../../../content/greyhaven/dressing/outpost.json"),
        include_str!("../../../content/greyhaven/dressing/settlements.json"),
    ] {
        let dressing: serde_json::Value = serde_json::from_str(file).unwrap();
        for placement in dressing["placements"].as_array().unwrap() {
            if !placement["asset"]
                .as_str()
                .unwrap()
                .starts_with("outpost.kit.")
            {
                continue;
            }
            let house = u32::try_from(placement["fallbackCollider"].as_u64().unwrap()).unwrap();
            let (template, frame) = frames
                .get(&house)
                .unwrap_or_else(|| panic!("{placement}: no kit building {house} collides"));
            let id = placement["id"].as_str().unwrap();
            let module = compositions["templates"][*template]
                .as_array()
                .unwrap()
                .iter()
                .find(|module| id.ends_with(&format!("-{}", module["id"].as_str().unwrap())))
                .unwrap_or_else(|| panic!("{id}: not in the {template} composition"));
            let local: Vec<i32> = module["position"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| i32::try_from(value.as_i64().unwrap()).unwrap())
                .collect();
            let turned = frame.turn([local[0], local[1], local[2]]);
            let expected: [i32; 3] = std::array::from_fn(|axis| frame.origin[axis] + turned[axis]);
            // Where the adopted terrain refinements move the house (#1598: Greyhaven ground 4
            // moves houses 104–106 off the brook's new course), both clients draw it moved.
            let by = greyhaven_vale::world_changes::moved(house)
                .or_else(|| greyhaven_vale::world_changes::moved_dressing(id))
                .unwrap_or([0; 3]);
            let position: Vec<i64> = placement["position"]
                .as_array()
                .unwrap()
                .iter()
                .zip(by)
                .map(|(value, by)| value.as_i64().unwrap() + i64::from(by))
                .collect();
            assert_eq!(
                position,
                expected.map(i64::from).to_vec(),
                "{id} is drawn away from its collision"
            );
            let quarters = (module["quarters"].as_u64().unwrap() + u64::from(frame.quarters)) % 4;
            assert_eq!(
                placement["yaw"].as_u64().unwrap(),
                quarters * 16_384,
                "{id}"
            );
            checked += 1;
        }
    }
    // Seven closed buildings, sixteen cottages and six farmhouses.
    assert_eq!(checked, 6 * 29 + 28 + 16 * 28 + 6 * 31);
}
