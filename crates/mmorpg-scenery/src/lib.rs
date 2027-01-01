#![forbid(unsafe_code)]
//! Presentation-only scenery for shared zone content: props, roads, water,
//! terrain relief and a coloured terrain grid.
//!
//! # Why a separate crate
//!
//! Hosts must not depend on presentation data. `mmorpg-core` owns physical
//! truth (colliders, spawn plaza, road corridors, named areas) and every host
//! links it; this crate derives visuals *from* that content for clients only.
//! It depends on `mmorpg-core`, never the other way round, and neither
//! `mmorpg-game-server` nor anything it depends on links it
//! (`mmorpg-game-server/tests/dependency_boundary.rs`). It has two independent
//! consumers: the native client and, through WASM, the browser (#21).
//!
//! # Presentation-only relief
//!
//! The original valley's walkable ground is physically flat at y = 0; the outer valley's
//! hills (#159) are physical too, a core-authored terrain the zone's physics walks
//! units on ([`Scenery::ground_at`]). [`Scenery::height_at`] adds, on top of that ground, at
//! most ±0.6 m of relief inside the playable square, flattened to exactly 0
//! under and around structures, roads, the spawn plaza and water, and rises to
//! mountains of up to 40 m beyond the boundary walls. Beyond the terrain grid
//! (72 m past the walls) the same function keeps rising into distant ranges of up to
//! 140 m, which clients draw as a coarse far ring. Clients render a unit at
//! its physics position plus the relief height at its XZ; the offset never
//! feeds back into gameplay.
//! The Outpost uses a saved authored heightfield; surrounding relief retains
//! the original analytic function. Both clients sample the same scenery owner.
//!
//! Everything uses integer arithmetic, fixed seeds and saved inputs, so every
//! platform builds identical scenery ([`Scenery::stable_hash`]).

mod geometry;
pub mod grid_cache;
mod horizon;
pub mod layout;
mod outpost_grass;
mod outpost_relief;
pub mod paint;
mod redbrand_depths;
mod sandbox;
mod seam_test;
mod site_dressing;
mod terrain_zone;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};

use strum::{IntoEnumIterator, VariantArray};

pub use geometry::Rect;
use geometry::{Ellipse, Rng, polyline_distance, splitmix64, value_noise};
pub use horizon::Horizon;
use mmorpg_core::rng::{FNV1A, fnv1a};
use mmorpg_core::{StaticCollider, XzBounds, trig};
use mmorpg_greyhaven::greyhaven_vale::cottages::Cottage;
use mmorpg_greyhaven::greyhaven_vale::{self, SPAWN_PLAZA, dressing, ids};
use mmorpg_greyhaven::land::Land;
pub use outpost_grass::outpost_grass_placements;
pub use redbrand_depths::redbrand_depths_scenery;
pub use sandbox::sandbox_scenery;
pub use seam_test::seam_test_scenery;
pub use site_dressing::site_dressing_json;
pub use terrain_zone::{isendale_scenery, terrain_zone_scenery};

/// The rectangle the terrain grid covers: the region round its outline (#810), 20 to 80 m
/// beyond the playable rectangle and inside the zone's terrain grid, so every grid step
/// divides it.
pub const TERRAIN_BOUNDS: XzBounds = XzBounds {
    min: [-190_000, -140_000],
    max: [190_000, 136_000],
};
/// The rectangle the far terrain ring covers: 400 m beyond the terrain grid on every side.
pub const FAR_TERRAIN_BOUNDS: XzBounds = XzBounds {
    min: [-230_000, -180_000],
    max: [230_000, 176_000],
};
/// Largest relief magnitude inside the playable square (0.6 m).
pub const WALKABLE_RELIEF_UNITS: i32 = 60;
/// Beyond the boundary walls the surface is snow from this height (450 m above the Vale) …
pub const SNOW_LINE_UNITS: i32 = 45_000;
/// … bare rock from this one (250 m) …
const ROCK_LINE_UNITS: i32 = 25_000;
/// … and highland grass from this one (100 m), which also marks high ground inside them.
const HIGHLAND_LINE_UNITS: i32 = 10_000;
/// Highest relief of the distant ranges beyond the terrain grid (140 m).
pub const FAR_PEAK_UNITS: i32 = 14_000;
/// The distant ranges rise from nothing at the terrain grid's edge to full
/// height over this distance (120 m).
const FAR_RISE_UNITS: i64 = 12_000;
/// Beyond a zone's own ground its drawn surface becomes its atlas horizon's over this distance
/// (200 m, #2102).
const HORIZON_BLEND_UNITS: i64 = 20_000;
/// The far ring's sample spacing for a zone with an atlas horizon: the atlas's 40 m cells.
const HORIZON_STEP_UNITS: i32 = 4_000;
/// Half the side of the original 240 m valley, whose scatter predates the outer
/// valley (#159).
const ORIGINAL_HALF_EXTENT_UNITS: i32 = 12_000;
/// Seed of the region's ground cover beyond the original valley (#159, #816).
const SEED_OUTER_PROPS: u64 = 0x4f55_5445_5256_414c;
/// Seed of the wetlands' scatter (#426).
const SEED_MARSH_PROPS: u64 = 0x4d41_5253_5052_4f50;

/// Visual half width of every road (3 m wide); core keeps 2 m clear.
pub const ROAD_HALF_WIDTH_UNITS: i32 = 150;

#[derive(
    Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray,
)]
pub enum TreeVariant {
    #[default]
    Oak,
    Pine,
    Birch,
}

#[derive(
    Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray,
)]
pub enum RockSize {
    #[default]
    Small,
    Medium,
    Large,
}

/// What a prop looks like. Clients choose a model (or a blockout) per kind.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::EnumIter)]
pub enum PropKind {
    Keep,
    Inn,
    House,
    Smithy,
    Barn,
    Farmhouse,
    Windmill,
    Well,
    PalisadeSegment,
    GatePost,
    Waystone,
    Gravestone,
    Tree(TreeVariant),
    Bush,
    Rock(RockSize),
    Cliff,
    GrassTuft,
    Flowers,
    Reeds,
    Fence,
    Tent,
    Campfire,
    Crate,
    Barrel,
    Cart,
    Signpost,
    Lamp,
    MineEntrance,
    CropRow,
    Dock,
    /// A cave's roof slab (#159), cut away while the viewer stands under it.
    CaveRoof,
    /// A ramp's wedge (#59): its box at yaw 0 rises toward +Z.
    Ramp,
    /// A loading dock (#59): a stone block with a plank deck, fitted to its collider.
    LoadingDock,
    /// A Sunken Shrine collider (#431): drawn by asset-tooling's shrine kit where the world
    /// dressing places it, never procedurally.
    ShrineKit,
    /// A ladder (#490): two rails and rungs up its collider, against a tower.
    Ladder,
    /// A climbable rope (#621): a column from the face it hangs down out to the rope's axis
    /// (`mmorpg_greyhaven::greyhaven_vale::Rope`).
    Rope,
    /// Graybox level geometry (#552), each fitted exactly to its collider box with a lighter
    /// walkable top: a wall, parapet or solid column;
    GrayboxWall,
    /// a tower;
    GrayboxTower,
    /// a floor slab or bridge one walks on;
    GrayboxWalkway,
    /// a ramp's wedge, its box at yaw 0 rising toward +Z.
    GrayboxRamp,
}

impl PropKind {
    /// Whether this is graybox level geometry, drawn at its exact collider box (feet at the
    /// box's bottom, no terrain relief).
    #[must_use]
    pub const fn graybox(self) -> bool {
        matches!(
            self,
            Self::GrayboxWall | Self::GrayboxTower | Self::GrayboxWalkway | Self::GrayboxRamp
        )
    }
}

impl PropKind {
    /// Every kind with its variants flattened, in declaration order.
    #[must_use]
    pub fn all() -> &'static [Self] {
        static ALL: LazyLock<Vec<PropKind>> = LazyLock::new(|| {
            PropKind::iter()
                .flat_map(|kind| match kind {
                    PropKind::Tree(_) => TreeVariant::VARIANTS
                        .iter()
                        .map(|&v| PropKind::Tree(v))
                        .collect(),
                    PropKind::Rock(_) => RockSize::VARIANTS
                        .iter()
                        .map(|&s| PropKind::Rock(s))
                        .collect(),
                    kind => vec![kind],
                })
                .collect()
        });
        &ALL
    }

    /// Whether both clients' minimaps draw this kind as a building footprint (#1280): the
    /// buildings, walls, fences, tents, the mine entrance, waystones and cliffs.
    #[must_use]
    pub const fn on_minimap(self) -> bool {
        matches!(
            self,
            Self::Keep
                | Self::Inn
                | Self::House
                | Self::Smithy
                | Self::Barn
                | Self::Farmhouse
                | Self::Windmill
                | Self::Well
                | Self::PalisadeSegment
                | Self::GatePost
                | Self::MineEntrance
                | Self::Waystone
                | Self::Fence
                | Self::Tent
                | Self::Cliff
        )
    }

    /// Stable kebab-case name with the variant, independent of `Debug`
    /// output; clients key their models by it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Inn => "inn",
            Self::House => "house",
            Self::Smithy => "smithy",
            Self::Barn => "barn",
            Self::Farmhouse => "farmhouse",
            Self::Windmill => "windmill",
            Self::Well => "well",
            Self::PalisadeSegment => "palisade",
            Self::GatePost => "gate-post",
            Self::Waystone => "waystone",
            Self::Gravestone => "gravestone",
            Self::Tree(TreeVariant::Oak) => "tree-oak",
            Self::Tree(TreeVariant::Pine) => "tree-pine",
            Self::Tree(TreeVariant::Birch) => "tree-birch",
            Self::Bush => "bush",
            Self::Rock(RockSize::Small) => "rock-small",
            Self::Rock(RockSize::Medium) => "rock-medium",
            Self::Rock(RockSize::Large) => "rock-large",
            Self::Cliff => "cliff",
            Self::GrassTuft => "grass-tuft",
            Self::Flowers => "flowers",
            Self::Reeds => "reeds",
            Self::Fence => "fence",
            Self::Tent => "tent",
            Self::Campfire => "campfire",
            Self::Crate => "crate",
            Self::Barrel => "barrel",
            Self::Cart => "cart",
            Self::Signpost => "signpost",
            Self::Lamp => "lamp",
            Self::MineEntrance => "mine-entrance",
            Self::CropRow => "crop-row",
            Self::Dock => "dock",
            Self::CaveRoof => "cave-roof",
            Self::Ramp => "ramp",
            Self::LoadingDock => "loading-dock",
            Self::ShrineKit => "shrine-kit",
            Self::Ladder => "ladder",
            Self::Rope => "rope",
            Self::GrayboxWall => "graybox-wall",
            Self::GrayboxTower => "graybox-tower",
            Self::GrayboxWalkway => "graybox-walkway",
            Self::GrayboxRamp => "graybox-ramp",
        }
    }
}

/// One placed prop. `half_extents` describe its ground-level body box (a
/// tree's trunk, a building's walls) before yaw; clients add kind-specific
/// parts such as canopies and roofs above it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    /// Feet position in units, on y = 0 before relief.
    pub position: [i32; 3],
    /// Rotation about +Y, 65 536 steps per turn, 0 keeping local +Z on +Z.
    pub yaw: u16,
    /// Size relative to the kind's base size, in thousandths.
    pub scale_permille: u16,
    /// The core collider this prop visualises, if any.
    pub collider: Option<u32>,
    pub half_extents: [i32; 3],
}

impl Prop {
    /// An unturned prop fitted to the box it collides with.
    pub(crate) fn of_collider(kind: PropKind, collider: &StaticCollider) -> Self {
        let [x, y, z] = collider.position;
        Self {
            kind,
            position: [x, y - collider.half_extents[1], z],
            yaw: 0,
            scale_permille: 1_000,
            collider: Some(collider.id),
            half_extents: collider.half_extents,
        }
    }

    /// Axis-aligned XZ bounds of the rotated body footprint.
    #[must_use]
    pub fn footprint(&self) -> Rect {
        let sin = i64::from(trig::sin(self.yaw).abs());
        let cos = i64::from(trig::cos(self.yaw).abs());
        let [hx, _, hz] = self.half_extents.map(i64::from);
        let one = i64::from(trig::TRIG_ONE);
        let round_up = |value: i64| i32::try_from((value + one - 1) / one).unwrap_or(i32::MAX);
        Rect::around(
            [self.position[0], self.position[2]],
            [round_up(cos * hx + sin * hz), round_up(sin * hx + cos * hz)],
        )
    }
}

