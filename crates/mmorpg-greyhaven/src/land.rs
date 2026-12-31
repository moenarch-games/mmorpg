//! A terrain zone's land (#2082): its region (the outline its boundary wall follows and the atlas
//! terrain), its design (rivers, lakes, roads, forests, rock fields over the macro terrain) and
//! every road a collider keeps clear of. Greyhaven Vale ([`crate::greyhaven_vale::land`]) and
//! Isendale ([`crate::isendale::land`]) are both one, so the rules that grow a zone's forests,
//! boulders and boundary wall, and the questions scenery and the clients ask of designed ground
//! (inside the walls? how far from a river or a road? which forest grows here?), are answered
//! the same way for each from its own content. What one zone alone has (Greyhaven's hand-authored
//! heart, its settlements, the marsh) stays in its module and reaches this code only through
//! [`Land::beyond_core`] and the callers' own `keep_clear` tests.

use std::ops::RangeInclusive;

use mmorpg_core::rng::splitmix64;
use mmorpg_core::{StaticCollider, StaticMesh, Terrain, XzBounds, reach};

use crate::greyhaven_vale::design::{self, Design, Forest, LineIndex, RegionBody};
use crate::greyhaven_vale::region::Region;
use crate::greyhaven_vale::{Road, value_noise_q10};

/// No collider comes closer than this to a road centre line (2 m).
pub const ROAD_CLEARANCE_UNITS: i32 = 200;
/// Boundary walls stand 20 m above the ground (a jump peaks near 1.4 m) and reach as far below
/// it.
const WALL_HEIGHT: i32 = 2_000;
/// The longest stretch of boundary wall between two of its columns, so its faces follow the
/// ground, and the spans per wall piece: at most 40 m, so a piece's bounds hug the wall (#816).
const WALL_COLUMN_SPACING: i64 = 2_000;
const WALL_SPANS_PER_PIECE: usize = 2;

/// Collider IDs every terrain zone gives its land's parts, so clients tell them apart the same
/// way in each zone.
pub mod ids {
    use std::ops::RangeInclusive;

    pub const GROUND: u32 = 1;
    /// The boundary wall along the region's outline (#810): invisible mesh pieces in outline
    /// order, each over at most 40 m of it (#816).
    pub const BOUNDARY_WALLS: RangeInclusive<u32> = 9_000..=9_999;
    /// The designed forests' trunks (#816), in forest order …
    pub const REGION_TREES: RangeInclusive<u32> = 20_000..=39_999;
    /// … and the rock fields' boulders.
    pub const REGION_BOULDERS: RangeInclusive<u32> = 40_000..=41_999;
}

/// A terrain zone's land.
pub struct Land {
    pub region: &'static Region,
    pub design: &'static Design,
    /// Every road, in authoring order: the zone's own and its design's.
    roads: Vec<Road>,
    road_lines: LineIndex,
    /// Units beyond the zone's hand-authored core; [`i64::MAX`] everywhere in a zone without one.
    core: fn(i32, i32) -> i64,
    /// The rectangle round the outline.
    pub playable: XzBounds,
}

impl std::fmt::Debug for Land {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Land")
            .field("playable", &self.playable)
            .finish_non_exhaustive()
    }
}

/// No hand-authored core: every sample is designed land.
#[must_use]
pub const fn no_core(_: i32, _: i32) -> i64 {
    i64::MAX
}

impl Land {
    /// The land of `region` and `design`, with `roads` (the zone's roads, its design's among
    /// them), the distance `core` beyond its hand-authored core and the rectangle `playable`
    /// round its outline ([`Self::outline_bounds`] unless the zone authored its own).
    #[must_use]
    pub fn new(
        region: &'static Region,
        design: &'static Design,
        roads: Vec<Road>,
        core: fn(i32, i32) -> i64,
        playable: XzBounds,
    ) -> Self {
        let road_lines = LineIndex::new(roads.iter().map(|road| road.points), 4_000, 1_000);
        Self {
            region,
            design,
            roads,
            road_lines,
            core,
            playable,
        }
    }

