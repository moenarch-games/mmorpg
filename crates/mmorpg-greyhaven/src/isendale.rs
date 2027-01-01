//! Isendale (#2081, #2082): a second start region, the taiga valley of atlas region `r006` in
//! Isenholt, run as zone [`ZONE`] under Greyhaven's one installed game (its items, starter kits
//! and waystone network are the game's, not a zone's).
//!
//! Its ground is a terrain zone's like Greyhaven's region beyond the Vale's heart, built by the
//! same code from its own files: `content/isendale/region.json` (outline, atlas terrain and the
//! atlas rivers and roads, `atlas.py zone-export isendale`), `design.json` and `terrain.json`
//! (`region_design.py --zone isendale`) and `areas.json` (`areas.py --zone isendale`), all in the
//! zone frame whose (0, 0) is atlas (-2060, -8500) m, its relief the atlas's scaled by the anchor's
//! `reliefScale` (#2096). Isen Tarn lies in the dale's basin with Tarn Beck running out of it, the
//! Isen falls as a torrent of short reaches through the south-eastern lobe and the Hagwater's head
//! runs in the west, all as water with their channels cut; the Isen Road and the Tarnwick Track
//! are graded in, the designed taiga stands as conifer trunks and the rock fields as boulders,
//! inside the boundary wall along the outline. Players start at [`TARNWICK`] and fight by the
//! fresh rules.
//!
//! What lives and stands there (#2118) is data too, bound by [`population`]: the village of
//! Tarnwick, the raiders' toll camp and the wilds' dens and finds (`sites/`, [`crate::site`]), the
//! creatures and people (`creatures/`, `spawns/`), the first hour's quests (`quests/`), vendors,
//! loot, the practice yard, the waystone and the finds (`discoveries.json`). `docs/ISENDALE.md`
//! lists them. Its quests travel in every other zone's logs ([`quests`]).

mod population;

use std::sync::{Arc, LazyLock};

use mmorpg_core::content_sources::{self as sources, File, Sources};
use mmorpg_core::{
    AreaId, Quest, STANDARD_GRAVITY, SpawnGrid, StaticCollider, Terrain, WaystoneSite, ZoneAreas,
    ZoneContent, ZoneDefinition, ZoneId,
};

use crate::greyhaven_vale::design::{self, Design, GradedRoads};
use crate::greyhaven_vale::region::{self, Region};
use crate::greyhaven_vale::{self, Road, outlines};
use crate::land::{self, Land, ids};
use crate::site::{self, Site};
use crate::terrain_refinement::{Refinement, Refinements};

pub(crate) use population::{
    creature_files, discoveries_file, loot_files, quest_files, site_files, spawn_files,
    vendor_files, waystones_file, yard_file,
};

/// The logical zone Isendale runs as.
pub const ZONE: ZoneId = ZoneId::new(2);
/// The fixed simulation seed, independent of the content revision.
pub const RNG_SEED: u64 = 0x4953_454e_4441_4c45;

mmorpg_core::content_file!(REGION_PATH, REGION = "isendale/region.json");
mmorpg_core::content_file!(DESIGN_PATH, DESIGN = "isendale/design.json");
mmorpg_core::content_file!(TERRAIN_PATH, TERRAIN = "isendale/terrain.json");
mmorpg_core::content_file!(AREAS_PATH, AREAS = "isendale/areas.json");

/// Tarnwick (#2096, working name): the start settlement's level bench on Isen Tarn's south-western
/// shore, feet XZ in units. The anchor's reference elevation is the bench's ground.
pub const TARNWICK: [i32; 2] = [-15_000, 33_000];
/// 32 slots a row, one metre apart, centred on [`TARNWICK`] inside its clearing.
pub const SPAWN_GRID: SpawnGrid = SpawnGrid {
    origin: [TARNWICK[0] - 1_550, TARNWICK[1] - 750],
    columns: 32,
    spacing: 100,
};