/// What the ground at a terrain vertex is. Clients without per-vertex
/// colours draw one surface per biome in its [`Biome::base_color`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum Biome {
    Meadow,
    Hub,
    Woods,
    Hollow,
    Farmland,
    Road,
    Plaza,
    Shore,
    LakeBed,
    Foothills,
    Highland,
    Rock,
    Snow,
}

impl Biome {
    /// Stable numeric identity, independent of `Debug` output.
    #[must_use]
    pub const fn id(self) -> u8 {
        match self {
            Self::Meadow => 0,
            Self::Hub => 1,
            Self::Woods => 2,
            Self::Hollow => 3,
            Self::Farmland => 4,
            Self::Road => 5,
            Self::Plaza => 6,
            Self::Shore => 7,
            Self::LakeBed => 8,
            Self::Foothills => 9,
            Self::Highland => 10,
            Self::Rock => 11,
            Self::Snow => 12,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Meadow => "meadow",
            Self::Hub => "hub",
            Self::Woods => "woods",
            Self::Hollow => "hollow",
            Self::Farmland => "farmland",
            Self::Road => "road",
            Self::Plaza => "plaza",
            Self::Shore => "shore",
            Self::LakeBed => "lake bed",
            Self::Foothills => "foothills",
            Self::Highland => "highland",
            Self::Rock => "rock",
            Self::Snow => "snow",
        }
    }

    /// sRGB colour before the per-vertex tint: the one palette both clients draw the ground
    /// in (`mmorpg_presentation`'s terrain tone starts from it, #1268).
    #[must_use]
    pub const fn base_color(self) -> [u8; 3] {
        match self {
            Self::Meadow => [90, 118, 64],
            Self::Hub => [102, 124, 71],
            Self::Woods => [77, 101, 59],
            Self::Hollow => [102, 115, 72],
            Self::Farmland => [122, 88, 54],
            Self::Road => ROAD_COLOR,
            Self::Plaza => PLAZA_COLOR,
            Self::Shore => [205, 187, 136],
            Self::LakeBed => LAKE_BED_COLOR,
            Self::Foothills => [90, 114, 68],
            Self::Highland => [111, 125, 82],
            Self::Rock => [139, 135, 126],
            Self::Snow => SNOW_COLOR,
        }
    }

    /// Roads, the plaza, the lake bed and snow are uniform so their edges
    /// read clearly; every other biome takes a seeded per-vertex tint.
    const fn tinted(self) -> bool {
        !matches!(self, Self::Road | Self::Plaza | Self::LakeBed | Self::Snow)
    }
}

/// A road surface along a core road centre line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Road {
    pub name: &'static str,
    pub points: Vec<[i32; 2]>,
    pub half_width: i32,
}

/// Walkable shallow water: an axis-aligned ellipse with a visual surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Water {
    pub name: &'static str,
    pub centre: [i32; 2],
    pub radii: [i32; 2],
    /// Surface height in units above the physically flat ground.
    pub surface: i32,
}

impl Water {
    #[must_use]
    pub fn contains(&self, x: i32, z: i32) -> bool {
        self.ellipse().contains([x, z])
    }

    /// The distance in units from `point` to the ellipse, 0 inside it, when below `limit`;
    /// `limit` or more otherwise.
    #[must_use]
    pub fn distance_within(&self, point: [i32; 2], limit: i64) -> i64 {
        self.ellipse().distance_within(point, limit)
    }

    const fn ellipse(&self) -> Ellipse {
        Ellipse {
            centre: self.centre,
            radii: self.radii,
        }
    }
}

/// Relief heights, biomes and biome colours sampled on a square vertex grid,
/// row by row along +Z, each row along +X.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerrainGrid {
    /// XZ position of vertex (column 0, row 0).
    pub origin: [i32; 2],
    pub step: i32,
    pub columns: usize,
    pub rows: usize,
    pub heights: Vec<i32>,
    pub biomes: Vec<Biome>,
    /// sRGB vertex colours: the biome's base colour, tinted per vertex.
    pub colors: Vec<[u8; 3]>,
    /// The ground's fine patches near water (#1625) in this grid's cells, when the grid lies on
    /// the ground's own lattice ([`Scenery::grid_patches`]): over a refined cell the drawn
    /// surface is the cell's bilinear surface plus the patch's offsets, as the ground is.
    pub patches: Vec<mmorpg_core::TerrainPatch>,
}

impl TerrainGrid {
    /// XZ position (units) of the sample at `column`, `row`; it may lie past the last one.
    #[must_use]
    pub fn sample_xz(&self, column: usize, row: usize) -> [i32; 2] {
        [
            self.origin[0] + column as i32 * self.step,
            self.origin[1] + row as i32 * self.step,
        ]
    }

    /// XZ position (units) of the sample at index `sample` (row by row).
    #[must_use]
    pub fn index_xz(&self, sample: usize) -> [i32; 2] {
        self.sample_xz(sample % self.columns, sample / self.columns)
    }

    /// The rectangle `[min x, min z, max x, max z]` (units) of the cell whose first sample is
    /// at `column`, `row`.
    #[must_use]
    pub fn cell_rect(&self, column: usize, row: usize) -> [i32; 4] {
        let [x0, z0] = self.sample_xz(column, row);
        let [x1, z1] = self.sample_xz(column + 1, row + 1);
        [x0, z0, x1, z1]
    }

    /// The rectangle `[min x, min z, max x, max z]` (units) the grid's samples span.
    #[must_use]
    pub fn extent(&self) -> [i32; 4] {
        let [x1, z1] = self.sample_xz(self.columns - 1, self.rows - 1);
        [self.origin[0], self.origin[1], x1, z1]
    }
}

/// Terrain grids already derived from a [`Scenery`] (#526): deriving one walks every road and
/// patch, and a client asks for the same grid many times while building its static scene. A
/// copy starts empty, because its fields may be edited before it is asked for a grid.
#[derive(Default)]
struct DerivedGrids(Mutex<BTreeMap<(bool, i32), Arc<TerrainGrid>>>);

impl Clone for DerivedGrids {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for DerivedGrids {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for DerivedGrids {}

impl std::fmt::Debug for DerivedGrids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DerivedGrids")
    }
}

/// Deterministic presentation scenery for one content revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scenery {
    pub content_revision: u64,
    pub props: Vec<Prop>,
    /// Authored surface hazards (#294) to dress: ice and tar on the ground.
    pub surfaces: Vec<mmorpg_core::SurfacePatch>,
    /// Simplified presentation fallback for authored surfaces without detailed art. The
    /// invisible boundary walls (#810) are left out.
    pub collision_surfaces: Vec<mmorpg_core::StaticMesh>,
    pub roads: Vec<Road>,
    pub water: Vec<Water>,
    /// XZ rectangles (units) the drawn terrain leaves open: the footprints of platforms that
    /// rest flush with the ground, so their top does not z-fight it (#591).
    pub terrain_holes: Vec<Rect>,
    farmland: Vec<Rect>,
    relief: Option<Relief>,
    /// The physical ground units walk on (#159); `None` is flat ground at y = 0.
    ground: Option<mmorpg_core::Terrain>,
    /// The content's climbable surfaces (#490), which clients mark on the rock (#512).
    climbing: mmorpg_core::ClimbSurfaces,
    /// The content's rock colliders' convex proxies (#49), which clients draw as those rocks.
    rocks: Vec<(u32, mmorpg_core::RockShape)>,
    authored_outpost_relief: bool,
    /// Whether this is Greyhaven Vale's scenery (#145): only it has the authored kits'
    /// buildings (the Outpost kit, the Sunken Shrine, the walk-in buildings).
    greyhaven: bool,
    /// The walk-in houses the zone's dressing builds (#843, #2118).
    houses: Vec<Cottage>,
    /// The footprints of what only the kits draw (#2118): a zone's built sites. Greyhaven's
    /// buildings and props are [`Self::props`] and [`Self::collision_surfaces`] too.
    built: Vec<Rect>,
    /// The terrain zone's land whose designed ground this draws (#2082): Greyhaven's or
    /// Isendale's; `None` for a flat zone.
    land: Option<LandRef>,
    derived: DerivedGrids,
}

/// A terrain zone's land, compared by identity: the land is static content, one per zone.
#[derive(Clone, Copy)]
struct LandRef(&'static Land);

impl PartialEq for LandRef {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl Eq for LandRef {}

impl std::fmt::Debug for LandRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Land")
    }
}

/// The visual of a Greyhaven Vale collider, or `None` for the ground and
/// boundary walls (and for IDs the vale does not use).
#[must_use]
/// A rock by its footprint's larger half extent.
fn rock_kind(collider: &StaticCollider) -> PropKind {
    let largest = collider.half_extents[0].max(collider.half_extents[2]);
    PropKind::Rock(match largest {
        100.. => RockSize::Large,
        75..=99 => RockSize::Medium,
        _ => RockSize::Small,
    })
}

pub fn visual_kind(collider: &StaticCollider) -> Option<PropKind> {
    let id = collider.id;
    // The settlements and landmarks (#818), the farmland (#424), the highlands (#425) and the wetlands (#426)
    // reuse the Vale's visuals.
    if let Some(building) = greyhaven_vale::settlements::region_building(id) {
        use greyhaven_vale::settlements::Building;
        return Some(match building {
            Building::House | Building::Ruin => PropKind::House,
            Building::Farmhouse => PropKind::Farmhouse,
            Building::Barn => PropKind::Barn,
            Building::Windmill => PropKind::Windmill,
            Building::Well => PropKind::Well,
            Building::Tower => PropKind::Keep,
            Building::Tent => PropKind::Tent,
            Building::Campfire => PropKind::Campfire,
            Building::Crate => PropKind::Crate,
            Building::Barrel => PropKind::Barrel,
            Building::Cart => PropKind::Cart,
            Building::Fence => PropKind::Fence,
            Building::Stone | Building::Waystone => PropKind::Waystone,
            Building::MineEntrance => PropKind::MineEntrance,
            Building::Rock => PropKind::Cliff,
            Building::Palisade => PropKind::PalisadeSegment,
            Building::GatePost => PropKind::GatePost,
        });
    }
    let kind = match id {
        ids::KEEP => PropKind::Keep,
        _ if greyhaven_vale::fort::TOWER_BODIES.contains(&id) => PropKind::Keep,
        ids::INN => PropKind::Inn,
        ids::SMITHY => PropKind::Smithy,
        ids::WELL => PropKind::Well,
        ids::WAYSTONE => PropKind::Waystone,
        ids::BARN => PropKind::Barn,
        ids::FARMHOUSE => PropKind::Farmhouse,
        ids::WINDMILL => PropKind::Windmill,
        ids::MINE_ENTRANCE => PropKind::MineEntrance,
        ids::CAMPFIRE | greyhaven_vale::fort::REDBRAND_FIRE => PropKind::Campfire,
        _ if greyhaven_vale::fort::REDBRAND_PALISADES.contains(&id) => PropKind::PalisadeSegment,
        _ if greyhaven_vale::fort::REDBRAND_SHELTERS.contains(&id) => PropKind::Tent,
        _ if ids::HOUSES.contains(&id) || (60_000..65_000).contains(&id) => PropKind::House,
        _ if ids::PALISADE.contains(&id) => PropKind::PalisadeSegment,
        _ if ids::GATE_POSTS.contains(&id) => PropKind::GatePost,
        _ if ids::GRAVESTONES.contains(&id) => PropKind::Gravestone,
        _ if ids::FENCES.contains(&id) || ids::FARMLAND_FENCES.contains(&id) => PropKind::Fence,
        _ if greyhaven_vale::landscape_rock(id) || ids::CAVE_WALLS.contains(&id) => PropKind::Cliff,
        ids::CAVE_ROOF => PropKind::CaveRoof,
        // The sealed threshold to the deeper cave (#160): a log barricade until the fort bundle
        // has loaded its gate.
        ids::CAVE_THRESHOLD => PropKind::PalisadeSegment,
        // The Sunken Shrine (#431): the ruins, the altar and the cave's rock are asset-tooling's
        // shrine kit modules, placed as world dressing; the roof slabs over the cave stay the
        // rock that caps its trench in the lake bed and the shore, cut away from inside.
        _ if ids::SHRINE_CAVE_ROOF.contains(&id) => PropKind::CaveRoof,
        _ if ids::SHRINE_RUINS.contains(&id)
            || ids::SHRINE_CAVE_WALLS.contains(&id)
            || ids::SHRINE_VAULT_WALLS.contains(&id) =>
        {
            PropKind::ShrineKit
        }
        _ if ids::TENTS.contains(&id) => PropKind::Tent,
        _ if ids::CRATES.contains(&id) => PropKind::Crate,
        ids::WATCHTOWER => PropKind::Keep,
        _ if ids::LADDERS.contains(&id) => PropKind::Ladder,
        _ if ids::ROPES.contains(&id) => PropKind::Rope,
        ids::MILL_DOCK => PropKind::LoadingDock,
        _ if ids::STANDING_STONES.contains(&id) => PropKind::Waystone,
        _ if ids::RUINS.contains(&id) => PropKind::House,
        _ if ids::RUIN_FENCES.contains(&id) => PropKind::Fence,
        _ if ids::SHORE_ROCKS.contains(&id) || ids::BOULDERS.contains(&id) => rock_kind(collider),
        _ if ids::TREES.contains(&id) => PropKind::Tree(tree_variant(splitmix64(u64::from(id)))),
        // The region's designed forests' trunks and rock fields' boulders (#816).
        _ if let Some(body) = greyhaven_vale::design::region_body(collider) => {
            region_body_kind(collider, body)
        }
        // Solid dressing (#577): the Outpost layout's lamps and signposts, then the fixed
        // dressing and loose rocks. The market square's proxies are drawn by its kit at
        // the committed world dressing placements.
        _ if ids::LAYOUT_LAMPS.contains(&id) => PropKind::Lamp,
        _ if ids::LAYOUT_SIGNPOSTS.contains(&id) => PropKind::Signpost,
        _ if ids::DRESSING.contains(&id) || ids::LOOSE_ROCKS.contains(&id) => {
            dressing_kind(greyhaven_vale::dressing::piece(id)?.kind)
        }
        _ => return None,
    };
    Some(kind)
}

