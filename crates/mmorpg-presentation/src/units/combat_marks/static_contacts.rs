use std::collections::{BTreeMap, BTreeSet};

use mmorpg_core::{
    StaticCollider, Terrain, ZoneContent,
    physics::{BodyId, RigidBody, Vec3i, World},
    trace::PlacedTrace,
};
use mmorpg_scenery::{PropKind, Scenery};

use super::{MAX_SEGMENTS, Surface, V, Work};

const TILE: i32 = 800;
type Tile = [i32; 2];

struct Window {
    lo: Tile,
    hi: Tile,
    world: World,
}

/// Index authored bounds once. Keep only the exact collision bodies in the blade's
/// current tile window (normally one tile); do not build a second zone physics world.
pub(super) struct StaticContacts {
    tiles: BTreeMap<Tile, Vec<usize>>,
    broad: Vec<usize>,
    materials: BTreeMap<BodyId, Surface>,
    ground: Option<BodyId>,
    window: Option<Window>,
}

impl StaticContacts {
    pub(super) fn new(content: &ZoneContent, scenery: &Scenery) -> Self {
        let ground = content.definition().authored_floor();
        let mut tiles = BTreeMap::<Tile, Vec<usize>>::new();
        let mut broad = Vec::new();
        for (index, c) in content.definition().colliders().iter().enumerate() {
            if Some(BodyId(u64::from(c.id))) == ground {
                continue;
            }
            let (lo, hi) = bounds(c);
            if (hi[0] - lo[0] + 1) * (hi[1] - lo[1] + 1) > 64 {
                broad.push(index);
                continue;
            }
            for x in lo[0]..=hi[0] {
                for z in lo[1]..=hi[1] {
                    tiles.entry([x, z]).or_default().push(index);
                }
            }
        }
        let materials = scenery
            .props
            .iter()
            .filter_map(|prop| {
                let id = BodyId(u64::from(prop.collider?));
                let surface = match prop.kind {
                    PropKind::Rock(_)
                    | PropKind::Cliff
                    | PropKind::Waystone
                    | PropKind::Gravestone
                    | PropKind::GrayboxWall
                    | PropKind::Well
                    | PropKind::Keep => Surface::Stone,
                    PropKind::Tree(_)
                    | PropKind::Fence
                    | PropKind::PalisadeSegment
                    | PropKind::Crate
                    | PropKind::Barrel
                    | PropKind::Signpost
                    | PropKind::Dock => Surface::Wood,
                    _ => return None,
                };
                Some((id, surface))
            })
            .collect();
        Self {
            tiles,
            broad,
            materials,
            ground,
            window: None,
        }
    }

    pub(super) fn prepare(
        &mut self,
        trace: &PlacedTrace,
        content: &ZoneContent,
        work: &mut Work,
    ) -> Option<()> {
        let mut points = trace.segments.iter().take(MAX_SEGMENTS).flatten();
        let start = *points.next()?;
        let (mut lo, mut hi) = ([start[0], start[2]], [start[0], start[2]]);
        for &[x, _, z] in points {
            for (i, v) in [x, z].into_iter().enumerate() {
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
        let pad = trace.radius.max(1);
        let lo = lo.map(|v| (v - pad).div_euclid(TILE));
        let hi = hi.map(|v| (v + pad).div_euclid(TILE));
        if self
            .window
            .as_ref()
            .is_some_and(|window| (0..2).all(|i| window.lo[i] <= lo[i] && window.hi[i] >= hi[i]))
        {
            return Some(());
        }
        let colliders = content.definition().colliders();
        let mut candidates = BTreeSet::new();
        for x in lo[0]..=hi[0] {
            for z in lo[1]..=hi[1] {
                if let Some(tile) = self.tiles.get(&[x, z]) {
                    candidates.extend(tile);
                }
            }
        }
        for &index in &self.broad {
            let (min, max) = bounds(&colliders[index]);
            if (0..2).all(|i| min[i] <= hi[i] && max[i] >= lo[i]) {
                candidates.insert(index);
            }
        }
        let mut world = World::new(Vec3i::ZERO);
        for index in candidates {
            work.static_bodies_built += 1;
            world
                .add_body(mmorpg_core::authored_collider(content, &colliders[index]).ok()?)
                .ok()?;
        }
        if let Some(ground) = self.ground {
            world.add_body(RigidBody::floor(ground, 0)).ok()?;
            if let Some(terrain) = content.definition().terrain() {
                let t = patch(terrain, lo, hi);
                work.terrain_samples_built = t.heights.len();
                world.set_query_terrain(ground, t);
            }
        }
        self.window = Some(Window { lo, hi, world });
        Some(())
    }

    pub(super) fn world(&self) -> Option<&World> {
        self.window.as_ref().map(|window| &window.world)
    }

    pub(super) fn material(&self, id: BodyId, point: V) -> Option<Surface> {
        if self.ground == Some(id) {
            Some(Surface::Earth)
        } else if id == BodyId(65_183)
            // The authored smith bench packs the anvil, its bucket and rack into one
            // static collider. Only the anvil's local footprint and upper surface are metal.
            && (24.23..=24.92).contains(&point[0])
            && (0.32..=0.81).contains(&point[1])
            && (-4.08..=-3.52).contains(&point[2])
        {
            Some(Surface::Metal)
        } else {
            self.materials.get(&id).copied()
        }
    }
}

fn bounds(c: &StaticCollider) -> (Tile, Tile) {
    let edge =
        |sign: i32| [0, 2].map(|i| (c.position[i] + sign * c.half_extents[i]).div_euclid(TILE));
    (edge(-1_i32), edge(1))
}

/// Keep one surrounding cell, too, so cells meeting a below-zero terrain basin
/// still receive exactly the same boundary treatment as the whole heightfield.
fn patch(terrain: &Terrain, lo: Tile, hi: Tile) -> Terrain {
    let axis = |i: usize, n: u16| {
        let cell = |tile: i32| (tile * TILE - terrain.origin[i]).div_euclid(terrain.step);
        let last = i32::from(n) - 1;
        let start = (cell(lo[i]) - 1).clamp(0, last - 1);
        let end = (cell(hi[i] + 1) + 2).clamp(start + 1, last);
        (start, end)
    };
    let (left, right) = axis(0, terrain.columns);
    let (top, bottom) = axis(1, terrain.rows);
    let heights = (top..=bottom)
        .flat_map(|z| {
            let stride = i32::from(terrain.columns);
            (left..=right).filter_map(move |x| {
                usize::try_from(z * stride + x)
                    .ok()
                    .and_then(|i| terrain.heights.get(i).copied())
            })
        })
        .collect();
    Terrain {
        origin: [
            terrain.origin[0] + left * terrain.step,
            terrain.origin[1] + top * terrain.step,
        ],
        step: terrain.step,
        columns: u16::try_from(right - left + 1).unwrap_or(2),
        rows: u16::try_from(bottom - top + 1).unwrap_or(2),
        heights,
    }
}