/// The village's named area, where every character starts: no discovery (#916).
const TARNWICK_AREA: AreaId = AreaId::new(2_001);
/// The graveyard west of the green, where Tarnwick's spirit healer stands, feet XZ in units.
const GRAVEYARD: [i32; 2] = [-21_300, 36_900];

/// The zone's 4 m ground grid: whole physics ground tiles of 106 cells round the outline.
pub mod terrain {
    pub const STEP: i32 = 400;
    pub const ORIGIN: [i32; 2] = [-169_600, -148_400];
    pub const COLUMNS: u16 = 8 * 106 + 1;
    pub const ROWS: u16 = 7 * 106 + 1;
}

/// A trunk's collider height, as Greyhaven's.
const TRUNK_HEIGHT: i32 = 500;
/// The ground's box reaches this far beyond the outline's bounds.
const WALL_THICKNESS: i32 = 200;
const GROUND_THICKNESS: i32 = 100;
/// Trunks and boulders keep this far from a clearing.
const CLEARING_MARGIN: i32 = 300;

/// Isendale's tuning files (#1591), each beside Greyhaven's of its kind.
pub(crate) fn region_file() -> File {
    region::file(REGION_PATH, REGION)
}

pub(crate) fn design_file() -> File {
    design::design_file(DESIGN_PATH, DESIGN)
}

pub(crate) fn terrain_file() -> File {
    design::terrain_file(TERRAIN_PATH, TERRAIN)
}

pub(crate) fn areas_file() -> File {
    outlines::file(AREAS_PATH, AREAS)
}

fn load_design(sources: Sources, region: &Region) -> Result<Design, String> {
    design::load(
        sources,
        (DESIGN_PATH, DESIGN),
        (TERRAIN_PATH, TERRAIN),
        region,
    )
}

fn load_areas(sources: Sources) -> Result<ZoneAreas, String> {
    outlines::load_from(sources, AREAS_PATH, AREAS)
        .and_then(|areas| ZoneAreas::new(areas).map_err(|error| format!("{AREAS_PATH}: {error}")))
}

/// Every error Isendale's loaders find in `sources`.
pub(crate) fn check(sources: Sources) -> Vec<String> {
    let mut errors = Vec::new();
    match region::load_from(sources, REGION_PATH, REGION) {
        Ok(region) => {
            if let Err(error) = load_design(sources, &region) {
                errors.push(error);
            }
        }
        Err(error) => errors.push(error),
    }
    // The population's own rules hold on any ground, so its check builds no terrain: a dev set is
    // checked before the zone's content is first read.
    let level = Terrain {
        origin: terrain::ORIGIN,
        step: terrain::STEP,
        columns: 2,
        rows: 2,
        heights: vec![0; 4],
        patches: Vec::new(),
    };
    let population = load_areas(sources).and_then(|areas| {
        let catalog = greyhaven_vale::items::load(sources)?;
        population::Population::load(sources, &areas, &catalog, &level).map(drop)
    });
    if let Err(error) = population {
        errors.push(error);
    }
    errors
}

/// Isendale's named areas.
#[must_use]
pub fn areas() -> &'static ZoneAreas {
    static AREAS_DATA: LazyLock<ZoneAreas> = LazyLock::new(|| {
        load_areas(sources::active()).expect("committed Isendale areas are valid")
    });
    &AREAS_DATA
}

/// The zone's waystones, for the game's one network.
pub(crate) fn waystone_sites() -> Vec<WaystoneSite> {
    population::waystones(sources::active()).expect("committed Isendale waystones are valid")
}

/// Isendale's quests: a character carries them through every zone (#145). Reads no terrain.
#[must_use]
pub fn quests() -> Vec<Quest> {
    static QUESTS: LazyLock<Vec<Quest>> = LazyLock::new(|| {
        population::quest_list(sources::active(), areas())
            .expect("committed Isendale quests are valid")
    });
    QUESTS.clone()
}