/// The visual of a terrain zone's designed trunk or boulder (#816): a boulder by its size, a
/// trunk of its forest's species.
fn region_body_kind(
    collider: &StaticCollider,
    body: greyhaven_vale::design::RegionBody,
) -> PropKind {
    use greyhaven_vale::design::{RegionBody, Species};
    match body {
        RegionBody::Boulder => rock_kind(collider),
        RegionBody::Trunk(species) => {
            let hash = splitmix64(u64::from(collider.id)) % 10;
            PropKind::Tree(match species {
                Some(Species::Pine) => match hash {
                    0..=7 => TreeVariant::Pine,
                    8 => TreeVariant::Birch,
                    _ => TreeVariant::Oak,
                },
                // The taiga's trunks are conifers; its cover export picks each one's kind.
                Some(Species::Taiga) => TreeVariant::Pine,
                Some(Species::Broadleaf) => match hash {
                    0..=5 => TreeVariant::Oak,
                    6..=8 => TreeVariant::Birch,
                    _ => TreeVariant::Pine,
                },
                _ => tree_variant(hash),
            })
        }
    }
}

/// The visual of a solid dressing kind (#577).
#[must_use]
pub const fn dressing_kind(kind: dressing::Kind) -> PropKind {
    match kind {
        dressing::Kind::Lamp => PropKind::Lamp,
        dressing::Kind::Signpost => PropKind::Signpost,
        dressing::Kind::Barrel => PropKind::Barrel,
        dressing::Kind::Cart => PropKind::Cart,
        dressing::Kind::Dock => PropKind::Dock,
        dressing::Kind::SmallRock => PropKind::Rock(RockSize::Small),
        dressing::Kind::MediumRock => PropKind::Rock(RockSize::Medium),
    }
}

/// A piece of solid dressing (#577) drawn exactly at its collider: feet on the collider's
/// bottom, turned by its quarter turns.
#[must_use]
pub fn dressing_prop(piece: &dressing::Piece) -> Prop {
    Prop {
        kind: dressing_kind(piece.kind),
        position: [piece.at[0], piece.feet(), piece.at[1]],
        yaw: piece.yaw(),
        scale_permille: piece.scale_permille,
        collider: Some(piece.id),
        half_extents: piece.half_extents(),
    }
}

/// Whether collider `id` is solid dressing (#577).
#[must_use]
pub fn is_dressing(id: u32) -> bool {
    ids::DRESSING.contains(&id)
        || ids::LAYOUT_LAMPS.contains(&id)
        || ids::LAYOUT_SIGNPOSTS.contains(&id)
        || ids::LOOSE_ROCKS.contains(&id)
        // The settlements' barrels and carts (#818) are drawn like the Vale's.
        || matches!(
            greyhaven_vale::settlements::building(id),
            Some(greyhaven_vale::settlements::Building::Barrel | greyhaven_vale::settlements::Building::Cart)
        )
}

/// The content rise of the ramp drawn over collider `body` (#59).
fn ramp_rise(body: u32) -> mmorpg_core::RampRise {
    greyhaven_vale::ramps()
        .iter()
        .find(|ramp| ramp.body == body)
        .map_or(mmorpg_core::RampRise::PosZ, |ramp| ramp.rises)
}

/// The yaw that turns a ramp's local +Z rise toward `rises`, and its box before that yaw.
fn ramp_turn(rises: mmorpg_core::RampRise, half: [i32; 3]) -> (u16, [i32; 3]) {
    let quarters = match rises {
        mmorpg_core::RampRise::PosZ => 0,
        mmorpg_core::RampRise::PosX => 1,
        mmorpg_core::RampRise::NegZ => 2,
        mmorpg_core::RampRise::NegX => 3,
    };
    (
        u16::from(quarters) * trig::YAW_QUARTER_TURN,
        trig::turn_extents(half, quarters),
    )
}

fn tree_variant(hash: u64) -> TreeVariant {
    match hash % 10 {
        0..=3 => TreeVariant::Oak,
        4..=8 => TreeVariant::Pine,
        _ => TreeVariant::Birch,
    }
}

const SEED_ROLLING: u64 = 0x4752_4559_4841_5645;
const SEED_DETAIL: u64 = 0x5641_4c45_4445_5441;
const SEED_TINT: u64 = 0x5449_4e54_5449_4e54;
const SEED_PROPS: u64 = 0x5052_4f50_5345_4544;
/// The first accepted backdrop tree in the established Greyhaven landscape starts here.
const SEED_BACKGROUND_TREES: u64 = 0x5052_4f50_5345_941a;
const SEED_MASSIF: u64 = 0x4d41_5353_4946_2121;
const SEED_CRAGS: u64 = 0x4352_4147_5321_2121;
const LAKE: Water = Water {
    name: "Stillwater Lake",
    centre: greyhaven_vale::lake::CENTRE,
    radii: greyhaven_vale::lake::RADII,
    surface: greyhaven_vale::lake::SURFACE,
};
/// Ploughed field inside the Millbrook fences.
const FARMLAND: Rect = Rect {
    min: [5_010, 5_610],
    max: [9_590, 8_390],
};

/// Every ploughed field: Millbrook's, then the farmland's (#424) inside their fences.
fn fields() -> Vec<Rect> {
    std::iter::once(FARMLAND)
        .chain(
            greyhaven_vale::farmland::FIELDS
                .iter()
                .map(|&(min, max)| Rect { min, max }),
        )
        .collect()
}

/// Builds the Greyhaven Vale scenery from the core content revision.
#[must_use]
pub fn base_scenery() -> Scenery {
    finish_base(unmasked_greyhaven_vale_scenery())
}

fn finish_base(mut scenery: Scenery) -> Scenery {
    outpost_grass::apply(&mut scenery.props);
    // Apply after procedural placement, preserving every accepted prop/RNG draw.
    scenery.authored_outpost_relief = true;
    scenery
}

/// The scenery of the content a host runs as `zone` (`mmorpg_greyhaven::content_for_zone`):
/// Isendale's (#2082), a Seam Test zone's (#145) or the Redbrand Depths' (#404) by its ID,
/// Greyhaven Vale's otherwise.
#[must_use]
pub fn scenery_for_zone(zone: mmorpg_core::ZoneId) -> Scenery {
    match zone {
        mmorpg_greyhaven::isendale::ZONE => isendale_scenery(),
        mmorpg_greyhaven::seam_test::WEST_ZONE | mmorpg_greyhaven::seam_test::EAST_ZONE => {
            seam_test_scenery(zone)
        }
        zone if mmorpg_greyhaven::redbrand_depths::is_depths_zone(zone) => {
            redbrand_depths_scenery()
        }
        mmorpg_core::sandbox::ZONE_ID => sandbox_scenery(),
        _ => greyhaven_vale_scenery(),
    }
}

/// Schedulable equivalent of `scenery_for_zone`. Greyhaven's base content, its base scenery, the
/// scatter over it, the hosted definition and content, and the authored layout are prepared
/// separately so the browser can yield between them.
#[derive(Default)]
pub struct SceneryBuild {
    base_content: Option<Arc<mmorpg_core::ZoneContent>>,
    unscattered: Option<BaseScatter>,
    base: Option<Scenery>,
    hosted: Option<(mmorpg_core::ZoneDefinition, Arc<mmorpg_core::ZoneContent>)>,
}

impl SceneryBuild {
    pub fn advance(&mut self, zone: mmorpg_core::ZoneId) -> Option<Scenery> {
        if matches!(
            zone,
            mmorpg_greyhaven::isendale::ZONE
                | mmorpg_greyhaven::seam_test::WEST_ZONE
                | mmorpg_greyhaven::seam_test::EAST_ZONE
        ) || mmorpg_greyhaven::redbrand_depths::is_depths_zone(zone)
            || zone == mmorpg_core::sandbox::ZONE_ID
        {
            return Some(scenery_for_zone(zone));
        }
        if self.base.is_none() {
            if let Some(unscattered) = self.unscattered.take() {
                self.base = Some(finish_base(unscattered.place()));
            } else if let Some(content) = self.base_content.take() {
                self.unscattered = Some(BaseScatter::new(&content));
            } else {
                self.base_content = Some(base_content());
            }
            return None;
        }
        if self.hosted.is_none() {
            self.hosted = Some((
                greyhaven_vale::greyhaven_vale_definition(),
                greyhaven_vale::content(),
            ));
            return None;
        }
        let (definition, content) = self.hosted.take()?;
        Some(
            layout::compose_hosted(self.base.take()?, &definition, &content)
                .expect("committed scenery layout is valid"),
        )
    }
}

/// The colliders of the content a host runs as `zone` as scenery places its structures: Greyhaven's
/// that collide as they are drawn (#683) stand at their placements
/// (`mmorpg_greyhaven::greyhaven_vale::placements`).
#[must_use]
pub fn placements_for_zone(
    zone: mmorpg_core::ZoneId,
    colliders: &[StaticCollider],
) -> Vec<StaticCollider> {
    match zone {
        mmorpg_greyhaven::isendale::ZONE
        | mmorpg_greyhaven::seam_test::WEST_ZONE
        | mmorpg_greyhaven::seam_test::EAST_ZONE => colliders.to_vec(),
        zone if mmorpg_greyhaven::redbrand_depths::is_depths_zone(zone) => colliders.to_vec(),
        mmorpg_core::sandbox::ZONE_ID => colliders.to_vec(),
        _ => greyhaven_vale::placements(colliders),
    }
}

pub fn greyhaven_vale_scenery() -> Scenery {
    let definition = greyhaven_vale::greyhaven_vale_definition();
    layout::compose_hosted(base_scenery(), &definition, &greyhaven_vale::content())
        .expect("committed scenery layout is valid")
}

/// Marshal Elden Greywatch's house (#158) collides through its walls and furniture; house
/// 103's footprint still anchors the building, its flattened ground and the decoration
/// keep-out. Clients draw it from its bundle (`mmorpg_presentation::buildings`), not as a
/// procedural house.
#[must_use]
pub fn marshal_house_anchor() -> StaticCollider {
    let house = &greyhaven_vale::marshal_house::FOOTPRINT_HALF_EXTENTS;
    StaticCollider {
        id: ids::MARSHAL_HOUSE,
        position: [
            greyhaven_vale::marshal_house::ORIGIN[0],
            house[1],
            greyhaven_vale::marshal_house::ORIGIN[2],
        ],
        half_extents: *house,
    }
}