    /// The bounds of `region`'s outline.
    #[must_use]
    pub fn outline_bounds(region: &Region) -> XzBounds {
        let [min, max] = design::polygon_bounds(&region.outline);
        XzBounds { min, max }
    }

    /// Whether `(x, z)` lies inside the boundary walls: the region's outline (#810).
    #[must_use]
    pub fn inside_walls(&self, x: i32, z: i32) -> bool {
        self.region.contains(x, z)
    }

    /// Units from `(x, z)` to the zone's hand-authored core: positive outside it, zero or less
    /// inside; [`i64::MAX`] in a zone without one.
    #[must_use]
    pub fn beyond_core(&self, x: i32, z: i32) -> i64 {
        (self.core)(x, z)
    }

    /// Every road, in authoring order.
    #[must_use]
    pub fn roads(&self) -> &[Road] {
        &self.roads
    }

    /// Units from `(x, z)` to the nearest road's centre line, as far as 10 m; `i64::MAX` beyond.
    #[must_use]
    pub fn road_distance(&self, x: i32, z: i32) -> i64 {
        self.road_lines
            .near(x, z)
            .iter()
            .map(|&index| design::polyline_distance(self.roads[index].points, x, z).0)
            .min()
            .unwrap_or(i64::MAX)
    }

    /// Units from `(x, z)` to the nearest designed river's channel edge.
    #[must_use]
    pub fn river_distance(&self, x: i32, z: i32) -> i64 {
        self.design.river_distance(x, z)
    }

