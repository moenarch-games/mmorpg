//! Farmland and Hamlets (#424, Atlas 5.1.85–5.1.86): the first major region beyond Greyhaven
//! Vale, a gentle agricultural plateau south of the Vale, about as large as the Vale itself
//! (416 m × 388 m). It stays in the Greyhaven zone; entity positions travel as full `i32` units,
//! so no zone boundary or loading step lies on the way.
//!
//! A farm road runs south past fenced fields to three hamlets of houses, farmhouses, barns, wells
//! and windmills, with a keep-style tower as the landmark beside the road halfway down. Hamlets,
//! fields and the tower stand on level ground. Like the Vale's, every height is sampled on the
//! terrain grid's 4 m lattice.

use super::{Road, ids, on_terrain};
use mmorpg_core::{AreaId, StaticCollider, XzBounds};

/// The region, out to the boundary walls.
pub const BOUNDS: XzBounds = XzBounds {
    min: [-20_800, 20_800],
    max: [20_800, 64_000],
};
/// Field interiors `(min, max)` inside their fences. Each is as wide as Millbrook's field
/// (45.8 m), so the same crop rows fill it.
pub const FIELDS: [([i32; 2], [i32; 2]); 11] = [
    // Either side of the road below the pass.
    ([-6_000, 26_400], [-1_420, 29_400]),
    ([5_000, 26_400], [9_580, 29_400]),
    // East of the road, north of the eastern hamlet's lane.
    ([5_000, 33_000], [9_580, 36_000]),
    ([5_000, 36_600], [9_580, 39_600]),
    // West of the western hamlet.
    ([-18_000, 30_800], [-13_420, 33_800]),
    ([-18_000, 34_400], [-13_420, 37_400]),
    // South of the eastern hamlet.
    ([8_000, 48_400], [12_580, 51_400]),
    ([13_400, 48_400], [17_980, 51_400]),
    // West of the southern hamlet, and across the road from it.
    ([-16_000, 52_000], [-11_420, 55_000]),
    ([-16_000, 55_600], [-11_420, 58_600]),
    ([5_000, 54_800], [9_580, 57_800]),
];

/// Level ground `(min, max)`: the hamlets, the tower's yard and (through [`FIELDS`]) the fields.
pub(super) const LEVEL: [([i32; 2], [i32; 2]); 4] = [
    // The western hamlet.
    ([-12_400, 30_400], [-5_600, 37_200]),
    // The eastern hamlet.
    ([9_600, 40_400], [16_400, 47_600]),
    // The southern hamlet.
    ([-9_600, 52_400], [-1_600, 58_400]),
    // The tower's yard.
    ([-400, 42_600], [2_400, 45_400]),
];

/// What a farmland structure looks like.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Building {
    House,
    Farmhouse,
    Barn,
    Windmill,
    Well,
    /// The keep-style landmark tower.
    Tower,
}

