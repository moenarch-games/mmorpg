//! Greyhaven's trees, rocks and bushes from asset-tooling's `greyhaven-nature` bundle (#49,
//! #596).
//!
//! Every scenery tree, every bush and every rock that is not climbing rock becomes one placed
//! bundle entry: oaks and birches the broadleaf, pines the conifer, bushes a hashed pick of the
//! three bushes, rocks one of the three rocks. A collider rock's entry is the one its zone
//! collider collides as ([`mmorpg_core::RockShape`]), fitted into the collider's box exactly
//! like the proxy, so the drawn rock and its collision agree. Bushes stay walk-through foliage
//! (#577). Each placement's turn, pick, lean and tint come from one integer hash of its collider
//! or position (#1675): trees and bushes turn freely, a collider rock by quarter turns that keep
//! it in its box, a loose rounded rock freely with a little lean and a loose flat one along the
//! slope's contour. While a client does not draw the bundle, the static scene draws the
//! procedural trees and bushes ([`crate::Kit::Nature`] fallback groups) and rocks ([`crate::Kit::Limestone`]).
//!
//! Greyhaven's placements are world dressing (#683): [`compose_all`] composes them offline
//! (`examples/export-nature-dressing.rs`) into `content/greyhaven/dressing/nature.json`, and the
//! clients read that committed data. The colliders stay core's, unchanged.
//!
//! The shared [`Lods`] ([`crate::lod`]) picks each placement's level of detail from the
//! bundle's `lodSelection` metadata and cross-fades every switch. Presentation only.
use mmorpg_core::{Grip, RockShape, UNITS_PER_METRE, rng::splitmix64};
use mmorpg_scenery::{Prop, PropKind, Scenery, TerrainGrid, TreeVariant};

use crate::{
    Cull, Kit,
    geometry::matrix,
    geometry::metres,
    geometry::{compose, rx, ry, rz, scale, translate},
    lod::TINTS,
    world_dressing,
};

pub const BROADLEAF: &str = "greyhaven.nature.tree.broadleaf";
pub const CONIFER: &str = "greyhaven.nature.tree.conifer";
/// The round, spreading and upright bushes (#596).
pub const BUSHES: [&str; 3] = [
    "greyhaven.nature.bush.1",
    "greyhaven.nature.bush.2",
    "greyhaven.nature.bush.3",
];
/// Each bush's authored footprint (width, height, depth; metres), as the descriptor gives it.
pub const BUSH_SIZES: [[f64; 3]; 3] = [[1.4, 1.0, 1.3], [1.7, 0.85, 1.4], [1.1, 1.3, 1.0]];
/// The `limestone-rocks` block drawn for each rock proxy (asset-tooling#536), with its body's
/// half width, height and half depth in metres. Its origin is on the ground, under the body.
pub const LIMESTONE_ROCKS: [(&str, [f64; 3]); 3] = [
    ("limestone-rocks.kit.block-1", [1.9, 2.2, 1.5]),
    ("limestone-rocks.kit.block-2", [1.4, 1.4, 1.1]),
    ("limestone-rocks.kit.block-3", [0.95, 0.9, 0.8]),
];
/// The entries the limestone kit draws: the rocks' blocks and the brook sink's larger pieces
/// ([`crate::river`]).
pub const LIMESTONE_ENTRIES: [&str; 6] = [
    LIMESTONE_ROCKS[0].0,
    LIMESTONE_ROCKS[1].0,
    LIMESTONE_ROCKS[2].0,
    "limestone-rocks.kit.outcrop-1",
    "limestone-rocks.kit.outcrop-2",
    "limestone-rocks.kit.ledge",
];
/// The bundle's entries, sorted.
pub const ENTRIES: [&str; 8] = [
    BUSHES[0],
    BUSHES[1],
    BUSHES[2],
    "greyhaven.nature.rock.1",
    "greyhaven.nature.rock.2",
    "greyhaven.nature.rock.3",
    BROADLEAF,
    CONIFER,
];

pub use crate::lod::{Lods, Placement, Shown};

