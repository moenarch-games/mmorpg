//! Scenery of a terrain zone that is not Greyhaven Vale (#2082): Isendale's. Its ground,
//! rivers, roads, forests and rock fields come from the zone's own land
//! (`mmorpg_greyhaven::land::Land`): the designed trunks and boulders are its props, the designed
//! roads its roads, its relief and biomes read its walls, rivers, roads and forests, and the
//! scatter is the terrain-zone part of Greyhaven's (background forest beyond the walls, ground
//! cover and the forests' undergrowth). None of Greyhaven's authored buildings, brook, lake or
//! Outpost appear; the zone's own built sites (#2118) stand on level ground, drawn by its
//! dressing.

use mmorpg_core::{StaticCollider, ZoneContent};
use mmorpg_greyhaven::land::{self, Land};
use mmorpg_greyhaven::site::Site;

use crate::{
    Blockers, DerivedGrids, Horizon, LandRef, Placer, Prop, PropKind, ROAD_HALF_WIDTH_UNITS, Rect,
    Relief, Road, RoadBounds, Scenery, Water, region_body_kind,
};

/// Isendale's scenery from its hosted content.
#[must_use]
pub fn isendale_scenery() -> Scenery {
    let content = mmorpg_greyhaven::isendale::content();
    terrain_zone_scenery(
        mmorpg_greyhaven::isendale::land(),
        mmorpg_greyhaven::isendale::sites(),
        &content,
    )
}

/// A built site's fire, drawn by its kit; its flames, light and smoke are a campfire prop's.
pub(crate) const FIRE: &str = "greyhaven-workings.kit.campfire";

/// The scenery of the terrain zone `content` runs on `land`, with the built `sites` its
/// dressing draws (`site_dressing`, #2118): the ground lies level under them and the scatter
/// keeps out.
#[must_use]
pub fn terrain_zone_scenery(land: &'static Land, sites: &[Site], content: &ZoneContent) -> Scenery {
    let definition = content.definition();
    let footprints: Vec<StaticCollider> = sites.iter().flat_map(Site::footprints).collect();
    let site_props = sites.iter().flat_map(|site| &site.props);
    let fires: Vec<StaticCollider> = site_props
        .filter(|prop| prop.asset == FIRE)
        .map(|prop| StaticCollider {
            id: prop.id,
            position: [prop.position[0], prop.position[1] + 15, prop.position[2]],
            half_extents: [60, 15, 60],
        })
        .collect();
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
        .chain(sites.iter().flat_map(|site| &site.paths).map(|path| Road {
            name: "footpath",
            points: path.0.clone(),
            half_width: path.1,
        }))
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
    let mut relief = Relief::new(
        land,
        structures
            .iter()
            .map(|(collider, kind)| (collider, *kind))
            .chain(footprints.iter().map(|built| (built, PropKind::Crate))),
        &roads,
        &water,
        plaza,
    );
    // The atlas's far terrain and sea beyond the zone's ground (#2102).
    relief.horizon = mmorpg_greyhaven::terrain_zone::TerrainZone::ALL
        .into_iter()
        .find(|zone| std::ptr::eq(zone.land(), land))
        .and_then(Horizon::of);
    let mut props: Vec<Prop> = structures
        .iter()
        .map(|(collider, kind)| Prop::of_collider(*kind, collider))
        .chain(
            fires
                .iter()
                .map(|fire| Prop::of_collider(PropKind::Campfire, fire)),
        )
        .collect();
    let mut scenery = Scenery {
        content_revision: content.revision(),
        props: Vec::new(),
        surfaces: content.surfaces().to_vec(),
        collision_surfaces: definition
            .static_meshes()
            .iter()
            // The sites' art draws over its generated collision, which is no surface.
            .filter(|mesh| {
                !land::ids::BOUNDARY_WALLS.contains(&mesh.id)
                    && !mmorpg_greyhaven::site::COLLIDERS.contains(&mesh.id)
            })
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
        houses: sites.iter().flat_map(|site| site.houses.clone()).collect(),
        built: footprints.iter().map(Rect::of_collider).collect(),
        land: Some(LandRef(land)),
        derived: DerivedGrids::default(),
    };
    let blockers = Blockers::new(
        structures
            .iter()
            .map(|(collider, _)| collider)
            .chain(&footprints),
    );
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

    /// Isendale's far ring is its atlas horizon (#2102): it reaches past the cameras' far plane
    /// from every wall, and beyond the zone's ground it is the atlas's terrain, the firth's sea
    /// bed under the sea level to the north and the Crown high to the south.
    #[test]
    fn isendales_far_ring_is_its_atlas_horizon() {
        mmorpg_greyhaven::install();
        let scenery = scenery_for_zone(mmorpg_greyhaven::isendale::ZONE);
        let horizon = scenery.horizon().expect("Isendale has a horizon");
        let far = scenery.far_bounds();
        let outline =
            mmorpg_greyhaven::land::Land::outline_bounds(mmorpg_greyhaven::isendale::land().region);
        let far_plane = FAR_PLANE_UNITS;
        for axis in 0..2 {
            assert!(far.min[axis] <= outline.min[axis] - far_plane, "{far:?}");
            assert!(far.max[axis] >= outline.max[axis] + far_plane, "{far:?}");
        }
        assert_eq!(scenery.far_step_units(), 4_000);
        assert!(
            scenery.surface_at(0, -260_000) < horizon.sea_level,
            "the firth"
        );
        assert_eq!(
            scenery.surface_at(0, -260_000),
            horizon.height_at(0, -260_000)
        );
        assert!(scenery.surface_at(-50_000, 280_000) > 20_000, "the Crown");
        // Greyhaven keeps its generic far ring.
        let greyhaven = crate::greyhaven_vale_scenery();
        assert!(greyhaven.horizon().is_none());
        assert_eq!(greyhaven.far_bounds(), crate::FAR_TERRAIN_BOUNDS);
    }

    /// The cameras' far plane (`mmorpg_client_model::camera::FAR_PLANE_METRES`, which this crate
    /// does not link), in units.
    const FAR_PLANE_UNITS: i32 = 140_000;
}