fn unmasked_greyhaven_vale_scenery() -> Scenery {
    BaseScatter::new(&base_content()).place()
}

/// The content of Greyhaven's base definition, whose surfaces and rocks the base scenery draws.
fn base_content() -> Arc<mmorpg_core::ZoneContent> {
    greyhaven_vale::content_with_definition(greyhaven_vale::base_definition())
        .expect("built-in Greyhaven content is valid")
}

/// Greyhaven's base scenery before its scatter, with what keeps the scatter off.
struct BaseScatter {
    /// Without its props.
    scenery: Scenery,
    /// The structures' props; the scatter joins them.
    props: Vec<Prop>,
    blockers: Blockers,
}

impl BaseScatter {
    fn place(mut self) -> Scenery {
        let mut placer = Placer {
            scenery: &self.scenery,
            blockers: &self.blockers,
            props: &mut self.props,
            roads: RoadBounds::new(&self.scenery.roads),
            plaza: Rect {
                min: SPAWN_PLAZA.min,
                max: SPAWN_PLAZA.max,
            },
        };
        placer.fixed_props();
        placer.decorations();
        self.scenery.props = self.props;
        self.scenery
    }

    fn new(content: &mmorpg_core::ZoneContent) -> Self {
        let definition = greyhaven_vale::base_definition();
        // The walk-in inn (#158) collides through its walls and furniture; its footprint still
        // anchors the building, its flattened ground and the decoration keep-out.
        let inn = StaticCollider {
            id: ids::INN,
            position: [
                greyhaven_vale::inn::ORIGIN[0],
                greyhaven_vale::inn::FOOTPRINT_HALF_EXTENTS[1],
                greyhaven_vale::inn::ORIGIN[2],
            ],
            half_extents: greyhaven_vale::inn::FOOTPRINT_HALF_EXTENTS,
        };
        // Ramps (#59) are wedges in their boxes; their boxes anchor them like structures. A
        // footbridge's end ramps are drawn with its dressing (#828).
        let ramps: Vec<_> = greyhaven_vale::ramps()
            .iter()
            .filter(|ramp| !greyhaven_vale::crossings::is_crossing(ramp.body))
            .map(|ramp| StaticCollider {
                id: ramp.body,
                position: ramp.position,
                half_extents: ramp.half_extents,
            })
            .collect();
        let house = marshal_house_anchor();
        // The structures that collide as they are drawn (#683) stand at their placements.
        let placements = greyhaven_vale::placements(definition.colliders());
        // In their former collider order, the inn right after the keep and Elden's house after the
        // smithy, so placement and hashes stay put.
        let structures: Vec<_> = placements
            .iter()
            .filter_map(|collider| visual_kind(collider).map(|kind| (collider, kind)))
            .flat_map(|structure| {
                let inn = (structure.0.id == ids::KEEP).then_some((&inn, PropKind::Inn));
                let house = (structure.0.id == ids::SMITHY).then_some((&house, PropKind::House));
                [Some(structure), inn, house].into_iter().flatten()
            })
            .chain(ramps.iter().map(|ramp| (ramp, PropKind::Ramp)))
            .collect();
        let roads = greyhaven_vale::roads()
            .iter()
            .map(|road| Road {
                name: road.name,
                points: road.points.to_vec(),
                half_width: ROAD_HALF_WIDTH_UNITS,
            })
            .collect::<Vec<_>>();
        // Stillwater Lake, then the wetlands' lake and pools (#426).
        let water: Vec<Water> = std::iter::once(LAKE)
            .chain(greyhaven_vale::marsh::WATERS.iter().map(|water| Water {
                name: water.name,
                centre: water.centre,
                radii: water.radii,
                surface: greyhaven_vale::marsh::SURFACE_Y,
            }))
            // The region's designed lakes (#816).
            .chain(
                greyhaven_vale::design::data()
                    .lakes
                    .iter()
                    .map(|lake| Water {
                        name: lake.name.as_str(),
                        centre: lake.centre,
                        radii: lake.radii,
                        surface: lake.surface,
                    }),
            )
            .collect();
        // The walk-in cottages (#843) are walls round open rooms, not one box: their footprints
        // still level the ground and keep the scatter out, as a house did.
        let rooms: Vec<_> = greyhaven_vale::cottages::cottages()
            .iter()
            .map(|cottage| {
                let [hx, hz] = cottage.plan.half();
                let hy = greyhaven_vale::cottages::WALL_HEIGHT / 2;
                StaticCollider {
                    id: cottage.house,
                    position: [cottage.centre[0], cottage.floor + hy, cottage.centre[1]],
                    half_extents: [hx, hy, hz],
                }
            })
            // A two-part kit room has one generated solid mesh. Use its footprint for
            // relief and scatter only. The room's walls and doorway remain the mesh's.
            .chain(
                definition
                    .static_meshes()
                    .iter()
                    .filter(|mesh| greyhaven_vale::fort::is_kit_room(mesh.id))
                    .map(|mesh| mesh.bounds().expect("valid kit room bounds")),
            )
            .collect();
        // The villages' clutter (#851, #891) is drawn by its kit alone; the proxies of what stands
        // on the terrain level the ground and keep the scatter out like a crate's.
        let village: Vec<_> = definition
            .colliders()
            .iter()
            .filter(|collider| greyhaven_vale::village_props::on_terrain(collider.id))
            .cloned()
            .collect();
        let relief = Relief::new(
            greyhaven_vale::land(),
            structures
                .iter()
                .map(|(collider, kind)| (*collider, *kind))
                .chain(rooms.iter().map(|room| (room, PropKind::House)))
                .chain(village.iter().map(|collider| (collider, PropKind::Crate))),
            &roads,
            &water,
            Rect {
                min: SPAWN_PLAZA.min,
                max: SPAWN_PLAZA.max,
            },
        );
        let props: Vec<Prop> = structures
            .iter()
            .map(|(collider, kind)| match dressing::piece(collider.id) {
                Some(piece) => dressing_prop(piece),
                // A ramp collides as its drawn wedge (#683); its box is given before its yaw.
                None if *kind == PropKind::Ramp => {
                    let (yaw, half_extents) =
                        ramp_turn(ramp_rise(collider.id), collider.half_extents);
                    Prop {
                        yaw,
                        half_extents,
                        ..Prop::of_collider(*kind, collider)
                    }
                }
                None => Prop::of_collider(*kind, collider),
            })
            .collect();
        let scenery = Scenery {
            content_revision: content.revision(),
            props: Vec::new(),
            surfaces: content.surfaces().to_vec(),
            // The art draws over its generated collision (#683), which is no surface: the Outpost
            // kit's buildings, the procedural structures, the settlement props and the walk-in
            // buildings' walls and furniture. The authored fort's stays its fallback while its
            // bundle is not drawn.
            collision_surfaces: definition
                .static_meshes()
                .iter()
                .filter(|mesh| {
                    !greyhaven_vale::is_boundary_wall_id(mesh.id)
                        && !greyhaven_vale::drawn_over(mesh.id)
                })
                .cloned()
                .collect(),
            roads,
            water,
            terrain_holes: Vec::new(),
            farmland: fields(),
            relief: Some(relief),
            ground: definition.terrain().cloned(),
            climbing: content.climbing().clone(),
            rocks: content.rocks().to_vec(),
            authored_outpost_relief: false,
            greyhaven: true,
            houses: greyhaven_vale::cottages::cottages(),
            built: Vec::new(),
            land: Some(LandRef(greyhaven_vale::land())),
            derived: DerivedGrids::default(),
        };
        // The market square's proxies (#577) keep the scatter off it like the structures.
        let market = definition
            .colliders()
            .iter()
            .filter(|collider| ids::MARKET.contains(&collider.id));
        // The basin rim's rock band (#1195) keeps the scatter off its own rock, not off its
        // segments' bounds, which reach over the floor in front and the rim behind.
        let blockers = Blockers::new(
            structures
                .iter()
                .map(|(collider, _)| *collider)
                .filter(|collider| !greyhaven_vale::basin_rim::is_segment(collider.id))
                .chain(market)
                .chain(rooms.iter())
                .chain(village.iter()),
        );
        Self {
            scenery,
            props,
            blockers,
        }
    }
}

impl Scenery {
    /// An undecorated flat presentation for a host's flat arena. Never used by a host.
    #[must_use]
    pub fn flat(content_revision: u64) -> Self {
        Self {
            content_revision,
            props: Vec::new(),
            surfaces: Vec::new(),
            collision_surfaces: Vec::new(),
            roads: Vec::new(),
            water: Vec::new(),
            terrain_holes: Vec::new(),
            farmland: Vec::new(),
            relief: None,
            ground: None,
            climbing: mmorpg_core::ClimbSurfaces::default(),
            rocks: Vec::new(),
            authored_outpost_relief: false,
            greyhaven: false,
            houses: Vec::new(),
            built: Vec::new(),
            land: None,
            derived: DerivedGrids::default(),
        }
    }

    /// Flat ground with graybox level geometry (#552): one prop per box `(collider, kind)`
    /// exactly at its collider, and one [`PropKind::GrayboxRamp`] per ramp wedge. Boxes keep
    /// their collider IDs, so clients treat them as structures (e.g. camera occluders). The
    /// terrain leaves out the footprint of every platform whose top rests flush with the
    /// ground at its low stop (the courtyard lifts, #591).
    #[must_use]
    pub fn graybox(
        content_revision: u64,
        boxes: &[(StaticCollider, PropKind)],
        ramps: &[mmorpg_core::Ramp],
        platforms: &[mmorpg_core::Platform],
    ) -> Self {
        let terrain_holes = platforms
            .iter()
            .filter(|lift| lift.low[1] + lift.half_extents[1] == 0)
            .map(|lift| {
                let [x, _, z] = lift.low;
                let [hx, _, hz] = lift.half_extents;
                Rect {
                    min: [x - hx, z - hz],
                    max: [x + hx, z + hz],
                }
            })
            .collect();
        let solids = boxes
            .iter()
            .map(|(collider, kind)| Prop::of_collider(*kind, collider));
        let wedges = ramps.iter().map(|ramp| {
            let (yaw, half_extents) = ramp_turn(ramp.rises, ramp.half_extents);
            let [x, y, z] = ramp.position;
            Prop {
                kind: PropKind::GrayboxRamp,
                position: [x, y - ramp.half_extents[1], z],
                yaw,
                scale_permille: 1_000,
                collider: None,
                half_extents,
            }
        });
        Self {
            props: solids.chain(wedges).collect(),
            terrain_holes,
            ..Self::flat(content_revision)
        }
    }

    /// Whether this is Greyhaven Vale's scenery, the only one with the authored kits'
    /// buildings (the Outpost kit, the Sunken Shrine and the walk-in buildings). Other zones'
    /// scenery draws none of them.
    #[must_use]
    pub const fn greyhaven(&self) -> bool {
        self.greyhaven
    }

    /// The walk-in houses the zone's dressing builds from the Outpost kit (#843, #2118): open
    /// rooms with a roof to hide, a hearth's light and a bare floor. None in a flat zone.
    #[must_use]
    pub fn houses(&self) -> &[Cottage] {
        &self.houses
    }

    /// The footprints of the built sites only their kits draw (#2118), which nothing grows
    /// through; none in Greyhaven, whose buildings are props or collision surfaces too.
    #[must_use]
    pub fn built(&self) -> &[Rect] {
        &self.built
    }