/// Whether the bundle draws `p` (the procedural model is its fallback): every tree and bush,
/// and every rock that is not climbing rock, whose worn handholds (#512) stay on the
/// procedural rock.
#[must_use]
pub fn draws(s: &Scenery, p: &Prop) -> bool {
    match p.kind {
        PropKind::Tree(_) | PropKind::Bush => true,
        PropKind::Rock(_) => !p
            .collider
            .and_then(|id| s.climbing().collider(id))
            .is_some_and(|grip| grip == Grip::Rock),
        _ => false,
    }
}

/// A placement's presentation variation (#1675): one integer hash of the prop's stable identity,
/// its collider or, without one, its position in units, so every client and every export
/// derives the same turn, pick and tint, and neighbours share none of them more often than
/// chance. The linear `(|x| · k + |z|) mod 3` picks this replaces drew diagonal stripes of one
/// bush, and the collider trees all faced one way.
#[derive(Clone, Copy, Debug)]
struct Variation(u64);

/// Salts of the two identities, so a collider ID and a packed position never share a hash, and
/// neither shares bits with the scenery's own picks from the same IDs (a tree's species).
const COLLIDER_SALT: u64 = 0x6e61_7475_7265_0001;
const POSITION_SALT: u64 = 0x6e61_7475_7265_0002;

impl Variation {
    fn of(p: &Prop) -> Self {
        Self(p.collider.map_or_else(
            || {
                let [x, _, z] = p.position;
                splitmix64(POSITION_SALT ^ ((u64::from(x as u32) << 32) | u64::from(z as u32)))
            },
            |id| splitmix64(COLLIDER_SALT ^ u64::from(id)),
        ))
    }

    /// A continuous turn, 65 536 per turn.
    const fn yaw(self) -> u16 {
        (self.0 >> 48) as u16
    }

    /// An index below `n`.
    fn pick(self, n: usize) -> usize {
        ((((self.0 >> 16) & 0xffff_ffff) * n as u64) >> 32) as usize
    }

    /// One of [`TINTS`].
    fn tint(self) -> i8 {
        TINTS[(((self.0 & 0xffff) * TINTS.len() as u64) >> 16) as usize]
    }

    /// An independent value in `[-1, 1)` for `lane`.
    fn signed(self, lane: u64) -> f64 {
        let bits = splitmix64(self.0 ^ lane) >> 11;
        bits as f64 / (1u64 << 52) as f64 - 1.
    }
}

/// A rounded loose rock's largest lean either way, about each of its own axes (radians).
const ROUNDED_TILT: f64 = 6. * std::f64::consts::PI / 180.;
/// How far a flat rock's turn strays from the contour (radians).
const FLAT_JITTER: f64 = 8. * std::f64::consts::PI / 180.;
/// A loose rock drawn lower than this share of its narrower width is a flat one.
const FLAT_RATIO: f64 = 0.6;
/// Ground steeper than this (rise over run) turns a flat rock along its contour.
const SLOPED: f64 = 0.05;

/// Radians as 65 536ths of a turn.
fn steps(radians: f64) -> i32 {
    (radians / std::f64::consts::TAU * 65_536.).round() as i32
}

/// A loose rock's turn and lean (#1675): a flat one lies with its long side along the slope's
/// contour, as a slab settles; a rounded one turns freely and leans a little. Returns the turn,
/// the lean and how far its foot sinks so the leaned rim shows no gap.
fn loose_rock(
    g: &TerrainGrid,
    v: Variation,
    [x, z]: [f64; 2],
    [hx, height, hz]: [f64; 3],
) -> (u16, [i16; 2], f64) {
    let flat = height < FLAT_RATIO * 2. * hx.min(hz);
    if flat {
        let slope = [
            (crate::terrain::surface(g, x + 1., z) - crate::terrain::surface(g, x - 1., z)) / 2.,
            (crate::terrain::surface(g, x, z + 1.) - crate::terrain::surface(g, x, z - 1.)) / 2.,
        ];
        if slope[0].hypot(slope[1]) > SLOPED {
            // The contour runs across the fall line; the long side lies along it, either way round.
            let contour = [-slope[1], slope[0]];
            // `ry(a)` carries local +X to (cos a, -sin a) and local +Z to (sin a, cos a).
            let along = if hx >= hz {
                (-contour[1]).atan2(contour[0])
            } else {
                contour[0].atan2(contour[1])
            };
            let flip = if v.pick(2) == 1 {
                std::f64::consts::PI
            } else {
                0.
            };
            let yaw = along + flip + v.signed(1) * FLAT_JITTER;
            return (steps(yaw).rem_euclid(65_536) as u16, [0, 0], 0.);
        }
        return (v.yaw(), [0, 0], 0.);
    }
    let lean = [v.signed(2), v.signed(3)].map(|unit| unit * ROUNDED_TILT);
    let sink = hx.max(hz) * lean[0].hypot(lean[1]).sin();
    (v.yaw(), lean.map(|radians| steps(radians) as i16), sink)
}