/// The hamlets' buildings and the landmark: `(kind, footprint min, footprint max, height)`.
pub const BUILDINGS: &[(Building, [i32; 2], [i32; 2], i32)] = &[
    // The western hamlet, along its lane's end.
    (Building::House, [-10_600, 31_800], [-9_800, 32_400], 500),
    (Building::House, [-10_600, 33_200], [-9_800, 33_800], 500),
    (Building::House, [-8_200, 32_000], [-7_400, 32_600], 500),
    (Building::Farmhouse, [-8_300, 33_600], [-7_500, 34_300], 500),
    (Building::Barn, [-11_400, 34_800], [-10_200, 36_400], 700),
    (Building::Well, [-8_500, 35_200], [-8_300, 35_400], 100),
    (Building::Windmill, [-7_600, 35_800], [-7_100, 36_300], 800),
    // The eastern hamlet, either side of its lane.
    (Building::House, [10_200, 40_800], [11_000, 41_400], 500),
    (Building::House, [11_600, 42_600], [12_400, 43_200], 500),
    (Building::House, [13_600, 43_400], [14_400, 44_000], 500),
    (Building::House, [13_600, 45_000], [14_400, 45_600], 500),
    (Building::Farmhouse, [11_600, 44_400], [12_400, 45_100], 500),
    (Building::Barn, [13_800, 40_400], [15_400, 41_600], 700),
    (Building::Well, [12_400, 46_000], [12_600, 46_200], 100),
    // The southern hamlet, south of its lane.
    (Building::House, [-3_800, 54_600], [-3_000, 55_200], 500),
    (Building::House, [-5_600, 52_800], [-4_800, 53_400], 500),
    (Building::Farmhouse, [-6_000, 54_600], [-5_200, 55_300], 500),
    (Building::Barn, [-8_800, 55_000], [-7_600, 56_600], 700),
    (Building::Windmill, [-4_600, 56_400], [-4_100, 56_900], 800),
    (Building::Well, [-6_900, 53_500], [-6_700, 53_700], 100),
    // The landmark: a keep-style tower, 6 m square and 18 m tall, west of the farm road.
    (Building::Tower, [800, 43_700], [1_400, 44_300], 1_800),
];

/// Fence footprints `(min, max)` round every field, 1.1 m high: a 4 m gate in the middle of
/// the side facing the farm road.
#[must_use]
pub fn fences() -> Vec<([i32; 2], [i32; 2])> {
    const GATE: i32 = 200;
    let mut fences = Vec::new();
    for (min, max) in FIELDS {
        // North and south run the whole length; west and east stand between them.
        fences.push(([min[0] - 20, min[1] - 20], [max[0] + 20, min[1]]));
        fences.push(([min[0] - 20, max[1]], [max[0] + 20, max[1] + 20]));
        let middle = (min[1] + max[1]) / 2 / 10 * 10;
        let road_side_east = max[0] < 2_800;
        for (x, gated) in [(min[0] - 20, !road_side_east), (max[0], road_side_east)] {
            if gated {
                fences.push(([x, min[1]], [x + 20, middle - GATE]));
                fences.push(([x, middle + GATE], [x + 20, max[1]]));
            } else {
                fences.push(([x, min[1]], [x + 20, max[1]]));
            }
        }
    }
    fences
}

/// The first major region beyond the Vale (#424).
pub const FARMLAND_AND_HAMLETS: AreaId = AreaId::new(11);

pub(super) const REGION: super::Region = super::Region {
    areas: AREAS,
    roads: ROADS,
    colliders,
};

/// The hamlets' buildings, the tower and the field fences; a walk-in cottage's (#847) walls and
/// furniture come with the settlements' instead of its house's box.
fn colliders() -> Vec<StaticCollider> {
    let buildings = BUILDINGS
        .iter()
        .map(|&(_, min, max, height)| (min, max, height));
    let fences = fences().into_iter().map(|(min, max)| (min, max, 110));
    (*ids::FARMLAND_BUILDINGS.start()..)
        .zip(buildings)
        .chain((*ids::FARMLAND_FENCES.start()..).zip(fences))
        .filter(|(id, _)| !super::cottages::is_house(*id))
        .map(|(id, (min, max, height))| on_terrain(id, min, max, height))
        .collect()
}

/// The farmland building a collider ID belongs to (#424).
#[must_use]
pub fn building(id: u32) -> Option<Building> {
    let index = id.checked_sub(*ids::FARMLAND_BUILDINGS.start())?;
    BUILDINGS
        .get(usize::try_from(index).ok()?)
        .map(|building| building.0)
}

/// The region's named area as `(id, name, half-open bounds)`.
pub const AREAS: &[(AreaId, &str, XzBounds)] =
    &[(FARMLAND_AND_HAMLETS, "Farmland and Hamlets", BOUNDS)];

/// The region's roads: the King's Road and the hamlets' lanes are designed with the region's
/// other roads (#816, [`super::design`]).
pub const ROADS: &[Road] = &[];