    /// The terrain zone's land this scenery draws (#2082): its designed rivers, roads and
    /// forests, which clients draw for any terrain zone from its own content. `None` for a flat
    /// zone.
    #[must_use]
    pub fn terrain_land(&self) -> Option<&'static Land> {
        self.land.map(|land| land.0)
    }

    /// The terrain zone whose land this draws (#2102): the zone whose committed files
    /// (`content/<zone>/dressing/`, its look, its horizon) clients read. `None` for a flat zone.
    #[must_use]
    pub fn terrain_zone(&self) -> Option<mmorpg_greyhaven::terrain_zone::TerrainZone> {
        let land = self.terrain_land()?;
        mmorpg_greyhaven::terrain_zone::TerrainZone::ALL
            .into_iter()
            .find(|zone| std::ptr::eq(zone.land(), land))
    }

    /// The land the relief and biomes read: the scenery's own, or for a flat zone Greyhaven's,
    /// as they always have there.
    fn land(&self) -> &'static Land {
        self.terrain_land().unwrap_or_else(greyhaven_vale::land)
    }

    /// Whether [`Self::land`] is Greyhaven's, whose marsh the biomes also read.
    fn greyhaven_land(&self) -> bool {
        std::ptr::eq(self.land(), greyhaven_vale::land())
    }

    /// The physical ground's height at an XZ position, in units (#159): what units stand on.
    #[must_use]
    pub fn ground_at(&self, x: i32, z: i32) -> i32 {
        self.ground
            .as_ref()
            .map_or(0, |ground| ground.height_at(x, z))
    }

    /// The biome drawn at an XZ position.
    #[must_use]
    pub fn biome_of(&self, x: i32, z: i32) -> Biome {
        self.biome_at(x, z, self.height_at(x, z))
    }

    /// The drawn terrain surface: the physical ground plus the presentation relief.
    #[must_use]
    pub fn surface_at(&self, x: i32, z: i32) -> i32 {
        self.ground_at(x, z) + self.height_at(x, z)
    }

    /// Presentation relief at an XZ position, in units above the physical
    /// ground ([`Scenery::ground_at`]); units are drawn raised by it.
    #[must_use]
    pub fn height_at(&self, x: i32, z: i32) -> i32 {
        if self.greyhaven
            && (greyhaven_vale::brook::wet_ground(x, z)
                || (-3500..=3500).contains(&x) && (-1200..=5400).contains(&z))
        {
            return 0;
        }
        if self.authored_outpost_relief
            && let Some(height) = outpost_relief::height_at(x, z)
        {
            return height;
        }
        let Some(relief) = self.relief.as_ref() else {
            return 0;
        };
        let height = relief.height_at(x, z);
        match (relief.horizon, &self.ground) {
            // Beyond the zone's own ground the drawn surface becomes the atlas horizon's, over
            // [`HORIZON_BLEND_UNITS`] (#2102).
            (Some(horizon), Some(ground)) => {
                let bounds = XzBounds {
                    min: ground.origin,
                    max: [
                        ground.origin[0] + ground.step * (i32::from(ground.columns) - 1),
                        ground.origin[1] + ground.step * (i32::from(ground.rows) - 1),
                    ],
                };
                let outside = beyond(x, z, bounds);
                if outside <= 0 {
                    return height;
                }
                let weight = outside.min(HORIZON_BLEND_UNITS);
                let far = i64::from(horizon.height_at(x, z)) - i64::from(ground.height_at(x, z));
                let blended = (i64::from(height) * (HORIZON_BLEND_UNITS - weight) + far * weight)
                    / HORIZON_BLEND_UNITS;
                i32::try_from(blended).unwrap_or(height)
            }
            _ => height,
        }
    }

    /// The zone's atlas horizon (#2102): its far terrain and sea level, or none (Greyhaven's
    /// generic far ring, a flat zone).
    #[must_use]
    pub fn horizon(&self) -> Option<&'static Horizon> {
        self.relief.as_ref().and_then(|relief| relief.horizon)
    }

    /// The rectangle the far ring covers: Greyhaven's [`FAR_TERRAIN_BOUNDS`], or for a zone with
    /// a horizon the terrain grid's [`TERRAIN_BOUNDS`] grown by whole far steps on each side as far
    /// as the horizon reaches (#2102), so its ground meets the far plane from the walls.
    #[must_use]
    pub fn far_bounds(&self) -> XzBounds {
        let Some(horizon) = self.horizon() else {
            return FAR_TERRAIN_BOUNDS;
        };
        let reach = horizon.bounds();
        let step = self.far_step_units();
        let grown = |inner: i32, outer: i32, sign: i32| {
            inner + sign * ((outer - inner) * sign).max(0) / step * step
        };
        XzBounds {
            min: [
                grown(TERRAIN_BOUNDS.min[0], reach.min[0], -1),
                grown(TERRAIN_BOUNDS.min[1], reach.min[1], -1),
            ],
            max: [
                grown(TERRAIN_BOUNDS.max[0], reach.max[0], 1),
                grown(TERRAIN_BOUNDS.max[1], reach.max[1], 1),
            ],
        }
    }

    /// The far ring's sample spacing: [`grid_cache::FAR_TERRAIN_STEP_UNITS`], or the atlas's
    /// 40 m cells for a zone with a horizon (#2102), which hold no finer detail.
    #[must_use]
    pub fn far_step_units(&self) -> i32 {
        match self.horizon() {
            Some(_) => HORIZON_STEP_UNITS,
            None => grid_cache::FAR_TERRAIN_STEP_UNITS,
        }
    }

    /// The content's climbable surfaces (#490): the same data the zone climbs by, so clients
    /// mark exactly the rock a player can climb (#512).
    #[must_use]
    pub const fn climbing(&self) -> &mmorpg_core::ClimbSurfaces {
        &self.climbing
    }

    /// The rock proxy collider `id` collides as (#49), if it is a rock with one.
    #[must_use]
    pub fn rock(&self, id: u32) -> Option<mmorpg_core::RockShape> {
        self.rocks
            .binary_search_by_key(&id, |(rock, _)| *rock)
            .ok()
            .map(|index| self.rocks[index].1)
    }

    /// Ploughed fields (#424: one rectangle per field), whose farmland clients draw as patches.
    #[must_use]
    pub fn farmland(&self) -> &[Rect] {
        &self.farmland
    }

    /// Heights and biome colours over [`TERRAIN_BOUNDS`] every `step_units` (at least one
    /// unit).
    #[must_use]
    pub fn terrain_grid(&self, step_units: i32) -> Arc<TerrainGrid> {
        self.derived_grid(false, TERRAIN_BOUNDS, step_units)
    }

    /// The same relief and biomes over [`Self::far_bounds`], for a coarse far ring around
    /// the terrain grid. Inside [`TERRAIN_BOUNDS`] its samples equal
    /// [`Scenery::terrain_grid`]'s at the same positions.
    #[must_use]
    pub fn far_terrain_grid(&self, step_units: i32) -> Arc<TerrainGrid> {
        self.derived_grid(true, self.far_bounds(), step_units)
    }

    /// The grid over `bounds`, derived once per [`Scenery`] value and step.
    fn derived_grid(&self, far: bool, bounds: XzBounds, step_units: i32) -> Arc<TerrainGrid> {
        let mut grids = self
            .derived
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(
            grids
                .entry((far, step_units))
                .or_insert_with(|| Arc::new(self.grid_over(bounds, step_units))),
        )
    }

    /// Supplies the grid `(far, step_units)` a client has derived before (#526): later requests
    /// for it reuse this value instead of deriving it again. The client is responsible for
    /// handing back exactly what [`Self::terrain_grid`] or [`Self::far_terrain_grid`] produced
    /// for this content.
    pub fn seed_grid(&self, far: bool, step_units: i32, grid: TerrainGrid) {
        self.derived
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert((far, step_units), Arc::new(grid));
    }

    fn grid_over(&self, bounds: XzBounds, step_units: i32) -> TerrainGrid {
        let step = step_units.max(1);
        let count = |axis: usize| {
            usize::try_from((bounds.max[axis] - bounds.min[axis]) / step + 1).unwrap_or(1)
        };
        let (columns, rows) = (count(0), count(1));
        let origin = bounds.min;
        let mut heights = Vec::with_capacity(columns * rows);
        let mut biomes = Vec::with_capacity(columns * rows);
        let mut colors = Vec::with_capacity(columns * rows);
        let mut z = origin[1];
        for _ in 0..rows {
            let mut x = origin[0];
            for _ in 0..columns {
                let height = self.height_at(x, z);
                let biome = self.biome_at(x, z, height);
                heights.push(height + self.ground_at(x, z));
                biomes.push(biome);
                colors.push(biome_color(biome, x, z));
                x += step;
            }
            z += step;
        }
        TerrainGrid {
            origin,
            step,
            columns,
            rows,
            heights,
            biomes,
            colors,
            patches: self.grid_patches(origin, step, columns, rows),
        }
    }

    /// The ground's fine patches (#1625) in the cells of a grid of `columns` × `rows` samples
    /// from `origin` every `step` units: none unless the grid lies on the ground's own lattice.
    /// A patch the grid does not hold whole is left out; patches lie near water, well inside
    /// the drawn terrain.
    #[must_use]
    pub fn grid_patches(
        &self,
        origin: [i32; 2],
        step: i32,
        columns: usize,
        rows: usize,
    ) -> Vec<mmorpg_core::TerrainPatch> {
        let Some(ground) = self.ground.as_ref() else {
            return Vec::new();
        };
        let shift = [0, 1].map(|axis| ground.origin[axis] - origin[axis]);
        if ground.step != step || shift.iter().any(|shift| shift % step != 0) {
            return Vec::new();
        }
        let size = [columns, rows];
        ground
            .patches
            .iter()
            .filter_map(|patch| {
                let cell =
                    [0, 1].map(|axis| i64::from(patch.cell[axis]) + i64::from(shift[axis] / step));
                let inside = (0..2).all(|axis| {
                    cell[axis] >= 0
                        && cell[axis] + i64::from(patch.cells[axis])
                            < i64::try_from(size[axis]).unwrap_or(0)
                });
                inside.then(|| mmorpg_core::TerrainPatch {
                    cell: cell.map(|value| u16::try_from(value).unwrap_or(0)),
                    ..patch.clone()
                })
            })
            .collect()
    }

    /// FNV-1a over every prop, road, water body and coarse samples of the
    /// terrain grid and the far ring: equal on every platform for the same
    /// scenery. It leaves out `content_revision`, so item, ability or quest
    /// edits that leave the vale unchanged do not move it (#487); callers
    /// check the revision on its own. The climbable surfaces are content too:
    /// they move the revision, not this hash.
    #[must_use]
    pub fn stable_hash(&self) -> u64 {
        let mut hash = FNV1A;
        let mut write = |bytes: &[u8]| hash = fnv1a(hash, bytes);
        for prop in &self.props {
            write(prop.kind.name().as_bytes());
            for value in prop.position.iter().chain(&prop.half_extents) {
                write(&value.to_be_bytes());
            }
            write(&prop.yaw.to_be_bytes());
            write(&prop.scale_permille.to_be_bytes());
            write(&prop.collider.map_or(u64::MAX, u64::from).to_be_bytes());
        }
        for road in &self.roads {
            write(road.name.as_bytes());
            write(&road.half_width.to_be_bytes());
            for point in road.points.iter().flatten() {
                write(&point.to_be_bytes());
            }
        }
        for water in &self.water {
            write(water.name.as_bytes());
            for value in water.centre.iter().chain(&water.radii) {
                write(&value.to_be_bytes());
            }
            write(&water.surface.to_be_bytes());
        }
        for patch in &self.surfaces {
            write(&patch.id.to_be_bytes());
            write(&[patch.kind.code()]);
            for value in patch.centre.iter().chain(&patch.radii) {
                write(&value.to_be_bytes());
            }
        }
        for grid in [self.terrain_grid(1_000), self.far_terrain_grid(6_000)] {
            for (height, color) in grid.heights.iter().zip(&grid.colors) {
                write(&height.to_be_bytes());
                write(color);
            }
        }
        hash
    }

    /// Units from `point` to the nearest road's edge; zero or less on a road.
    #[must_use]
    pub fn road_distance(&self, point: [i32; 2]) -> i64 {
        self.roads
            .iter()
            .map(|road| polyline_distance(point, &road.points) - i64::from(road.half_width))
            .min()
            .unwrap_or(i64::MAX)
    }

    /// Units from `point` to the nearest water's shore; zero inside water.
    #[must_use]
    pub fn water_distance(&self, point: [i32; 2]) -> i64 {
        self.water
            .iter()
            .map(|water| water.ellipse().distance(point))
            .min()
            .unwrap_or(i64::MAX)
    }

    /// [`Self::water_distance`] where it is below `limit` units, and `limit` elsewhere (#855): for
    /// callers that treat everything that far from water alike, at a fraction of the cost.
    #[must_use]
    pub fn water_distance_within(&self, point: [i32; 2], limit: i64) -> i64 {
        self.water
            .iter()
            .map(|water| water.ellipse().distance_within(point, limit))
            .min()
            .unwrap_or(i64::MAX)
    }

    /// Whether the physical ground around `(x, z)` rises more than 1 m per metre (45°) on
    /// either axis: a face no unit walks up.
    fn cliff_at(&self, x: i32, z: i32) -> bool {
        const REACH: i32 = 200;
        let rise = |a: i32, b: i32| (a - b).abs() > 2 * REACH;
        rise(self.ground_at(x + REACH, z), self.ground_at(x - REACH, z))
            || rise(self.ground_at(x, z + REACH), self.ground_at(x, z - REACH))
    }

    /// Biome of the region's designed land beyond the core (#816), from the land itself:
    /// water and shores, roads and fields, bare rock on cliffs, forest floor under the designed
    /// forests, damp hollows by the rivers and the marsh, high ground, and meadow broken into
    /// natural patches of rougher grass.
    fn designed_biome(&self, x: i32, z: i32) -> Biome {
        let point = [x, z];
        let river = self.land().river_distance(x, z);
        if !self.greyhaven_land() {
            // Another zone's lakes have irregular shores shaped in the ground inside their
            // ellipses (#2102): the bed is where the ground lies below the surface, the shore a
            // band just above it, whatever the ellipse says.
            let ground = self.ground_at(x, z);
            for lake in &self.water {
                if lake.ellipse().distance_within(point, 300) < 300 {
                    if ground < lake.surface {
                        return Biome::LakeBed;
                    }
                    if ground < lake.surface + 25 {
                        return Biome::Shore;
                    }
                }
            }
        }
        // Only lake beds and shores within 3 m read it (#855).
        let water = if self.greyhaven_land() {
            self.water_distance_within(point, 300)
        } else {
            i64::MAX
        };
        if water == 0 || river <= 0 {
            return Biome::LakeBed;
        }
        if water < 300 || river < 250 {
            return Biome::Shore;
        }
        if self.land().road_distance(x, z) <= i64::from(ROAD_HALF_WIDTH_UNITS) {
            return Biome::Road;
        }
        if self.farmland.iter().any(|field| field.distance(point) == 0) {
            return Biome::Farmland;
        }
        // A road's cut and fill banks are turf, not bare rock.
        if self.cliff_at(x, z) {
            return if self.land().road_distance(x, z) < 1_400 {
                Biome::Foothills
            } else {
                Biome::Rock
            };
        }
        // Broad patches over 90 m with a finer 25 m break-up.
        let patch = (3 * value_noise(SEED_TINT ^ 0x5157, x, z, 9_000)
            + value_noise(SEED_TINT ^ 0x5158, x, z, 2_500))
            / 4;
        // Forest floor under the closer forests; sparse trees stand in grass.
        if self
            .land()
            .forest_at(x, z)
            .is_some_and(|forest| forest.cover >= 30)
        {
            return Biome::Woods;
        }
        let damp = river < 2_500
            || self.greyhaven_land()
                && greyhaven_vale::marsh::WATERS
                    .iter()
                    .any(|water| water.distance_q10(x, z) < 1_500);
        if damp && patch > -300 {
            return Biome::Hollow;
        }
        let ground = i64::from(self.ground_at(x, z)) + patch * 3;
        if ground >= i64::from(HIGHLAND_LINE_UNITS) {
            return if patch > 500 {
                Biome::Rock
            } else {
                Biome::Highland
            };
        }
        if patch > 250 {
            Biome::Foothills
        } else {
            Biome::Meadow
        }
    }

    /// Biome of a terrain vertex whose relief is `height`.
    fn biome_at(&self, x: i32, z: i32, height: i32) -> Biome {
        let point = [x, z];
        if !self.land().inside_walls(x, z) {
            // Beyond the boundary walls: the region's surroundings by their height (#810).
            // Forest climbs the lower slopes in broad tongues, rock and snow crown the peaks.
            let surface = self.ground_at(x, z) + height;
            let tongue = value_noise(SEED_TINT ^ 0x7a11, x, z, 12_000) * 6;
            if let Some(horizon) = self.horizon() {
                // The atlas's sea bed and shore, and below the Crown's rock the zone's forest
                // up to about the tree line of its design (+110 m, #2096).
                let above_sea = i64::from(surface) - i64::from(horizon.sea_level);
                return match surface {
                    _ if above_sea < 0 => Biome::LakeBed,
                    _ if above_sea < 300 => Biome::Shore,
                    SNOW_LINE_UNITS.. => Biome::Snow,
                    ROCK_LINE_UNITS..SNOW_LINE_UNITS => Biome::Rock,
                    _ if i64::from(surface) + tongue < 13_000 => Biome::Woods,
                    _ => Biome::Foothills,
                };
            }
            return match surface {
                SNOW_LINE_UNITS.. => Biome::Snow,
                ROCK_LINE_UNITS..SNOW_LINE_UNITS => Biome::Rock,
                _ if self.cliff_at(x, z) => Biome::Rock,
                _ if i64::from(surface) + tongue >= i64::from(HIGHLAND_LINE_UNITS) / 2 => {
                    Biome::Woods
                }
                _ => Biome::Foothills,
            };
        }
        if self.land().beyond_core(x, z) > 0 {
            return self.designed_biome(x, z);
        }
        // Only lake beds and shores within 3 m read it (#855).
        let water = self.water_distance_within(point, 300);
        if water == 0 {
            return Biome::LakeBed;
        }
        if water < 300 {
            return Biome::Shore;
        }
        if self.road_distance(point) <= 0 {
            return Biome::Road;
        }
        if SPAWN_PLAZA.contains(x, z) && (-800..=800).contains(&x) && (1600..=2400).contains(&z) {
            return Biome::Plaza;
        }
        if let Some(painted) = paint::biome_at(x, z) {
            return painted;
        }
        // Bare rock on cliff faces too steep to walk (#423), such as the farm terrace's.
        if self.cliff_at(x, z) {
            return Biome::Rock;
        }
        if self.farmland.iter().any(|field| field.distance(point) == 0) {
            return Biome::Farmland;
        }
        // The cave's bare rock floor (#159).
        if greyhaven_vale::cave::GREYFANG.flattens(x, z) {
            return Biome::Rock;
        }
        match greyhaven_vale::footprint_at(x, z) {
            Some(greyhaven_vale::vale::WOLFRUN_WOODS) => Biome::Woods,
            Some(greyhaven_vale::vale::REDBRAND_HOLLOW) => Biome::Hollow,
            Some(greyhaven_vale::vale::OUTPOST) => Biome::Hub,
            Some(greyhaven_vale::marsh::MARSH_LAKE_WETLANDS) => Biome::Woods,
            _ => Biome::Meadow,
        }
    }
}