/// The rock `p` is drawn as: its collider's proxy, or for a rock without one, a hashed pick.
fn rock_shape(s: &Scenery, p: &Prop, v: Variation) -> RockShape {
    p.collider
        .and_then(|id| s.rock(id))
        .unwrap_or_else(|| RockShape {
            proxy: u8::try_from(v.pick(LIMESTONE_ROCKS.len())).unwrap_or(0),
            quarters: 0,
        })
}

/// One tree, bush or rock the bundle draws, as the offline export composes it (#683): its
/// entry, foot (metres), turn, per-axis scale and distance class.
#[derive(Clone, Debug, PartialEq)]
pub struct Composed {
    /// Persistent dressing ID: `nature:<collider>`, or `nature:<x>:<z>` for a prop without one.
    pub id: String,
    pub entry: &'static str,
    pub at: [f64; 3],
    pub yaw: u16,
    /// A loose rounded rock's lean about its own X then Z axis, 65 536 per turn (#1675).
    pub tilt: [i16; 2],
    pub scale: [f64; 3],
    pub cull: Cull,
    /// Colour variation in percent, one of [`TINTS`] (#1675).
    pub tint: i8,
}

impl Composed {
    /// The placement as committed world dressing: units and thousandths.
    #[must_use]
    pub fn placed(&self) -> world_dressing::Placed {
        world_dressing::Placed {
            id: self.id.clone(),
            asset: self.entry.to_owned(),
            position: self
                .at
                .map(|metres| (metres * f64::from(UNITS_PER_METRE)).round() as i32),
            yaw: self.yaw,
            scale: self.scale.map(|s| (s * 1_000.).round() as u16),
            collider: None,
            grip: None,
            fallback_collider: None,
            wear: 0,
            ground_detail: false,
            cull: Some(self.cull),
            tilt: self.tilt,
            tint: self.tint,
        }
    }

    fn placement(&self) -> Placement {
        let [x, y, z] = self.at;
        let [sx, sy, sz] = self.scale;
        let turn = |steps: f64| steps / 65_536. * std::f64::consts::TAU;
        let [pitch, roll] = self.tilt.map(|steps| turn(f64::from(steps)));
        Placement {
            entry: self.entry,
            model: matrix(compose(&[
                translate(x, y, z),
                ry(turn(f64::from(self.yaw))),
                rx(pitch),
                rz(roll),
                scale(sx, sy, sz),
            ])),
            scale: sx.max(sy).max(sz),
            cull: self.cull,
            tint: self.tint,
        }
    }
}