/// Tarnwick's practice yard and its dummies. Reads no terrain.
#[must_use]
pub fn practice_yard() -> mmorpg_core::training::Yard {
    static YARD: LazyLock<mmorpg_core::training::Yard> = LazyLock::new(|| {
        population::yard(sources::active()).expect("committed Isendale yard is valid")
    });
    *YARD
}

/// What Isendale's residents hold on their days, by name. Reads no terrain.
#[must_use]
pub fn chores() -> Vec<site::Chores> {
    PLANS.chores()
}

static PLANS: LazyLock<site::Plans> = LazyLock::new(|| {
    population::plans(sources::active()).expect("committed Isendale sites are valid")
});

static SITES: LazyLock<Vec<Site>> = LazyLock::new(|| {
    PLANS
        .placed(&TERRAIN_GRID)
        .expect("committed Isendale sites are valid")
});

/// The zone's built sites on its ground: Tarnwick, the toll camp and the wilds' dens and finds.
#[must_use]
pub fn sites() -> &'static [Site] {
    &SITES
}

static REGION_DATA: LazyLock<Region> = LazyLock::new(|| {
    region::load_from(sources::active(), REGION_PATH, REGION)
        .expect("committed Isendale region is valid")
});

static DESIGN_DATA: LazyLock<Design> = LazyLock::new(|| {
    load_design(sources::active(), &REGION_DATA).expect("committed Isendale design is valid")
});

static LAND: LazyLock<Land> = LazyLock::new(|| {
    let roads = DESIGN_DATA
        .roads
        .iter()
        .map(|road| Road {
            name: road.name.as_str(),
            points: road.points.as_slice(),
        })
        .collect();
    Land::new(
        &REGION_DATA,
        &DESIGN_DATA,
        roads,
        land::no_core,
        Land::outline_bounds(&REGION_DATA),
    )
});

/// Isendale's land: its region, design and roads.
#[must_use]
pub fn land() -> &'static Land {
    &LAND
}

/// The design's roads graded over its carved ground.
static GRADED_ROADS: LazyLock<GradedRoads> =
    LazyLock::new(|| GradedRoads::new(&DESIGN_DATA, |x, z| DESIGN_DATA.carved(x, z)));

/// The ground at a grid sample `(x, z)`: the macro terrain with the rivers' channels cut and the
/// roads graded in, as Greyhaven's designed region beyond its heart, within the terrain's height
/// range (the far peaks south of the walls reach past it; the splines may overshoot there).
fn ground(x: i32, z: i32) -> i32 {
    let ground = GRADED_ROADS
        .grade(&DESIGN_DATA, x, z, DESIGN_DATA.carved(x, z), 1_024)
        .clamp(
            -mmorpg_core::MAX_TERRAIN_HEIGHT_UNITS,
            mmorpg_core::MAX_TERRAIN_HEIGHT_UNITS,
        );
    // Spawn slots stand on y = 0: the anchor's reference elevation is Tarnwick's ground, and the
    // spawn pad lies level there, meeting the land again across its apron.
    let [min, max] = SPAWN_PAD;
    let distance = i64::from(
        (min[0] - x)
            .max(x - max[0])
            .max((min[1] - z).max(z - max[1]))
            .max(0),
    );
    let weight = 1_024 - greyhaven_vale::smooth_q10(distance, 0, SPAWN_PAD_APRON_UNITS);
    ground - i32::try_from(i64::from(ground) * weight / 1_024).unwrap_or(0)
}

/// The level ground under [`SPAWN_GRID`]'s 32 × 16 slots, 8 m beyond them all round: past the
/// 4 m cells round the slots, so every slot's ground reads exactly level.
const SPAWN_PAD: [[i32; 2]; 2] = [
    [SPAWN_GRID.origin[0] - 800, SPAWN_GRID.origin[1] - 800],
    [
        SPAWN_GRID.origin[0] + 31 * SPAWN_GRID.spacing + 800,
        SPAWN_GRID.origin[1] + 15 * SPAWN_GRID.spacing + 800,
    ],
];
/// The spawn pad returns to the land across this much (10 m).
const SPAWN_PAD_APRON_UNITS: i64 = 1_000;