/// Vertex colour: the biome's base colour, tinted by seeded noise.
fn biome_color(biome: Biome, x: i32, z: i32) -> [u8; 3] {
    let base = biome.base_color();
    if !biome.tinted() {
        return base;
    }
    let tint = i32::try_from(value_noise(SEED_TINT, x, z, 700) / 128).unwrap_or(0);
    base.map(|channel| clamp_channel(i32::from(channel) + tint))
}

/// Packed dirt of every road surface.
pub const ROAD_COLOR: [u8; 3] = [164, 134, 92];
/// Trampled earth of the hub plaza.
pub const PLAZA_COLOR: [u8; 3] = [142, 126, 97];
/// The lake bed under the water surface.
pub const LAKE_BED_COLOR: [u8; 3] = [94, 90, 68];
/// Snow caps above [`SNOW_LINE_UNITS`].
pub const SNOW_COLOR: [u8; 3] = [238, 241, 245];

fn clamp_channel(value: i32) -> u8 {
    u8::try_from(value.clamp(0, 255)).unwrap_or(u8::MAX)
}

/// Chebyshev distance outside `bounds`, zero or negative inside.
fn beyond(x: i32, z: i32, bounds: XzBounds) -> i64 {
    let over = |value: i32, bounds: [i32; 2]| {
        (i64::from(bounds[0]) - i64::from(value)).max(i64::from(value) - i64::from(bounds[1]))
    };
    over(x, [bounds.min[0], bounds.max[0]]).max(over(z, [bounds.min[1], bounds.max[1]]))
}

/// Extra height of the distant ranges: zero on and inside the terrain
/// grid's edge, rising over [`FAR_RISE_UNITS`] to seeded massifs and crags.
fn distant_ranges(x: i32, z: i32) -> i64 {
    let outside = beyond(x, z, TERRAIN_BOUNDS);
    if outside <= 0 {
        return 0;
    }
    let rise = outside.min(FAR_RISE_UNITS) * 1024 / FAR_RISE_UNITS;
    let massif = (value_noise(SEED_MASSIF, x, z, 18_000) + 1024) / 2;
    let crags = value_noise(SEED_CRAGS, x, z, 6_000);
    let shape = 1_500 + massif * 6_500 / 1024 + crags * 1_500 / 1024;
    rise * shape.max(0) / 1024
}

/// Crags and gullies on the mountains beyond the boundary walls (#816): ridged noise at two
/// scales, up to 14 m high, growing from 40 m up the region's macro terrain and fading in
/// over the 20 m beyond the walls, so the slopes break into spurs and rock faces instead of
/// rising smooth.
fn mountain_crags(land: &Land, x: i32, z: i32) -> i64 {
    let macro_height = land.macro_height(x, z);
    let weight = ((i64::from(macro_height) - 4_000) * 1024 / 8_000).clamp(0, 1024);
    if weight == 0 {
        return 0;
    }
    let near_walls = [(-2_000, 0), (2_000, 0), (0, -2_000), (0, 2_000)]
        .iter()
        .filter(|(dx, dz)| land.inside_walls(x + dx, z + dz))
        .count();
    let weight = weight * i64::try_from(4 - near_walls).unwrap_or(0) / 4;
    let ridged = |seed: u64, cell: i32| 1024 - 2 * value_noise(seed, x, z, cell).abs();
    // Spurs stand out of the slope; they never cut below it.
    let crags =
        ((2 * ridged(SEED_CRAGS ^ 0x51, 3_500) + ridged(SEED_CRAGS ^ 0x52, 1_200)) / 3 + 1024) / 2;
    weight * crags * 1_400 / (1024 * 1024)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Shape {
    Rect(Rect),
    Segment([i32; 2], [i32; 2]),
    Ellipse(Ellipse),
}

/// Relief is exactly zero within `flat` units of the shape and returns to
/// full strength over the following `ramp` units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FlatFeature {
    shape: Shape,
    flat: i32,
    ramp: i32,
}

impl FlatFeature {
    fn distance(&self, point: [i32; 2]) -> i64 {
        match self.shape {
            Shape::Rect(rect) => rect.distance(point),
            Shape::Segment(a, b) => geometry::segment_distance(point, a, b),
            Shape::Ellipse(ellipse) => ellipse.distance(point),
        }
    }

    fn bounds(&self) -> Rect {
        let reach = self.flat + self.ramp;
        match self.shape {
            Shape::Rect(rect) => rect.expanded(reach),
            Shape::Segment(a, b) => Rect {
                min: [a[0].min(b[0]), a[1].min(b[1])],
                max: [a[0].max(b[0]), a[1].max(b[1])],
            }
            .expanded(reach),
            Shape::Ellipse(ellipse) => ellipse.bounds().expanded(reach),
        }
    }

    /// Relief strength in Q10: 0 on the flat core, 1024 beyond the ramp.
    fn strength(&self, point: [i32; 2]) -> i64 {
        let outside = self.distance(point) - i64::from(self.flat);
        (outside.max(0) * 1024 / i64::from(self.ramp.max(1))).min(1024)
    }
}

/// Flattening features bucketed on a coarse XZ grid.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Relief {
    features: Vec<FlatFeature>,
    buckets: BTreeMap<(i32, i32), Vec<usize>>,
    /// The land whose walls end the walkable relief and whose macro terrain carries the crags.
    land: LandRef,
    /// The zone's atlas horizon (#2102), which replaces the generic distant ranges beyond its
    /// ground; none for Greyhaven.
    horizon: Option<&'static Horizon>,
}

const RELIEF_BUCKET_UNITS: i32 = 2_000;