/// `p` on `s` (drawn terrain `g`), when the bundle draws it.
fn composed(s: &Scenery, g: &TerrainGrid, p: &Prop) -> Option<Composed> {
    if !draws(s, p) {
        return None;
    }
    let x = metres(p.position[0]);
    let z = metres(p.position[2]);
    let seed = crate::props::seed(p);
    let v = Variation::of(p);
    // Trees and bushes turn freely (#1675): a tree's trunk collider is its axis-aligned
    // footprint box, which a round trunk turned about its own axis stays inside.
    let (entry, y, yaw, tilt, size, cull) = match p.kind {
        PropKind::Tree(variant) => {
            let background = p.collider.is_none();
            // Fitted to the procedural tree's height: about 7.5 m in the woods.
            let grow = if background {
                f64::from(p.scale_permille) / 1000.
            } else {
                0.85 + seed * 0.4
            };
            let (entry, size) = match variant {
                TreeVariant::Pine => (CONIFER, 0.86 * grow),
                TreeVariant::Oak | TreeVariant::Birch => (BROADLEAF, 0.8 * grow),
            };
            // Mature trees rise above young growth while their trunk footprint stays put.
            // The bundle's leafy crown is foliage; the existing core trunk owns collision.
            let height = size * (1.15 + seed * 0.45);
            let cull = if background { Cull::Always } else { Cull::Far };
            (
                entry,
                crate::terrain::surface(g, x, z),
                v.yaw(),
                [0, 0],
                [size, height, size],
                cull,
            )
        }
        PropKind::Bush => {
            // A hashed pick of the three, scaled uniformly to the procedural bush's volume (its
            // half extents: about 1.2 × 0.9 × 1.2 m at scale 1), so each keeps its own shape.
            let pick = v.pick(BUSHES.len());
            let [w, h, d] = BUSH_SIZES[pick];
            let [hx, hy, hz] = p.half_extents.map(metres);
            let size = ((2. * hx / w) * (2. * hy / h) * (2. * hz / d)).cbrt();
            // Sunk a little, so a slope shows no gap under the rim.
            (
                BUSHES[pick],
                crate::terrain::surface(g, x, z) - 0.06 * size,
                v.yaw(),
                [0, 0],
                [size; 3],
                Cull::Mid,
            )
        }
        PropKind::Rock(_) => {
            let shape = rock_shape(s, p, v);
            let [hx, hy, hz] = p.half_extents.map(metres);
            let (entry, [body_x, body_height, body_z]) = LIMESTONE_ROCKS[usize::from(shape.proxy)];
            // Fitted to the collider's box, which the drawn rock fills; physics keeps its proxy.
            let fit = [hx / body_x, 2. * hy / body_height, hz / body_z];
            // A collider rock stands on its body's bottom, where its proxy collides, and fills
            // its box: turned a hashed number of quarter turns with its fit's X and Z swapped
            // on an odd one, it still fills the same box, so the drawn rock and its collision
            // agree. A free turn or lean would carry its corners out of the box.
            if p.collider.is_some() {
                let quarters = v.pick(4);
                let [fx, fy, fz] = fit;
                (
                    entry,
                    metres(p.position[1]),
                    p.yaw.wrapping_add(16_384 * quarters as u16),
                    [0, 0],
                    if quarters % 2 == 1 {
                        [hz / body_x, fy, hx / body_z]
                    } else {
                        [fx, fy, fz]
                    },
                    Cull::Always,
                )
            } else {
                let (yaw, tilt, sink) = loose_rock(g, v, [x, z], [hx, 2. * hy, hz]);
                (
                    entry,
                    crate::terrain::surface(g, x, z) - sink,
                    yaw,
                    tilt,
                    fit,
                    Cull::Mid,
                )
            }
        }
        _ => return None,
    };
    let id = p.collider.map_or_else(
        || format!("nature:{}:{}", p.position[0], p.position[2]),
        |collider| format!("nature:{collider}"),
    );
    Some(Composed {
        id,
        entry,
        at: [x, y, z],
        yaw,
        tilt,
        scale: size,
        cull,
        tint: v.tint(),
    })
}

/// Every tree, bush and rock the bundle draws on `s`, in prop order, composed from the scenery's
/// props. Offline only (`examples/export-nature-dressing.rs`): the clients read Greyhaven's
/// committed result, `content/greyhaven/dressing/nature.json`, through [`placements`].
#[must_use]
pub fn compose_all(s: &Scenery) -> Vec<Composed> {
    let g = s.terrain_grid(crate::TERRAIN_STEP_UNITS);
    s.props.iter().filter_map(|p| composed(s, &g, p)).collect()
}

/// Every placed tree, bush and rock the bundle draws on `s`: Greyhaven's committed world
/// dressing (#683), in file order. A zone without dressing still composes its props.
#[must_use]
pub fn placements(s: &Scenery) -> Vec<Placement> {
    if s.greyhaven() {
        world_dressing::placements_of(s, &[Kit::Nature, Kit::Limestone])
    } else {
        compose_all(s).iter().map(Composed::placement).collect()
    }
}

