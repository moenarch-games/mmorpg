//! Scenery of a terrain zone that is not Greyhaven Vale (#2082): Isendale's. Its ground,
//! rivers, roads, forests and rock fields come from the zone's own land
//! (`mmorpg_greyhaven::land::Land`): the designed trunks and boulders are its props, the designed
//! roads its roads, its relief and biomes read its walls, rivers, roads and forests, and the
//! scatter is the terrain-zone part of Greyhaven's (background forest beyond the walls, ground
//! cover and the forests' undergrowth). None of Greyhaven's authored kits, brook, lake or
//! Outpost appear.

use mmorpg_core::{StaticCollider, ZoneContent};
use mmorpg_greyhaven::land::{self, Land};

use crate::{
    Blockers, DerivedGrids, LandRef, Placer, Prop, PropKind, ROAD_HALF_WIDTH_UNITS, Rect, Relief,
    Road, RoadBounds, Scenery, Water, region_body_kind,
};

/// Isendale's scenery from its hosted content.
#[must_use]
pub fn isendale_scenery() -> Scenery {
    let content = mmorpg_greyhaven::isendale::content();
    terrain_zone_scenery(mmorpg_greyhaven::isendale::land(), &content)
}

/// The scenery of the terrain zone `content` runs on `land`.
#[must_use]
pub fn terrain_zone_scenery(land: &'static Land, content: &ZoneContent) -> Scenery {
    let definition = content.definition();
    let structures: Vec<(StaticCollider, PropKind)> = definition
        .colliders()
        .iter()
        .filter_map(|collider| {
            land.region_body(collider)
                .map(|body| (collider.clone(), region_body_kind(collider, body)))
        })
        .collect();
    let roads: Vec<Road> = land
        .roads()
        .iter()
        .map(|road| Road {
            name: road.name,
            points: road.points.to_vec(),
            half_width: ROAD_HALF_WIDTH_UNITS,
        })
        .collect();
    let water: Vec<Water> = land
        .design
        .lakes
        .iter()
        .map(|lake| Water {
            name: lake.name.as_str(),
            centre: lake.centre,
            radii: lake.radii,
            surface: lake.surface,
        })
        .collect();
    // The spawn slots' rectangle, kept flat and clear like Greyhaven's plaza.
    let grid = definition.spawn_grid();
    let slots = i32::try_from(mmorpg_core::MAX_PLAYERS_PER_ZONE).unwrap_or(0);
    let columns = i32::from(grid.columns);
    let plaza = Rect {
        min: grid.origin,
        max: [
            grid.origin[0] + (columns - 1) * grid.spacing,
            grid.origin[1] + (slots / columns.max(1) - 1) * grid.spacing,
        ],
    };
    let relief = Relief::new(
        land,
        structures.iter().map(|(collider, kind)| (collider, *kind)),
        &roads,
        &water,
        plaza,
    );
    let mut props: Vec<Prop> = structures
        .iter()
        .map(|(collider, kind)| Prop::of_collider(*kind, collider))
        .collect();
    let mut scenery = Scenery {
        content_revision: content.revision(),
        props: Vec::new(),
        surfaces: content.surfaces().to_vec(),
        collision_surfaces: definition
            .static_meshes()
            .iter()
            .filter(|mesh| !land::ids::BOUNDARY_WALLS.contains(&mesh.id))
            .cloned()
            .collect(),
        roads,
        water,
        terrain_holes: Vec::new(),
        farmland: Vec::new(),
        relief: Some(relief),
        ground: definition.terrain().cloned(),
        climbing: content.climbing().clone(),
        rocks: content.rocks().to_vec(),
        authored_outpost_relief: false,
        greyhaven: false,
        land: Some(LandRef(land)),
        derived: DerivedGrids::default(),
    };
    let blockers = Blockers::new(structures.iter().map(|(collider, _)| collider));
    let mut placer = Placer {
        scenery: &scenery,
        blockers: &blockers,
        props: &mut props,
        roads: RoadBounds::new(&scenery.roads),
        plaza,
    };
    placer.terrain_zone_decorations();
    scenery.props = props;
    scenery
}

#[cfg(test)]
mod tests {
    use crate::{PropKind, TreeVariant, scenery_for_zone};

    /// Zone 2 draws Isendale's own land: its ground, its roads, its conifer forests and no
    /// Greyhaven kits (#2082).
    #[test]
    fn isendale_draws_its_own_land() {
        mmorpg_greyhaven::install();
        let scenery = scenery_for_zone(mmorpg_greyhaven::isendale::ZONE);
        assert!(!scenery.greyhaven());
        let land = scenery.terrain_land().expect("a terrain zone");
        assert!(std::ptr::eq(land, mmorpg_greyhaven::isendale::land()));
        assert!(scenery.roads.iter().any(|road| road.name == "Isen Road"));
        let [x, z] = mmorpg_greyhaven::isendale::TARNWICK;
        assert_eq!(
            scenery.ground_at(x, z),
            0,
            "Tarnwick's spawn pad lies at y = 0"
        );
        let pines = scenery
            .props
            .iter()
            .filter(|prop| {
                prop.collider.is_some() && prop.kind == PropKind::Tree(TreeVariant::Pine)
            })
            .count();
        assert!(pines > 1_000, "{pines} pine trunks");
    }
}