impl Relief {
    /// The relief of `land`, flat round `structures`, `roads`, `water` and the spawn `plaza`.
    fn new<'a>(
        land: &'static Land,
        structures: impl Iterator<Item = (&'a StaticCollider, PropKind)>,
        roads: &[Road],
        water: &[Water],
        plaza: Rect,
    ) -> Self {
        let mut features = Vec::new();
        for (collider, kind) in structures {
            let footprint = Rect::of_collider(collider);
            // Trunks get small flat patches; buildings a wider apron. Solid dressing (#577)
            // stands on the drawn surface like the scatter it replaced.
            if is_dressing(collider.id) {
                continue;
            }
            let (flat, ramp) = match kind {
                PropKind::Tree(_) => (30, 150),
                _ => (100, 300),
            };
            features.push(FlatFeature {
                shape: Shape::Rect(footprint),
                flat,
                ramp,
            });
        }
        for road in roads {
            for segment in road.points.windows(2) {
                features.push(FlatFeature {
                    shape: Shape::Segment(segment[0], segment[1]),
                    flat: road.half_width + 50,
                    ramp: 300,
                });
            }
        }
        features.push(FlatFeature {
            shape: Shape::Rect(plaza),
            flat: 100,
            ramp: 400,
        });
        for water in water {
            features.push(FlatFeature {
                shape: Shape::Ellipse(water.ellipse()),
                flat: 300,
                ramp: 300,
            });
        }
        let mut buckets: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (index, feature) in features.iter().enumerate() {
            let bounds = feature.bounds();
            let cell = |value: i32| value.div_euclid(RELIEF_BUCKET_UNITS);
            for cell_x in cell(bounds.min[0])..=cell(bounds.max[0]) {
                for cell_z in cell(bounds.min[1])..=cell(bounds.max[1]) {
                    buckets.entry((cell_x, cell_z)).or_default().push(index);
                }
            }
        }
        Self {
            features,
            buckets,
            land: LandRef(land),
            horizon: None,
        }
    }

    fn height_at(&self, x: i32, z: i32) -> i32 {
        let rolling =
            (3 * value_noise(SEED_ROLLING, x, z, 2_400) + value_noise(SEED_DETAIL, x, z, 700)) / 4;
        let walkable = rolling * i64::from(WALKABLE_RELIEF_UNITS) / 1024;
        // Beyond the boundary walls the region's own terrain carries the mountains (#810); the
        // distant ranges rise past the terrain grid.
        let land = self.land.0;
        let height = if !land.inside_walls(x, z) {
            // With an atlas horizon the far terrain is the atlas's (`Scenery::height_at`).
            let distant = if self.horizon.is_some() {
                0
            } else {
                distant_ranges(x, z)
            };
            (walkable + distant + mountain_crags(land, x, z)).min(i64::from(FAR_PEAK_UNITS))
        } else {
            let cell = (
                x.div_euclid(RELIEF_BUCKET_UNITS),
                z.div_euclid(RELIEF_BUCKET_UNITS),
            );
            let strength = self.buckets.get(&cell).map_or(1024, |indices| {
                indices
                    .iter()
                    .map(|&index| self.features[index].strength([x, z]))
                    .min()
                    .unwrap_or(1024)
            });
            walkable * strength / 1024
        };
        i32::try_from(height).unwrap_or(0)
    }
}

/// Collider footprints bucketed for decoration rejection.
struct Blockers {
    buckets: BTreeMap<(i32, i32), Vec<Rect>>,
}

impl Blockers {
    fn new<'a>(colliders: impl Iterator<Item = &'a StaticCollider>) -> Self {
        let mut buckets: BTreeMap<(i32, i32), Vec<Rect>> = BTreeMap::new();
        for collider in colliders {
            let rect = Rect::of_collider(collider);
            for cell in cells(rect) {
                buckets.entry(cell).or_default().push(rect);
            }
        }
        Self { buckets }
    }

    fn clear(&self, footprint: Rect) -> bool {
        cells(footprint).all(|cell| {
            self.buckets
                .get(&cell)
                .is_none_or(|rects| rects.iter().all(|rect| !rect.intersects(footprint)))
        })
    }
}

fn cells(rect: Rect) -> impl Iterator<Item = (i32, i32)> {
    let cell = |value: i32| value.div_euclid(RELIEF_BUCKET_UNITS);
    let (x0, x1) = (cell(rect.min[0]), cell(rect.max[0]));
    let (z0, z1) = (cell(rect.min[1]), cell(rect.max[1]));
    (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| (x, z)))
}

/// Base body half extents of decorative kinds at scale 1 000.
const fn base_half_extents(kind: PropKind) -> [i32; 3] {
    match kind {
        PropKind::GrassTuft => [20, 15, 20],
        PropKind::Flowers => [18, 12, 18],
        PropKind::Bush => [60, 45, 60],
        PropKind::Reeds => [12, 55, 12],
        PropKind::Tree(_) => [35, 250, 35],
        PropKind::CropRow => [2_090, 25, 30],
        _ => [50, 50, 50],
    }
}

/// Where a decoration may stand.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Ground {
    /// Off roads, the plaza and water.
    Open,
    /// Anywhere clear of colliders, including water (reeds, the dock).
    Shore,
}

struct Placer<'a> {
    scenery: &'a Scenery,
    blockers: &'a Blockers,
    props: &'a mut Vec<Prop>,
    roads: RoadBounds<'a>,
    /// The spawn plaza the open-ground scatter keeps off.
    plaza: Rect,
}

/// The scenery's roads with their bounds (#855): the scatter asks every candidate how near the
/// roads it lies, as does the presentation's ground per terrain sample, and a road whose box is
/// out of reach needs no segment measured.
pub struct RoadBounds<'a> {
    roads: Vec<(&'a Road, Rect)>,
}

impl<'a> RoadBounds<'a> {
    #[must_use]
    pub fn new(roads: &'a [Road]) -> Self {
        let roads = roads
            .iter()
            .filter_map(|road| {
                let first = *road.points.first()?;
                let bounds = road.points.iter().fold(
                    Rect {
                        min: first,
                        max: first,
                    },
                    |bounds, point| Rect {
                        min: [bounds.min[0].min(point[0]), bounds.min[1].min(point[1])],
                        max: [bounds.max[0].max(point[0]), bounds.max[1].max(point[1])],
                    },
                );
                Some((road, bounds))
            })
            .collect();
        Self { roads }
    }

    /// Whether `point` lies within `reach` units of a road's edge: exactly
    /// `Scenery::road_distance(point) <= reach`. The box is never farther than the road, so a
    /// box beyond reach rules its road out.
    #[must_use]
    pub fn within(&self, point: [i32; 2], reach: i64) -> bool {
        self.roads.iter().any(|(road, bounds)| {
            let limit = reach + i64::from(road.half_width);
            bounds.distance(point) <= limit && polyline_distance(point, &road.points) <= limit
        })
    }

    /// `Scenery::road_distance(point)` where it is below `limit`, and `limit` elsewhere: for
    /// callers that treat everything that far from a road alike.
    #[must_use]
    pub fn distance_within(&self, point: [i32; 2], limit: i64) -> i64 {
        self.roads
            .iter()
            .filter(|(road, bounds)| bounds.distance(point) - i64::from(road.half_width) < limit)
            .map(|(road, _)| polyline_distance(point, &road.points) - i64::from(road.half_width))
            .fold(limit, i64::min)
    }
}