/// Whether `(x, z)` lies on the spawn pad ([`SPAWN_PAD`]), or within `margin` units of it.
#[must_use]
pub const fn on_spawn_pad(x: i32, z: i32, margin: i32) -> bool {
    let [min, max] = SPAWN_PAD;
    x >= min[0] - margin && x <= max[0] + margin && z >= min[1] - margin && z <= max[1] + margin
}

/// Isendale's directory under `content/`, as a candidate's `candidate.json` names its zone.
pub const ZONE_DIRECTORY: &str = "isendale";

/// An adopted refinement's file under `content/isendale/terrain-refinements/`.
macro_rules! refinement_file {
    ($file:literal) => {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/isendale/terrain-refinements/",
            $file
        )
    };
}

/// Isendale's adopted refinements (#2088), in the order they are applied, over its zone grid.
pub static REFINEMENTS: Refinements = Refinements {
    zone: ZONE_DIRECTORY,
    grid: [terrain::COLUMNS, terrain::ROWS],
    // Isendale's first ground (#2088) was rolled back with the landform's new design (#2096),
    // and its second (#2096) with Isen Tarn's irregular shore (#2102); neither was baked over
    // the design that replaced it.
    adopted: &[
        // Isendale's ground with Isen Tarn's irregular shore (#2102, Atlas 5.1.i2102-6), with
        // isendale-ground-2's settings (#2096, Atlas 5.1.i2096-4): worldgen erosion over the whole
        // zone, the Isen's, the Hagwater's and Tarn Beck's reaches and the tarn's shore carved,
        // fine ground along the beck and the Isen and round the tarn and Tarnwick's bench;
        // adopted on the agent's review.
        Refinement {
            name: "isendale-ground-3",
            offsets: include_bytes!(refinement_file!("isendale-ground-3.bin")),
            record: include_str!(refinement_file!("isendale-ground-3.json")),
            world: None,
        },
    ],
};

/// The zone's 4 m ground before any adopted refinement: the ground refinements are baked from
/// and the reference to roll back to. No rule or client stands on it.
static UNREFINED: LazyLock<Terrain> = LazyLock::new(|| {
    let (columns, rows) = (i32::from(terrain::COLUMNS), i32::from(terrain::ROWS));
    let heights = (0..rows)
        .flat_map(|row| {
            (0..columns).map(move |column| {
                ground(
                    terrain::ORIGIN[0] + column * terrain::STEP,
                    terrain::ORIGIN[1] + row * terrain::STEP,
                )
            })
        })
        .collect();
    Terrain {
        origin: terrain::ORIGIN,
        step: terrain::STEP,
        columns: terrain::COLUMNS,
        rows: terrain::ROWS,
        heights,
        patches: Vec::new(),
    }
});

/// The zone's 4 m terrain: the designed ground with the adopted refinements, and in a candidate
/// build for Isendale the candidate under review.
static TERRAIN_GRID: LazyLock<Terrain> = LazyLock::new(|| {
    let mut ground = UNREFINED.clone();
    REFINEMENTS.apply(&mut ground);
    ground
});

/// The zone's 4 m terrain grid.
#[must_use]
pub fn terrain_grid() -> Terrain {
    TERRAIN_GRID.clone()
}

/// The zone's 4 m terrain grid before any adopted refinement ([`UNREFINED`]).
#[must_use]
pub fn unrefined_terrain() -> Terrain {
    UNREFINED.clone()
}

/// The zone's terrain grid with the adopted refinements up to the refinement `name`: before it
/// (the ground it was baked over), or through it; `None` for a name that is not adopted.
#[must_use]
pub fn terrain_at_refinement(name: &str, through: bool) -> Option<Terrain> {
    let at = REFINEMENTS.position(name)?;
    let mut ground = unrefined_terrain();
    REFINEMENTS.apply_up_to(&mut ground, at + usize::from(through));
    Some(ground)
}