pub use crate::lod::EntryLods;

/// Where a tree leaves its `default` and `lod1` levels, as a projected screen size (#615).
///
/// The bundle's descriptor keeps both levels out to 90 m and 300 m, far enough that the woods
/// spend almost 80 % of their triangles on trees, on a frame budget they miss. These switch
/// points replace the descriptor's for the trees alone: at the game's 50° field of view an
/// average tree keeps `default` to about 40 m and `lod1` to about 80 m (130 px at 1080p), then
/// draws the chain's leaf-card level of about 1,000 triangles (`cards`, asset-tooling#999), which
/// keeps the canopy's cards and outline where the older `lod2` shell had none, so trees can leave
/// `lod1` early. Bushes and rocks keep the descriptor's distances (asset-tooling#534).
pub const TREE_MIN_SCREEN_SIZES: [f64; 2] = [0.35, 0.12];

/// Every entry's levels from the bundle's `nature-descriptor` attachment JSON ([`crate::lod`]),
/// with the trees' switch points replaced by [`TREE_MIN_SCREEN_SIZES`].
///
/// # Errors
///
/// For malformed JSON or levels of detail.
pub fn descriptor_lods(json: &str) -> Result<Vec<EntryLods>, String> {
    let value =
        serde_json::from_str(json).map_err(|error| format!("nature descriptor: {error}"))?;
    let mut entries = crate::lod::descriptor_lods(&value)?;
    for entry in &mut entries {
        if entry.entry == BROADLEAF || entry.entry == CONIFER {
            for ((_, min), size) in entry.levels.iter_mut().zip(TREE_MIN_SCREEN_SIZES) {
                *min = size;
            }
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of the nature and limestone kits' placements the terrain refinements add as
    /// dressing (#1598: Greyhaven ground 4's sink is framed with the limestone kit's blocks):
    /// authored, not composed from the scenery, and placed after the committed files' own.
    fn added_by_refinements() -> usize {
        mmorpg_greyhaven::greyhaven_vale::world_changes::dressing_sources()
            .flat_map(|source| world_dressing::parse(&[source]).unwrap())
            .filter(|placed| matches!(placed.kit(), Some(Kit::Nature | Kit::Limestone)))
            .count()
    }

    #[test]
    fn every_tree_bush_and_unclimbable_rock_is_placed() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let placements = placements(&scenery);
        let drawn: Vec<_> = scenery
            .props
            .iter()
            .filter(|p| draws(&scenery, p))
            .collect();
        // The refinements' added limestone follows the composed placements (#1598).
        assert_eq!(placements.len(), drawn.len() + added_by_refinements());
        assert!(drawn.iter().any(|p| matches!(p.kind, PropKind::Rock(_))));
        let mut hulls = 0;
        for (prop, placement) in drawn.iter().zip(&placements) {
            if let Some(shape) = prop.collider.and_then(|id| scenery.rock(id)) {
                assert_eq!(placement.entry, LIMESTONE_ROCKS[usize::from(shape.proxy)].0);
                hulls += 1;
            }
        }
        assert!(
            hulls > 300,
            "the loose rocks collide as their drawn rock: {hulls}"
        );
        // Every bush is one of the three bushes, each picked often, all walk-through.
        let bushes: Vec<_> = drawn
            .iter()
            .zip(&placements)
            .filter(|(prop, _)| prop.kind == PropKind::Bush)
            .collect();
        assert!(bushes.iter().all(|(prop, _)| prop.collider.is_none()));
        for entry in BUSHES {
            let picked = bushes.iter().filter(|(_, p)| p.entry == entry).count();
            assert!(picked * 5 > bushes.len(), "{entry}: {picked}");
        }
    }

    #[test]
    fn the_committed_dressing_is_the_composed_nature() {
        mmorpg_greyhaven::install();
        // Regenerate with `examples/export-nature-dressing.rs` when the scenery's props move.
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let composed = compose_all(&scenery);
        let committed: Vec<_> = world_dressing::committed()
            .iter()
            .filter(|placed| matches!(placed.kit(), Some(Kit::Nature | Kit::Limestone)))
            .collect();
        // The refinements' added limestone follows the composed placements (#1598).
        assert_eq!(committed.len(), composed.len() + added_by_refinements());
        let drawn = placements(&scenery);
        for ((placed, composed), drawn) in committed.iter().zip(&composed).zip(&drawn) {
            assert_eq!(**placed, composed.placed());
            // Only the data's centimetres and thousandths separate the drawn rock or tree from
            // the composed one.
            let exact = composed.placement();
            assert_eq!((drawn.entry, drawn.cull), (exact.entry, exact.cull));
            assert!((drawn.scale - exact.scale).abs() < 1e-3, "{}", placed.id);
            for (a, b) in drawn.model.iter().zip(exact.model) {
                assert!((a - b).abs() < 0.02, "{}", placed.id);
            }
        }
    }

    /// Each placement of `entries` with its nearest neighbour of the same entry within 20 m.
    fn nearest_pairs<'a>(
        composed: &'a [Composed],
        same: impl Fn(&Composed, &Composed) -> bool,
        entries: &[&str],
    ) -> Vec<(&'a Composed, &'a Composed)> {
        const CELL: f64 = 10.;
        let cell = |c: &Composed| {
            [
                (c.at[0] / CELL).floor() as i64,
                (c.at[2] / CELL).floor() as i64,
            ]
        };
        let chosen: Vec<_> = composed
            .iter()
            .filter(|c| entries.contains(&c.entry))
            .collect();
        let mut grid = std::collections::HashMap::<[i64; 2], Vec<&Composed>>::new();
        for c in &chosen {
            grid.entry(cell(c)).or_default().push(c);
        }
        let distance = |a: &Composed, b: &Composed| (a.at[0] - b.at[0]).hypot(a.at[2] - b.at[2]);
        chosen
            .iter()
            .filter_map(|a| {
                let [cx, cz] = cell(a);
                (-2..=2)
                    .flat_map(|dx| (-2..=2).map(move |dz| [cx + dx, cz + dz]))
                    .filter_map(|key| grid.get(&key))
                    .flatten()
                    .filter(|b| !std::ptr::eq(**b, *a) && same(a, b))
                    .map(|b| (distance(a, b), *b))
                    .filter(|(d, _)| *d < 2. * CELL)
                    .min_by(|x, y| x.0.total_cmp(&y.0))
                    .map(|(_, b)| (*a, b))
            })
            .collect()
    }

    /// Neighbouring trees and bushes of one mesh share their turn within 5° no more often than
    /// chance, and neighbouring bushes their pick (#1675): before, 12,620 of 14,420 trees faced
    /// one way and the bush pick drew diagonal stripes.
    #[test]
    fn neighbours_vary_no_less_than_chance() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let composed = compose_all(&scenery);
        let same_mesh = |a: &Composed, b: &Composed| a.entry == b.entry;
        // Two independent uniform turns lie within 5° of each other 10 / 360 of the time.
        let chance = 10. / 360.;
        for (label, entries) in [("trees", &[BROADLEAF, CONIFER][..]), ("bushes", &BUSHES)] {
            let pairs = nearest_pairs(&composed, same_mesh, entries);
            assert!(pairs.len() > 1_000, "{label}: {} pairs", pairs.len());
            let close = pairs
                .iter()
                .filter(|(a, b)| {
                    let apart = a.yaw.wrapping_sub(b.yaw).min(b.yaw.wrapping_sub(a.yaw));
                    f64::from(apart) / 65_536. * 360. < 5.
                })
                .count();
            let share = close as f64 / pairs.len() as f64;
            assert!(
                share < 1.5 * chance,
                "{label}: {close} of {} nearest neighbours turned within 5°",
                pairs.len()
            );
        }
        // Each bush's nearest bush is the same one no more often than three even picks would be.
        let pairs = nearest_pairs(&composed, |_, _| true, &BUSHES);
        let same = pairs.iter().filter(|(a, b)| a.entry == b.entry).count();
        let share = same as f64 / pairs.len() as f64;
        assert!(share < 1. / 3. + 0.03, "{same} of {} bushes", pairs.len());
        // Every tint is taken; the collider rocks take every quarter turn, and none leans.
        for tint in TINTS {
            assert!(composed.iter().filter(|c| c.tint == tint).count() * 5 > composed.len());
        }
        let rocks: Vec<_> = composed
            .iter()
            .filter(|c| c.entry.starts_with("limestone-rocks") && c.cull == Cull::Always)
            .collect();
        for quarter in 0..4 {
            let turned = rocks.iter().filter(|c| c.yaw / 16_384 == quarter).count();
            assert!(turned * 6 > rocks.len(), "{turned} of {}", rocks.len());
        }
        assert!(rocks.iter().all(|c| c.tilt == [0, 0]));
    }

    /// A loose flat rock lies along a slope's contour and a rounded one leans a little, sunk so
    /// its rim shows no gap (#1675). Greyhaven's nature rocks all collide, so its export takes
    /// neither; a zone composing loose rocks does.
    #[test]
    fn loose_rocks_lie_along_the_slope_or_lean() {
        // Rising 2 m every 10 m toward +X: the contour runs along Z.
        let grid = TerrainGrid {
            origin: [-1_000, -1_000],
            step: 1_000,
            columns: 3,
            rows: 3,
            heights: (0..9).map(|i| (i % 3) * 200).collect(),
            biomes: Vec::new(),
            colors: Vec::new(),
            patches: Vec::new(),
        };
        for seed in 0..64 {
            let v = Variation(splitmix64(seed));
            // Long in X, low: its X axis turns onto the contour, within the jitter.
            let (yaw, tilt, sink) = loose_rock(&grid, v, [0., 0.], [1., 0.4, 0.5]);
            let angle = f64::from(yaw) / 65_536. * std::f64::consts::TAU;
            assert!(
                angle.cos().abs() < (FLAT_JITTER + 0.01).sin(),
                "{seed}: {yaw}"
            );
            assert_eq!((tilt, sink), ([0, 0], 0.));
            // Rounded: a lean within its bound, and a sink to match.
            let (_, tilt, sink) = loose_rock(&grid, v, [0., 0.], [0.6, 1., 0.6]);
            let bound = steps(ROUNDED_TILT);
            assert!(tilt.iter().all(|t| i32::from(t.abs()) <= bound), "{tilt:?}");
            assert!((0. ..0.6 * 0.15).contains(&sink), "{sink}");
        }
    }

    #[test]
    fn the_descriptor_parses_its_lod_levels() {
        let json = r#"{"lodSelection":{"metric":"projected-bounding-sphere-height-fraction"},
          "assets":[{"key":"k","lods":{"boundingSphere":{"center":[0,1,0],"radius":2},
          "levels":[{"variant":"default","minScreenSize":0.3},{"variant":"lod1","minScreenSize":0}]}}]}"#;
        let lods = descriptor_lods(json).unwrap();
        assert_eq!(
            lods[0].levels,
            [("default".into(), 0.3), ("lod1".into(), 0.)]
        );
        assert_eq!(lods[0].radius, 2.);
    }

    #[test]
    fn only_the_trees_take_the_nearer_switch_points() {
        let json = format!(
            r#"{{"lodSelection":{{"metric":"projected-bounding-sphere-height-fraction"}},"assets":[
              {{"key":"{BROADLEAF}","lods":{{"boundingSphere":{{"center":[0,1,0],"radius":2}},"levels":[
                {{"variant":"default","minScreenSize":0.11}},{{"variant":"lod1","minScreenSize":0.03}},
                {{"variant":"lod2","minScreenSize":0}}]}}}},
              {{"key":"{}","lods":{{"boundingSphere":{{"center":[0,1,0],"radius":1}},"levels":[
                {{"variant":"default","minScreenSize":0.08}},{{"variant":"lod1","minScreenSize":0}}]}}}}]}}"#,
            BUSHES[0]
        );
        let lods = descriptor_lods(&json).unwrap();
        let sizes = |index: usize| -> Vec<f64> { lods[index].levels.iter().map(|l| l.1).collect() };
        assert_eq!(
            sizes(0),
            [TREE_MIN_SCREEN_SIZES[0], TREE_MIN_SCREEN_SIZES[1], 0.]
        );
        assert_eq!(sizes(1), [0.08, 0.]);
    }
}