impl Placer<'_> {
    /// Places a prop if it clears every collider (and, for open ground,
    /// roads, the plaza and water). Returns whether it was placed.
    fn place(
        &mut self,
        kind: PropKind,
        at: [i32; 2],
        yaw: u16,
        scale: u16,
        ground: Ground,
    ) -> bool {
        let half = base_half_extents(kind).map(|value| {
            i32::try_from(i64::from(value) * i64::from(scale) / 1_000).unwrap_or(i32::MAX)
        });
        let prop = Prop {
            kind,
            position: [at[0], self.scenery.ground_at(at[0], at[1]), at[1]],
            yaw,
            scale_permille: scale,
            collider: None,
            half_extents: half,
        };
        let footprint = prop.footprint();
        if !self.blockers.clear(footprint)
            // The scatter keeps off the basin rim's rock band (#1195); the farms' crop rows stay.
            || self.scenery.greyhaven
                && kind != PropKind::CropRow
                && greyhaven_vale::basin_rim::covers(footprint.min, footprint.max)
        {
            return false;
        }
        if ground == Ground::Open {
            let reach = i64::from(
                (footprint.max[0] - footprint.min[0]).max(footprint.max[1] - footprint.min[1]) / 2,
            );
            let point = [at[0], at[1]];
            if self.roads.within(point, reach)
                || self.scenery.water_distance(point) <= reach
                || self.plaza.intersects(footprint)
            {
                return false;
            }
        }
        self.props.push(prop);
        true
    }

    /// Crop rows. The solid hub, farm and lake dressing collides, so core places it (#577).
    fn fixed_props(&mut self) {
        // Crop rows every two metres across each fenced field: Millbrook's, then the
        // farmland's (#424).
        for field in fields() {
            let x = (field.min[0] + field.max[0]) / 2;
            let mut z = field.min[1] + 190;
            while z < field.max[1] - 100 {
                self.place(PropKind::CropRow, [x, z], 0, 1_000, Ground::Shore);
                z += 200;
            }
        }
    }

    /// Seeded vegetation and rocks, rejected against colliders and features.
    fn decorations(&mut self) {
        let mut rng = Rng::new(SEED_PROPS);
        // The original 240 m valley keeps its scatter exactly; the outer valley (#159)
        // scatters from its own seed afterwards.
        let half = ORIGINAL_HALF_EXTENT_UNITS - 100;
        let playable = XzBounds {
            min: [-half; 2],
            max: [half; 2],
        };
        let within = |rng: &mut Rng, bounds: XzBounds| {
            [
                rng.range(bounds.min[0], bounds.max[0]),
                rng.range(bounds.min[1], bounds.max[1]),
            ]
        };
        self.scatter(&mut rng, 2_400, 10_000, |rng| {
            let at = within(rng, playable);
            (FARMLAND.distance(at) > 0).then_some((PropKind::GrassTuft, at))
        });
        self.scatter(&mut rng, 700, 6_000, |rng| {
            let at = within(rng, playable);
            let meadow = !matches!(
                greyhaven_vale::footprint_at(at[0], at[1]),
                Some(greyhaven_vale::vale::WOLFRUN_WOODS | greyhaven_vale::vale::REDBRAND_HOLLOW)
            );
            (meadow && FARMLAND.distance(at) > 0).then_some((PropKind::Flowers, at))
        });
        let woods = greyhaven_vale::footprint(greyhaven_vale::vale::WOLFRUN_WOODS)
            .expect("the Wolfrun Woods have a footprint");
        self.scatter(&mut rng, 160, 2_000, |rng| {
            Some((PropKind::Bush, within(rng, woods)))
        });
        // The Redbrand Hollow's loose rocks collide, so core scatters them (#577).
        // Reeds ring the lake shore, partly standing in the shallow water.
        self.reeds(&mut rng, [LAKE.centre, LAKE.radii], 140, 1_000, [80, 1_300]);
        self.background_trees();
        self.ridge_scrub();
        self.hollow_scrub();
        self.marsh_decorations();
        self.region_ground_cover();
        self.region_undergrowth();
    }

    /// The decorations of a terrain zone without Greyhaven's Vale (#2082): the background forest
    /// beyond the walls, the designed land's ground cover and the forests' undergrowth.
    fn terrain_zone_decorations(&mut self) {
        self.background_trees();
        self.region_ground_cover();
        self.region_undergrowth();
    }

    /// Background forest on the slopes at least 4 m beyond the boundary walls, below the rock
    /// line (#424, #810). Its stream is independent of changes to the Vale's paths and local
    /// scatter.
    fn background_trees(&mut self) {
        let land = self.scenery.land();
        let taiga = land
            .design
            .forests
            .iter()
            .any(|forest| forest.species == greyhaven_vale::design::Species::Taiga);
        let mut rng = Rng::new(SEED_BACKGROUND_TREES);
        let beyond_walls = |at: [i32; 2]| {
            [(0, 0), (-400, 0), (400, 0), (0, -400), (0, 400)]
                .iter()
                .all(|(dx, dz)| !land.inside_walls(at[0] + dx, at[1] + dz))
        };
        let mut placed = 0;
        for _ in 0..30_000 {
            if placed == 1_800 {
                break;
            }
            let at = [
                rng.range(TERRAIN_BOUNDS.min[0] + 200, TERRAIN_BOUNDS.max[0] - 200),
                rng.range(TERRAIN_BOUNDS.min[1] + 200, TERRAIN_BOUNDS.max[1] - 200),
            ];
            let variant = match rng.next_u64() % 10 {
                0..=6 => TreeVariant::Pine,
                // A taiga zone's surroundings are conifer forest too (#2102).
                _ if taiga => TreeVariant::Pine,
                7..=8 => TreeVariant::Oak,
                _ => TreeVariant::Birch,
            };
            let yaw = u16::try_from(rng.next_u64() % 65_536).unwrap_or(0);
            let scale = u16::try_from(rng.range(800, 1_500)).unwrap_or(1_000);
            // Background foliage has no body. Keep its roots on supported drawn
            // ground, including the presentation relief beyond the playable boundary.
            let heights = [(0, 0), (-200, 0), (200, 0), (0, -200), (0, 200)]
                .map(|(dx, dz)| self.scenery.surface_at(at[0] + dx, at[1] + dz));
            let supported = heights.into_iter().max().unwrap_or(0)
                - heights.into_iter().min().unwrap_or(0)
                <= 300;
            if beyond_walls(at)
                && supported
                && heights[0] < ROCK_LINE_UNITS
                && self.place(PropKind::Tree(variant), at, yaw, scale, Ground::Shore)
            {
                placed += 1;
            }
        }
    }

    /// Patches of low scrub soften the rocky basin shoulders. This independent seed leaves
    /// existing scatter stable; bushes are foliage and never introduce solid client bodies.
    fn ridge_scrub(&mut self) {
        let mut rng = Rng::new(0x513_5c2b);
        let scenery = self.scenery;
        self.scatter(&mut rng, 180, 2400, |rng| {
            let at = [rng.range(-8500, 8500), rng.range(-9000, 11000)];
            let h = scenery.ground_at(at[0], at[1]);
            let away_from_village = at[0].abs() > 3700 || at[1] < -2000 || at[1] > 5800;
            let patch =
                ((at[0].div_euclid(1800) * 31 + at[1].div_euclid(1800) * 17).rem_euclid(7)) < 4;
            (away_from_village && (300..2600).contains(&h) && patch).then_some((PropKind::Bush, at))
        });
    }

    /// Low scrub at the camp's edges, clear of its central lane and tent approaches.
    fn hollow_scrub(&mut self) {
        let mut rng = Rng::new(0x0051_3ca0);
        self.scatter(&mut rng, 18, 600, |rng| {
            let at: [i32; 2] = [rng.range(-2000, 2000), rng.range(-10400, -7900)];
            (at[0].abs() > 700
                && [-9750, -9450, -8450]
                    .into_iter()
                    .all(|z| (at[1] - z).abs() > 220))
            .then_some((PropKind::Bush, at))
        });
    }

    /// Undergrowth in the region's designed forests and along their edges (#816): clumps of two
    /// to four bushes, foliage that never blocks, thicker under the trees than out in the open.
    fn region_undergrowth(&mut self) {
        let land = self.scenery.land();
        let design = land.design;
        let mut rng = Rng::new(0x554e_4445_5247_524f);
        for forest in &design.forests {
            // The taiga's undergrowth is young conifers, ferns and moss from its cover export
            // (#2102), not bushes.
            if forest.species == greyhaven_vale::design::Species::Taiga {
                continue;
            }
            let [min, max] = forest.bounds();
            let area = i64::from(max[0] - min[0]) * i64::from(max[1] - min[1]);
            // About one clump per 400 m² of the outline's bounds, kept where the forest grows
            // or within a few metres of its edge.
            let attempts = usize::try_from(area / 4_000_000).unwrap_or(0);
            for _ in 0..attempts {
                let centre = [rng.range(min[0], max[0]), rng.range(min[1], max[1])];
                let inside = land
                    .forest_at(centre[0], centre[1])
                    .is_some_and(|grows| grows.seed == forest.seed);
                let edge = !inside
                    && [(-600, 0), (600, 0), (0, -600), (0, 600)]
                        .iter()
                        .any(|(dx, dz)| {
                            land.forest_at(centre[0] + dx, centre[1] + dz)
                                .is_some_and(|grows| grows.seed == forest.seed)
                        });
                if !(inside || edge)
                    || (inside && forest.cover < 30 && !rng.next_u64().is_multiple_of(3))
                    || land.road_distance(centre[0], centre[1]) < 400
                    || land.river_distance(centre[0], centre[1]) < 300
                    || self.scenery.water_distance(centre) < 400
                    || !land.inside_walls(centre[0], centre[1])
                {
                    continue;
                }
                for _ in 0..2 + rng.next_u64() % 3 {
                    let at = [
                        centre[0] + rng.range(-220, 220),
                        centre[1] + rng.range(-220, 220),
                    ];
                    let yaw = u16::try_from(rng.next_u64() % 65_536).unwrap_or(0);
                    let scale = u16::try_from(rng.range(700, 1_400)).unwrap_or(1_000);
                    if land.inside_walls(at[0], at[1]) {
                        self.place(PropKind::Bush, at, yaw, scale, Ground::Open);
                    }
                }
            }
        }
    }

    /// Reeds round every marsh water, partly standing in it (#426).
    fn marsh_decorations(&mut self) {
        let mut rng = Rng::new(SEED_MARSH_PROPS);
        for water in greyhaven_vale::marsh::WATERS {
            // About one clump per 3 m of shore.
            let target = usize::try_from((water.radii[0] + water.radii[1]) / 100).unwrap_or(0);
            let shore = [water.centre, water.radii];
            self.reeds(&mut rng, shore, target, target * 6, [120, 1_400]);
        }
    }

    /// Up to `target` reeds in `tries` round the shore ellipse `[centre, radii]`, at most
    /// `farthest` beyond it and `largest` in scale.
    fn reeds(
        &mut self,
        rng: &mut Rng,
        [centre, radii]: [[i32; 2]; 2],
        target: usize,
        tries: usize,
        [farthest, largest]: [i32; 2],
    ) {
        let mut placed = 0;
        for _ in 0..tries {
            if placed == target {
                break;
            }
            let angle = u16::try_from(rng.next_u64() % 65_536).unwrap_or(0);
            let offset = rng.range(-200, farthest);
            let (sin, cos) = trig::direction(angle);
            let along = |radius: i32, unit: i32| {
                i32::try_from(
                    i64::from(radius + offset) * i64::from(unit) / i64::from(trig::TRIG_ONE),
                )
                .unwrap_or(0)
            };
            let at = [
                centre[0] + along(radii[0], sin),
                centre[1] + along(radii[1], cos),
            ];
            let yaw = angle.wrapping_mul(7);
            let scale = u16::try_from(rng.range(800, largest)).unwrap_or(1_000);
            if !self.roads.within(at, 50)
                && self.place(PropKind::Reeds, at, yaw, scale, Ground::Shore)
            {
                placed += 1;
            }
        }
    }

    /// Grass, flowers and scrub across the region beyond the original valley (#816), drawn from
    /// the land itself rather than from rectangles, in clumps of three to seven: flower drifts in
    /// the meadows, scrub on rough grass and the high ground, tussocks in the damp hollows and
    /// high patches, and nothing on roads, fields, rock or water.
    fn region_ground_cover(&mut self) {
        let mut rng = Rng::new(SEED_OUTER_PROPS);
        let land = self.scenery.land();
        let bounds = land.playable;
        let mut clumps = 0;
        for _ in 0..40_000 {
            if clumps == 1_100 {
                break;
            }
            let centre = [
                rng.range(bounds.min[0], bounds.max[0]),
                rng.range(bounds.min[1], bounds.max[1]),
            ];
            let original = centre[0].abs().max(centre[1].abs()) < ORIGINAL_HALF_EXTENT_UNITS
                && land.beyond_core(centre[0], centre[1]) <= 0;
            if original || !land.inside_walls(centre[0], centre[1]) {
                continue;
            }
            // Patches over about 40 m and drifts over about 20 m decide what grows, so cover
            // gathers in places instead of spreading evenly.
            let patch = value_noise(SEED_OUTER_PROPS ^ 0x50, centre[0], centre[1], 4_000);
            let drift = value_noise(SEED_OUTER_PROPS ^ 0x51, centre[0], centre[1], 2_200);
            let kind = match self.scenery.designed_biome(centre[0], centre[1]) {
                Biome::Meadow if drift > 300 => PropKind::Flowers,
                Biome::Meadow | Biome::Foothills if patch > 450 => PropKind::Bush,
                Biome::Foothills | Biome::Highland if drift > 350 => PropKind::Bush,
                Biome::Hollow | Biome::Highland if patch > 250 => PropKind::GrassTuft,
                _ => continue,
            };
            clumps += 1;
            for _ in 0..3 + rng.next_u64() % 5 {
                let at = [
                    centre[0] + rng.range(-250, 250),
                    centre[1] + rng.range(-250, 250),
                ];
                let yaw = u16::try_from(rng.next_u64() % 65_536).unwrap_or(0);
                let scale = u16::try_from(rng.range(700, 1_300)).unwrap_or(1_000);
                if land.inside_walls(at[0], at[1]) {
                    self.place(kind, at, yaw, scale, Ground::Open);
                }
            }
        }
    }

    /// Up to `target` props from at most `attempts` candidates.
    fn scatter(
        &mut self,
        rng: &mut Rng,
        target: usize,
        attempts: usize,
        mut candidate: impl FnMut(&mut Rng) -> Option<(PropKind, [i32; 2])>,
    ) {
        let mut placed = 0;
        for _ in 0..attempts {
            if placed == target {
                break;
            }
            let candidate = candidate(rng);
            let yaw = u16::try_from(rng.next_u64() % 65_536).unwrap_or(0);
            let scale = u16::try_from(rng.range(700, 1_300)).unwrap_or(1_000);
            if let Some((kind, at)) = candidate
                && self.scenery.land().inside_walls(at[0], at[1])
                && self.place(kind, at, yaw, scale, Ground::Open)
            {
                placed += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_footprints_bound_the_body() {
        let prop = Prop {
            kind: PropKind::Cart,
            position: [0, 0, 0],
            yaw: 0,
            scale_permille: 1_000,
            collider: None,
            half_extents: [100, 50, 20],
        };
        assert_eq!(prop.footprint(), Rect::around([0, 0], [100, 20]));
        let quarter = Prop {
            yaw: trig::YAW_QUARTER_TURN,
            ..prop
        };
        assert_eq!(quarter.footprint(), Rect::around([0, 0], [20, 100]));
        let eighth = Prop {
            yaw: trig::YAW_EIGHTH_TURN,
            ..prop
        };
        // (100 + 20) / √2 ≈ 84.9, rounded up.
        assert_eq!(eighth.footprint(), Rect::around([0, 0], [85, 85]));
    }

    /// The placer's road test answers exactly what `road_distance` does (#855), on and off the
    /// roads and far outside them.
    #[test]
    fn road_bounds_answer_like_road_distance() {
        mmorpg_greyhaven::install();
        let scenery = base_scenery();
        let roads = RoadBounds::new(&scenery.roads);
        let mut rng = Rng::new(855);
        for _ in 0..20_000 {
            let point = [rng.range(-40_000, 40_000), rng.range(-40_000, 40_000)];
            let reach = i64::from(rng.range(-200, 3_000));
            assert_eq!(
                roads.within(point, reach),
                scenery.road_distance(point) <= reach,
                "{point:?} within {reach}"
            );
            assert_eq!(
                roads.distance_within(point, reach),
                scenery.road_distance(point).min(reach),
                "{point:?} distance within {reach}"
            );
        }
        for road in &scenery.roads {
            for &point in &road.points {
                assert!(roads.within(point, 0), "{} at {point:?}", road.name);
            }
        }
    }

    #[test]
    fn lattice_hash_separates_coordinates() {
        use geometry::lattice_hash;
        assert_ne!(lattice_hash(1, 0, 1), lattice_hash(1, 1, 0));
        assert_ne!(lattice_hash(1, -1, 0), lattice_hash(1, 1, 0));
    }
}