/// Whether `(x, z)` lies in a clearing of the design, or within `margin` units of one.
fn in_clearing(x: i32, z: i32, margin: i32) -> bool {
    DESIGN_DATA.clearings.iter().any(|[min, max]| {
        x >= min[0] - margin && x <= max[0] + margin && z >= min[1] - margin && z <= max[1] + margin
    })
}

/// The ground's box, the forests' trunks and the rock fields' boulders.
fn colliders() -> Vec<StaticCollider> {
    let land = land();
    let min = land.playable.min.map(|value| value - WALL_THICKNESS);
    let max = land.playable.max.map(|value| value + WALL_THICKNESS);
    let mut colliders = vec![StaticCollider {
        id: ids::GROUND,
        position: [
            (min[0] + max[0]) / 2,
            -GROUND_THICKNESS / 2,
            (min[1] + max[1]) / 2,
        ],
        half_extents: [
            (max[0] - min[0]) / 2,
            GROUND_THICKNESS / 2,
            (max[1] - min[1]) / 2,
        ],
    }];
    let trunk = |id: u32, x: i32, z: i32, half: i32| {
        let base = land::footing_on(&TERRAIN_GRID, [x - half, z - half], [x + half, z + half]);
        StaticCollider {
            id,
            position: [x, base + TRUNK_HEIGHT / 2, z],
            half_extents: [half, TRUNK_HEIGHT / 2, half],
        }
    };
    let trunks = land.forest_trunks(|x, z| in_clearing(x, z, CLEARING_MARGIN), trunk, |_| true);
    let footprints: Vec<_> = trunks
        .iter()
        .map(|trunk| {
            let [x, _, z] = trunk.position;
            let [hx, _, hz] = trunk.half_extents;
            ([x - hx, z - hz], [x + hx, z + hz])
        })
        .collect();
    let boulders = land.rock_field_boulders(&TERRAIN_GRID, footprints.into_iter(), |x, z| {
        in_clearing(x, z, CLEARING_MARGIN)
    });
    // The sites' clearings fell what stands in them once every trunk and boulder has its ID, so
    // a new site renumbers none of the others and the dressing over them keeps.
    colliders.extend(trunks.into_iter().chain(boulders).filter(|collider| {
        let [x, _, z] = collider.position;
        !PLANS.clearings().any(|(at, radius)| {
            let reach = i64::from(radius + collider.half_extents[0]);
            mmorpg_core::reach::xz_distance(at, [x, z]) < reach
        })
    }));
    colliders
}

/// The hosted collision content: the ground, the trunks and boulders, the 4 m terrain, the
/// boundary wall along the outline and everything the sites build.
///
/// # Errors
///
/// When the committed content is invalid.
pub fn definition() -> Result<ZoneDefinition, mmorpg_core::ZoneError> {
    let mut meshes = land().boundary_walls(&TERRAIN_GRID, ids::BOUNDARY_WALLS);
    meshes.extend(sites().iter().flat_map(Site::meshes));
    ZoneDefinition::with_spawn_grid(STANDARD_GRAVITY, SPAWN_GRID, colliders())?
        .with_terrain(terrain_grid())?
        .with_static_meshes(meshes)
}

fn build() -> Result<Arc<ZoneContent>, mmorpg_core::ZoneError> {
    greyhaven_vale::install();
    let population = population::Population::load(
        sources::active(),
        areas(),
        greyhaven_vale::items::committed(),
        &TERRAIN_GRID,
    )
    .map_err(mmorpg_core::ZoneError::new)?;
    let content = population
        .bind(definition()?, areas().clone(), GRAVEYARD, TARNWICK_AREA)?
        // Travellers keep Greyhaven's quests in their logs here (#145).
        .with_carried_quests(greyhaven_vale::quests::quests())
        .with_waters(DESIGN_DATA.water_volumes())?
        // Players move by the tuning file's feel (#1763).
        .with_movement_feel(mmorpg_core::movement_feel().walk)
        // Players fight by the tuning file's queue window and forgiveness (#1764).
        .with_combat_rules(mmorpg_core::combat_feel().rules)?;
    Ok(Arc::new(content))
}