    /// The first designed forest that grows at `(x, z)`.
    #[must_use]
    pub fn forest_at(&self, x: i32, z: i32) -> Option<&'static Forest> {
        self.design.forest_at(x, z)
    }

    /// The design's macro terrain height at `(x, z)`.
    #[must_use]
    pub fn macro_height(&self, x: i32, z: i32) -> i32 {
        self.design.macro_height(x, z)
    }

    /// Whether `collider` is one of the land's trunks or boulders, and which.
    #[must_use]
    pub fn region_body(&self, collider: &StaticCollider) -> Option<RegionBody> {
        let [x, _, z] = collider.position;
        if ids::REGION_TREES.contains(&collider.id) {
            Some(RegionBody::Trunk(
                self.forest_at(x, z).map(|forest| forest.species),
            ))
        } else if ids::REGION_BOULDERS.contains(&collider.id) {
            Some(RegionBody::Boulder)
        } else {
            None
        }
    }

    /// Whether a collider's footprint keeps [`ROAD_CLEARANCE_UNITS`] from every road.
    #[must_use]
    pub fn clear_of_roads(&self, collider: &StaticCollider) -> bool {
        let min = [
            collider.position[0] - collider.half_extents[0],
            collider.position[2] - collider.half_extents[2],
        ];
        let max = [
            collider.position[0] + collider.half_extents[0],
            collider.position[2] + collider.half_extents[2],
        ];
        self.roads.iter().all(|road| {
            road.points
                .windows(2)
                .all(|segment| segment_clears_rectangle(segment[0], segment[1], min, max))
        })
    }

    /// The designed forests' trunks (#816): on a jittered grid of each forest's spacing inside its
    /// outline, thinned to its cover and opened into natural glades by noise, inside the walls,
    /// beyond the core and clear of the roads and the waters, and wherever `keep_clear` says no
    /// further trunk may stand (structures, posts, the zone's own waters). `trunk` makes the
    /// collider of a trunk of half width `half` at `(x, z)`; `fits` says whether a made trunk
    /// may stay. They take [`ids::REGION_TREES`] in forest order.
    pub fn forest_trunks(
        &self,
        keep_clear: impl Fn(i32, i32) -> bool,
        trunk: impl Fn(u32, i32, i32, i32) -> StaticCollider,
        fits: impl Fn(&StaticCollider) -> bool,
    ) -> Vec<StaticCollider> {
        let mut trees = Vec::new();
        let mut next_id = *ids::REGION_TREES.start();
        for forest in &self.design.forests {
            let [min, max] = forest.bounds();
            let spacing = forest.spacing;
            // Anywhere in its cell but its outer 0.6 m, so the trunks never line up in rows.
            let margin = 60;
            let span = (spacing - 2 * margin).max(1);
            for row in 0..=(max[1] - min[1]) / spacing {
                for column in 0..=(max[0] - min[0]) / spacing {
                    let cell =
                        (u64::from(row.unsigned_abs()) << 32) | u64::from(column.unsigned_abs());
                    let hash = splitmix64(forest.seed ^ cell);
                    let jitter = |shift: u32| (hash >> shift) as i32 & 0xffff;
                    let x = min[0] + column * spacing + margin + jitter(8) % span;
                    let z = min[1] + row * spacing + margin + jitter(24) % span;
                    // Cover clumps: from 40 % to 160 % of the forest's over about 25 m.
                    let clump =
                        value_noise_q10(i64::from(x), i64::from(z), 2_500, forest.seed ^ 0xc1);
                    let cover = i64::from(forest.cover) * (410 + clump * 1_230 / 1_024) / 1_024;
                    if i64::try_from(hash % 100).unwrap_or(0) >= cover
                        || self.forest_at(x, z).map(|grows| grows.seed) != Some(forest.seed)
                        || self.beyond_core(x, z) <= 0
                        || [(0, 0), (-400, 0), (400, 0), (0, -400), (0, 400)]
                            .iter()
                            .any(|(dx, dz)| !self.inside_walls(x + dx, z + dz))
                        || self.design.river_distance(x, z) < 400
                        || self.design.in_lake(x, z, 600)
                        || keep_clear(x, z)
                    {
                        continue;
                    }
                    let half = 30 + jitter(40) % 16;
                    let collider = trunk(next_id, x, z, half);
                    if !self.clear_of_roads(&collider) || !fits(&collider) {
                        continue;
                    }
                    assert!(
                        ids::REGION_TREES.contains(&next_id),
                        "the region's forests exceed their reserved tree identities"
                    );
                    trees.push(collider);
                    next_id += 1;
                }
            }
        }
        trees
    }

    /// The rock fields' boulders (#816): one per kept cell of each field's spacing, inside its
    /// outline, 1.2 m to 2.8 m across and half as tall, resting on `terrain`; inside the walls,
    /// beyond the core, clear of the roads, the waters, every footprint `[min, max]` of
    /// `blockers` and of each other, and wherever `keep_clear` says. They take
    /// [`ids::REGION_BOULDERS`] in field order.
    pub fn rock_field_boulders(
        &self,
        terrain: &Terrain,
        blockers: impl Iterator<Item = ([i32; 2], [i32; 2])>,
        keep_clear: impl Fn(i32, i32) -> bool,
    ) -> Vec<StaticCollider> {
        /// Footprints `(min, max)` bucketed on a 20 m grid.
        type Footprints = std::collections::BTreeMap<(i32, i32), Vec<([i32; 2], [i32; 2])>>;
        const BUCKET: i32 = 2_000;
        let mut buckets = Footprints::new();
        let block = |min: [i32; 2], max: [i32; 2], buckets: &mut Footprints| {
            for bx in (min[0] - 200).div_euclid(BUCKET)..=(max[0] + 200).div_euclid(BUCKET) {
                for bz in (min[1] - 200).div_euclid(BUCKET)..=(max[1] + 200).div_euclid(BUCKET) {
                    buckets.entry((bx, bz)).or_default().push((min, max));
                }
            }
        };
        for (min, max) in blockers {
            block(min, max, &mut buckets);
        }
        let mut boulders = Vec::new();
        let mut next_id = *ids::REGION_BOULDERS.start();
        for field in &self.design.rockfields {
            let [min, max] = design::polygon_bounds(&field.polygon);
            let spacing = field.spacing;
            for row in 0..=(max[1] - min[1]) / spacing {
                for column in 0..=(max[0] - min[0]) / spacing {
                    let cell =
                        (u64::from(row.unsigned_abs()) << 32) | u64::from(column.unsigned_abs());
                    let hash = splitmix64(field.seed ^ cell);
                    let jitter = |shift: u32| (hash >> shift) as i32 & 0xffff;
                    let x = min[0] + 150 + jitter(8) % (spacing - 300).max(1);
                    let z = min[1] + 150 + jitter(24) % (spacing - 300).max(1);
                    let half = 60 + jitter(40) % 81;
                    let (lo, hi) = ([x - half, z - half], [x + half, z + half]);
                    let near_other = buckets
                        .get(&(x.div_euclid(BUCKET), z.div_euclid(BUCKET)))
                        .is_some_and(|others| {
                            others.iter().any(|(min, max)| {
                                lo[0] < max[0] + 150
                                    && hi[0] > min[0] - 150
                                    && lo[1] < max[1] + 150
                                    && hi[1] > min[1] - 150
                            })
                        });
                    if hash % 100 >= u64::from(field.cover)
                        || !design::polygon_contains(&field.polygon, x, z)
                        || self.beyond_core(x, z) <= 0
                        || [(0, 0), (-500, 0), (500, 0), (0, -500), (0, 500)]
                            .iter()
                            .any(|(dx, dz)| !self.inside_walls(x + dx, z + dz))
                        || self.design.river_distance(x, z) < 600
                        || self.design.in_lake(x, z, 800)
                        || keep_clear(x, z)
                        || near_other
                    {
                        continue;
                    }
                    let base = footing_on(terrain, lo, hi);
                    let collider = StaticCollider {
                        id: next_id,
                        position: [x, base + half / 2, z],
                        half_extents: [half, half / 2, half],
                    };
                    if !self.clear_of_roads(&collider) {
                        continue;
                    }
                    assert!(
                        ids::REGION_BOULDERS.contains(&next_id),
                        "the region's rock fields exceed their reserved identities"
                    );
                    block(lo, hi, &mut buckets);
                    boulders.push(collider);
                    next_id += 1;
                }
            }
        }
        boulders
    }

    /// The boundary wall along the region's outline (#810) on `terrain`: invisible upright faces
    /// from [`WALL_HEIGHT`] below the ground to as far above it, solid from both sides, in pieces
    /// of [`WALL_SPANS_PER_PIECE`] spans so each piece's bounds stay near the outline. They take
    /// `identities` in outline order.
    #[must_use]
    pub fn boundary_walls(
        &self,
        terrain: &Terrain,
        identities: RangeInclusive<u32>,
    ) -> Vec<StaticMesh> {
        let outline = &self.region.outline;
        // The wall's columns all round the outline, at most [`WALL_COLUMN_SPACING`] apart …
        let mut all = Vec::new();
        for index in 0..outline.len() {
            let (a, b) = (outline[index], outline[(index + 1) % outline.len()]);
            let length = i64::from(b[0] - a[0])
                .abs()
                .max(i64::from(b[1] - a[1]).abs());
            let steps = ((length + WALL_COLUMN_SPACING - 1) / WALL_COLUMN_SPACING).max(1);
            for step in 0..steps {
                let along = |from: i32, to: i32| {
                    from + i32::try_from(i64::from(to - from) * step / steps).unwrap_or(0)
                };
                all.push([along(a[0], b[0]), along(a[1], b[1])]);
            }
        }
        all.push(outline[0]);
        // … in pieces of [`WALL_SPANS_PER_PIECE`] spans, so each piece's bounds hug the wall.
        let mut walls = Vec::new();
        for (id, start) in identities.zip((0..all.len() - 1).step_by(WALL_SPANS_PER_PIECE)) {
            let columns = &all[start..=(start + WALL_SPANS_PER_PIECE).min(all.len() - 1)];
            let anchor = columns[0];
            let mut vertices = Vec::with_capacity(columns.len() * 2);
            for point in columns {
                let ground = terrain.height_at(point[0], point[1]);
                let local = [point[0] - anchor[0], point[1] - anchor[1]];
                vertices.push([local[0], ground - WALL_HEIGHT, local[1]]);
                vertices.push([local[0], ground + WALL_HEIGHT, local[1]]);
            }
            let mut triangles = Vec::with_capacity(columns.len() * 4);
            for column in 0..u32::try_from(columns.len() - 1).unwrap_or(0) {
                let [low, high, next_low, next_high] =
                    [2 * column, 2 * column + 1, 2 * column + 2, 2 * column + 3];
                // Both windings, so the face is solid from either side.
                triangles.extend([
                    [low, high, next_high],
                    [low, next_high, next_low],
                    [low, next_high, high],
                    [low, next_low, next_high],
                ]);
            }
            walls.push(StaticMesh {
                id,
                position: [anchor[0], 0, anchor[1]],
                vertices,
                triangles,
            });
        }
        assert!(
            walls.len() * WALL_SPANS_PER_PIECE >= all.len() - 1,
            "the boundary wall needs more identities than it reserves"
        );
        walls
    }
}