static CONTENT: LazyLock<Arc<ZoneContent>> =
    LazyLock::new(|| build().expect("built-in Isendale content is valid"));

/// The complete hosted content, validated once and shared.
#[must_use]
pub fn content() -> Arc<ZoneContent> {
    greyhaven_vale::install();
    Arc::clone(&CONTENT)
}

static AREA_DATA: LazyLock<ZoneAreas> =
    LazyLock::new(|| load_areas(sources::active()).expect("committed Isendale areas are valid"));

/// The zone's named areas, read without building its content: the character picker names where a
/// character stands before any zone is built (#2117).
#[must_use]
pub fn areas() -> &'static ZoneAreas {
    &AREA_DATA
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_files_load() {
        assert!(check(sources::active()).is_empty());
        let land = land();
        assert_eq!(land.design.rivers.len(), 3);
        assert!(land.roads().iter().any(|road| road.name == "Isen Road"));
        assert!(land.inside_walls(TARNWICK[0], TARNWICK[1]));
    }

    /// The zone's water lookups by position read a bucketed index (#2096); over a grid of
    /// points in Greyhaven and in Isendale they answer as the linear scan of every volume did:
    /// the same first volume over the point, the same volume containing it and the same water
    /// mode at every height, air pockets included.
    #[test]
    fn water_index_matches_the_linear_lookup_in_both_zones() {
        use mmorpg_core::WaterMode;
        for content in [crate::greyhaven_vale::content(), content()] {
            let waters = content.waters();
            let mut bounds = [i32::MAX, i32::MIN, i32::MAX, i32::MIN];
            for water in waters {
                let points: Vec<[i32; 2]> = water
                    .channel
                    .as_ref()
                    .map_or_else(|| vec![water.centre], |channel| channel.points.clone());
                for [x, z] in points {
                    bounds = [
                        bounds[0].min(x - 5_000),
                        bounds[1].max(x + 5_000),
                        bounds[2].min(z - 5_000),
                        bounds[3].max(z + 5_000),
                    ];
                }
                bounds[0] = bounds[0].min(water.centre[0] - water.radii[0] - 5_000);
                bounds[1] = bounds[1].max(water.centre[0] + water.radii[0] + 5_000);
                bounds[2] = bounds[2].min(water.centre[1] - water.radii[1] - 5_000);
                bounds[3] = bounds[3].max(water.centre[1] + water.radii[1] + 5_000);
            }
            let (mut points, mut wet) = (0_usize, 0_usize);
            // Every 7.03 m, off the buckets' 32 m lines.
            for z in (bounds[2]..=bounds[3]).step_by(703) {
                for x in (bounds[0]..=bounds[1]).step_by(703) {
                    let [(indexed, _), (linear, _)] = content.waters_over_counted(x, z);
                    assert_eq!(
                        indexed.first().map(|water| &water.name),
                        linear.first().map(|water| &water.name),
                        "first volume over ({x}, {z})"
                    );
                    let containing = |list: &[mmorpg_core::WaterVolume]| {
                        list.iter()
                            .find(|water| water.contains(x, z))
                            .map(|water| water.name.clone())
                    };
                    let found = containing(indexed);
                    assert_eq!(found, containing(waters), "volume at ({x}, {z})");
                    if let Some(name) = found {
                        wet += 1;
                        let surface = waters
                            .iter()
                            .find(|water| water.name == name)
                            .map_or(0, |water| water.surface);
                        for depth in [-50, 50, 200, 400, 900] {
                            let feet = [x, surface - depth, z];
                            assert_eq!(
                                WaterMode::of_body(indexed, feet, 180),
                                WaterMode::of_body(waters, feet, 180),
                                "mode at ({x}, {z}) {depth} deep"
                            );
                        }
                    }
                    points += 1;
                }
            }
            eprintln!("{} volumes: {points} points, {wet} in water", waters.len());
            assert!(wet > 0, "the grid meets the water");
        }
    }

    /// The Isen and Tarn Beck fall as torrents of short reaches (#2096): no step between
    /// neighbouring reaches is higher than 1.5 m.
    #[test]
    fn steep_rivers_fall_in_short_steps() {
        for river in &land().design.rivers {
            let steps: Vec<i32> = river
                .reaches
                .windows(2)
                .map(|pair| pair[0].surface - pair[1].surface)
                .collect();
            let highest = steps.iter().copied().max().unwrap_or(0);
            eprintln!(
                "{}: {} reaches, highest step {highest} units",
                river.name,
                river.reaches.len()
            );
            assert!(highest <= 150, "{}: a step of {highest} units", river.name);
        }
    }

    /// The adopted refinement (#2096) changes the ground but leaves every spawn slot at y = 0.
    #[test]
    fn the_refined_ground_keeps_the_spawn_pad_level() {
        let (refined, base) = (terrain_grid(), unrefined_terrain());
        assert_ne!(refined.heights, base.heights, "a refinement is adopted");
        for slot in 0..32 * 16 {
            let x = SPAWN_GRID.origin[0] + (slot % 32) * SPAWN_GRID.spacing;
            let z = SPAWN_GRID.origin[1] + (slot / 32) * SPAWN_GRID.spacing;
            assert_eq!(refined.height_at(x, z), 0, "slot {slot} at ({x}, {z})");
        }
    }

    /// Every resident walks its whole day, home through its house's door and back, and its
    /// errands, clear of every wall, prop and trunk (#2118); nobody else stands in the way.
    #[test]
    fn residents_walk_their_days_clear_of_everything_built() {
        let content = content();
        let definition = content.definition();
        let ground = definition.terrain().expect("a terrain");
        let meshes: std::collections::BTreeMap<_, _> = definition
            .static_meshes()
            .iter()
            .map(|mesh| (mesh.id, mesh))
            .collect();
        let mut problems = Vec::new();
        for routine in content.routines() {
            let npc = content.npc(routine.npc).expect("a routine's NPC");
            let walks = std::iter::once(&routine.path)
                .chain(routine.errands.iter().map(|errand| &errand.path));
            for walk in walks {
                let points: Vec<[i32; 2]> = std::iter::once(npc.position)
                    .chain(walk.iter().copied())
                    .collect();
                for leg in points.windows(2) {
                    let steps = (mmorpg_core::reach::xz_distance(leg[0], leg[1]) / 20).max(1);
                    for step in 0..=steps {
                        let along = |axis: usize| {
                            let span = i64::from(leg[1][axis] - leg[0][axis]);
                            leg[0][axis] + i32::try_from(span * step / steps).unwrap_or(0)
                        };
                        let [x, z] = [along(0), along(1)];
                        let feet = ground.height_at(x, z) + 45;
                        // A slim body from above the thresholds to its head.
                        let (min, max) = ([x - 25, feet, z - 25], [x + 25, feet + 135, z + 25]);
                        let blocking = definition.colliders().iter().find(|collider| {
                            let near = (0..3).all(|axis| {
                                let (at, half) =
                                    (collider.position[axis], collider.half_extents[axis]);
                                at - half < max[axis] && at + half > min[axis]
                            });
                            // A mesh's box spans its openings: a doorway is judged by its faces.
                            collider.id != ids::GROUND
                                && near
                                && meshes.get(&collider.id).is_none_or(|mesh| {
                                    mesh.triangles.iter().any(|triangle| {
                                        let points = triangle.map(|at| mesh.vertices[at as usize]);
                                        (0..3).all(|axis| {
                                            let along = points
                                                .map(|point| point[axis] + mesh.position[axis]);
                                            along.iter().any(|at| *at < max[axis])
                                                && along.iter().any(|at| *at > min[axis])
                                        })
                                    })
                                })
                        });
                        if let Some(collider) = blocking {
                            problems.push(format!(
                                "{} at [{x}, {z}] walks through {} at {:?}",
                                npc.name, collider.id, collider.position
                            ));
                            break;
                        }
                    }
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The finds stand where the world draws them (#2118): a vein's art at every vein, a cache's
    /// box within its reach.
    #[test]
    fn every_find_is_drawn_where_it_is_taken() {
        let content = content();
        let props: Vec<_> = sites().iter().flat_map(|site| &site.props).collect();
        // In the same order: clients pair the drawn veins with the wire's by it.
        let drawn: Vec<_> = props
            .iter()
            .filter(|prop| prop.asset == "gatherables.kit.ore-vein")
            .map(|prop| [prop.position[0], prop.position[2]])
            .collect();
        let veins: Vec<_> = content.gather_nodes().iter().map(|node| node.at).collect();
        assert_eq!(drawn, veins);
        for cache in content.caches() {
            assert!(
                props.iter().any(|prop| {
                    let at = [prop.position[0], prop.position[2]];
                    (prop.asset.contains("chest") || prop.asset.contains("crates"))
                        && mmorpg_core::reach::xz_distance(at, [cache.at[0], cache.at[2]])
                            <= i64::from(cache.reach)
                }),
                "{} opens at nothing drawn",
                cache.name
            );
        }
    }

    /// The first hour is one chain from the reeve to Skarde (#2118), and Greyhaven's logs carry
    /// it as Isendale's carry Greyhaven's.
    #[test]
    fn the_first_hour_is_carried_through_every_zone() {
        let quests = content().quests().to_vec();
        assert_eq!(quests, quests_by_id());
        assert_eq!(
            quests
                .iter()
                .filter(|quest| quest.prerequisite.is_none())
                .count(),
            1
        );
        let greyhaven = crate::greyhaven_vale::quests::quests();
        assert!(
            quests
                .iter()
                .all(|quest| greyhaven.iter().all(|other| other.id != quest.id)),
            "quest IDs are one game's"
        );
        assert_eq!(crate::every_quest().len(), quests.len() + greyhaven.len());
    }

    fn quests_by_id() -> Vec<Quest> {
        let mut quests = quests();
        quests.sort_by_key(|quest| quest.id);
        quests
    }

    /// A new character's record is made in zone 2, at Tarnwick, and the character stands there
    /// on the ground, by the fresh fighting rules (#2082).
    #[test]
    fn a_new_character_stands_on_the_ground_at_tarnwick_by_the_fresh_rules() {
        use mmorpg_core::{
            CharacterId, CharacterRecord, ClassChoice, PLAYER_HALF_EXTENTS_UNITS, PlayerClass, Sex,
            ZoneSimulation,
        };
        let content = content();
        assert!(
            content.fight_rules().is_some(),
            "Isendale binds the fresh fight rules"
        );
        let choice = ClassChoice {
            class: PlayerClass::Warden,
            sex: Sex::Female,
        };
        let id = CharacterId::new("isendale-first").expect("a valid id");
        let record = CharacterRecord::fresh(ZONE, Arc::clone(&content), choice, id.clone())
            .expect("a fresh Isendale record");
        assert_eq!(record.location.zone_id, ZONE);
        let mut zone = ZoneSimulation::with_content(ZONE, Arc::clone(&content)).expect("a zone");
        zone.admit_character(1, &record)
            .expect("the record enters its zone");
        for _ in 0..90 {
            zone.advance_tick().expect("a tick");
        }
        let settled = zone.capture_character(1, id).expect("a record");
        let [x, y, z] = settled.location.position;
        assert!(
            (x - TARNWICK[0]).abs() <= 2_000 && (z - TARNWICK[1]).abs() <= 1_000,
            "starts at Tarnwick: ({x}, {z})"
        );
        let feet = y - PLAYER_HALF_EXTENTS_UNITS[1];
        let ground = TERRAIN_GRID.height_at(x, z);
        assert!(
            (feet - ground).abs() <= 20,
            "stands on the ground: feet {feet}, ground {ground}"
        );
    }
}