/// Where a footprint `[min, max]` rests on `terrain`: on level ground at its height, on a slope
/// at its lowest corner, sunk 0.3 m so nothing floats.
#[must_use]
pub fn footing_on(terrain: &Terrain, min: [i32; 2], max: [i32; 2]) -> i32 {
    let corners = [min, [max[0], min[1]], max, [min[0], max[1]]]
        .map(|corner| terrain.height_at(corner[0], corner[1]));
    let lowest = corners.into_iter().min().unwrap_or(0);
    if corners.iter().all(|&height| height == lowest) {
        lowest
    } else {
        lowest - 30
    }
}

/// Exact integer test that segment `a–b` stays at least the road clearance away from the closed
/// rectangle `[min, max]`. For a segment that does not cross the rectangle, the closest pair
/// involves a segment endpoint or a rectangle corner.
fn segment_clears_rectangle(a: [i32; 2], b: [i32; 2], min: [i32; 2], max: [i32; 2]) -> bool {
    // A segment whose bounding box is a clearance or more from the rectangle on either axis is at
    // least that far from it: the exact test below never answers otherwise, so most segments skip
    // its 128-bit arithmetic.
    let gap = |low: i32, high: i32, axis: usize| {
        let (lo, hi) = (i64::from(low.min(high)), i64::from(low.max(high)));
        (i64::from(min[axis]) - hi).max(lo - i64::from(max[axis]))
    };
    let clearance = i64::from(ROAD_CLEARANCE_UNITS);
    if gap(a[0], b[0], 0) >= clearance || gap(a[1], b[1], 1) >= clearance {
        return true;
    }
    let corners = [min, [max[0], min[1]], max, [min[0], max[1]]];
    for edge in 0..4 {
        if segments_intersect(a, b, corners[edge], corners[(edge + 1) % 4]) {
            return false;
        }
    }
    let clearance_squared = u128::from(ROAD_CLEARANCE_UNITS.unsigned_abs()).pow(2);
    let clear = |squared: u128| squared >= clearance_squared;
    clear(reach::box_distance_squared(a, min, max))
        && clear(reach::box_distance_squared(b, min, max))
        && corners
            .iter()
            .all(|&corner| clear(reach::segment_distance_squared(corner, a, b)))
}

fn segments_intersect(a: [i32; 2], b: [i32; 2], c: [i32; 2], d: [i32; 2]) -> bool {
    fn orientation(p: [i32; 2], q: [i32; 2], r: [i32; 2]) -> i128 {
        let value = (i128::from(q[0]) - i128::from(p[0])) * (i128::from(r[1]) - i128::from(p[1]))
            - (i128::from(q[1]) - i128::from(p[1])) * (i128::from(r[0]) - i128::from(p[0]));
        value.signum()
    }
    fn on_segment(p: [i32; 2], q: [i32; 2], r: [i32; 2]) -> bool {
        (p[0].min(r[0])..=p[0].max(r[0])).contains(&q[0])
            && (p[1].min(r[1])..=p[1].max(r[1])).contains(&q[1])
    }
    let (o1, o2) = (orientation(a, b, c), orientation(a, b, d));
    let (o3, o4) = (orientation(c, d, a), orientation(c, d, b));
    (o1 != o2 && o3 != o4)
        || (o1 == 0 && on_segment(a, c, b))
        || (o2 == 0 && on_segment(a, d, b))
        || (o3 == 0 && on_segment(c, a, d))
        || (o4 == 0 && on_segment(c, b, d))
}
