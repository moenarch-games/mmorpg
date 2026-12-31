//! Textured ground layers for the terrain (#525).
//!
//! The terrain is one opaque grass mesh with masked overlay meshes on top, one per [`Layer`]
//! over the whole terrain (so a layer costs one draw however large): forest floor, scree,
//! mud, sand, worn paths and exposed rock. Each overlay vertex carries the layer's weight as
//! its vertex colour alpha, derived from the scenery's biomes, slope, water and roads, with
//! seeded noise breaking up the edges. The clients draw an overlay alpha-masked
//! ([`MASK_CUTOFF`]) with the layer's material from asset-tooling's `greyhaven-terrain`
//! bundle, whose base colour alpha is `0.5 + 0.5 × height`: a texel shows once
//! `weight × alpha` reaches the cut-off, so high texels (stones, tufts) poke through first and
//! every transition is a height blend rather than a fade. Vertex colours carry the
//! art-directed palette; the clients divide the textures by their mean colour, so a texture
//! adds detail around the palette instead of replacing it. Without the bundle the same meshes
//! draw flat in their vertex colours, masked at half weight: the explicit fallback.
//!
//! The UVs are world metres over [`Layer::tile_metres`], so they run on across tiles. The
//! clients read them hex-tiled with macro variation, as the bundle's `terrain-descriptor`
//! declares each layer's `sampling` (#1676, render-engine#263): the repeat no longer shows as a
//! lattice from afar, while the palette, the weights and the masks stay as they are.
//!
//! Overlays cast no shadows: a masked caster is cut by its material's alpha alone, without the
//! vertex alpha, so an overlay would shadow the ground under its invisible parts. Its material
//! alpha is [`OVERLAY_ALPHA`], below the cut-off, and its vertex alpha the weight divided by it,
//! so the main pass still cuts at `weight × height alpha` while every shadow texel is cut away.
use crate::colour::{mix, rgb, shade};
use crate::geometry::{Geometry, V, cross, dot, metres, metres_of, norm, overlaps, sub};
use crate::terrain::{SampleNormals, ground_biomes, height, noise, surface};
use mmorpg_greyhaven::greyhaven_vale::brook;
use mmorpg_scenery::{Biome, Scenery, TerrainGrid};
use std::collections::BTreeMap;
use std::f64::consts::TAU;

/// The asset-tooling bundle the layers' materials come from; entry `<BUNDLE>.<layer>`.
pub const BUNDLE: &str = "greyhaven.terrain";
/// Where `scripts/fetch-bundles.sh` places [`BUNDLE`] under `web/public`.
pub const BUNDLE_DIR: &str = "scenery/greyhaven.terrain";
/// An overlay texel shows where vertex alpha × base colour alpha reaches this.
pub const MASK_CUTOFF: f32 = 0.5;
/// An overlay material's base colour alpha; its vertex alpha is its weight over this.
pub const OVERLAY_ALPHA: f32 = 0.25;

/// One ground material, in draw order: later overlays cover earlier ones.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize, serde::Serialize,
)]
pub enum Layer {
    Grass,
    Forest,
    Gravel,
    Mud,
    Sand,
    Path,
    Rock,
}

impl Layer {
    pub const ALL: [Self; 7] = [
        Self::Grass,
        Self::Forest,
        Self::Gravel,
        Self::Mud,
        Self::Sand,
        Self::Path,
        Self::Rock,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Grass => "grass",
            Self::Forest => "forest",
            Self::Gravel => "gravel",
            Self::Mud => "mud",
            Self::Sand => "sand",
            Self::Path => "path",
            Self::Rock => "rock",
        }
    }

    /// The bundle entry holding the layer's material.
    #[must_use]
    pub fn key(self) -> String {
        format!("{BUNDLE}.{}", self.name())
    }

    /// Metres one texture repeat covers.
    #[must_use]
    pub const fn tile_metres(self) -> f64 {
        match self {
            Self::Grass | Self::Sand => 3.,
            Self::Forest => 4.5,
            Self::Gravel | Self::Path => 2.5,
            Self::Mud => 2.,
            Self::Rock => 2.7,
        }
    }

    /// Metres an overlay floats above the terrain triangles, apart from the other layers.
    fn lift(self) -> f64 {
        0.015 + 0.01 * f64::from(self as u8)
    }
}

/// A ground draw's layer, whether it is a masked overlay (else the opaque base), and whether
/// it uses far shading ([`crate::tiles`], #526): gentle ground is flat, while coarse rock
/// retains colour detail without near normal/occlusion maps. This flag selects shading,
/// not residency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ground {
    pub layer: Layer,
    pub overlay: bool,
    pub far: bool,
}

impl Ground {
    /// The textured opaque base or masked overlay of `layer`, also used by fixed rock
    /// surfaces. Coarse cliff faces use their far material instead.
    #[must_use]
    pub const fn near(layer: Layer, overlay: bool) -> Self {
        Self {
            layer,
            overlay,
            far: false,
        }
    }

    /// The draw's name in IDs and resource keys.
    #[must_use]
    pub fn name(self) -> String {
        format!(
            "ground-{}{}{}",
            self.layer.name(),
            if self.overlay { "-overlay" } else { "" },
            if self.far { "-far" } else { "" }
        )
    }
}

/// Ground meshes by draw, in draw order.
pub(crate) type Layers = BTreeMap<Ground, Geometry>;

pub(crate) fn smoothstep(lo: f64, hi: f64, v: f64) -> f64 {
    let t = ((v - lo) / (hi - lo)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Stillwater's bed (#1343) in [`OVERLAYS`] order: wet sand on the shallow shelf, gravel and
/// pebbles down the banks and dark silt in the deep pool; the water's own absorption deepens it.
const LAKE_BED_COLORS: [u32; 6] = [0x4d653b, 0x6c6754, 0x3a3a2c, 0xa39168, 0x827154, 0x8b877e];

/// The bed's gravel, silt and sand weights `depth` metres under water at `(x, z)`, broken up by
/// `breakup` (about −0.5 to 0.5) and patches of their own, so no depth reads as a contour. The
/// gravel covers the whole bed, so no turf shows under the water, and the shallows' sand and the
/// deep silt lie over it.
fn lake_bed(depth: f64, x: f64, z: f64, breakup: f64) -> (f64, f64, f64) {
    let patches = noise(x, z, 6.5, 1343.) - 0.5;
    let sand = 1. - smoothstep(0.35, 1.3, depth + 0.7 * breakup + 0.6 * patches);
    let mud = smoothstep(1.6, 3.4, depth + 1.4 * breakup);
    (1., mud, sand)
}

/// The ground layers' breakup at `(x, z)` (about −0.5 to 0.5): noise at two scales, so no
/// layer's edge follows the 4 m grid.
fn breakup(x: f64, z: f64) -> f64 {
    noise(x, z, 11., 41.) * 0.65 + noise(x, z, 4., 43.) * 0.35 - 0.5
}

/// The layer and colour Stillwater's bed shows `depth` metres under water at `(x, z)`: the
/// topmost of its sand, silt and gravel there, as [`weights`] lays them, for the solids that lie
/// in the bed (the shrine cave's rock cover) to take.
pub(crate) fn lake_bed_ground(depth: f64, x: f64, z: f64) -> (Layer, u32) {
    let (_, mud, sand) = lake_bed(depth, x, z, breakup(x, z));
    let at = if sand >= 0.5 {
        3
    } else if mud >= 0.5 {
        2
    } else {
        1
    };
    let color = tinted(
        LAKE_BED_COLORS[at],
        x,
        z,
        f64::from(OVERLAYS[at] as u8) * 7.,
    );
    (OVERLAYS[at], color)
}

/// The tangent along `u` for a vertex with normal `n` whose texture `u` and `v` run along
/// `du` and `dv`: Gram-Schmidt onto the surface, with MikkTSpace's bitangent sign.
fn tangent(n: V, du: V, dv: V) -> [f64; 4] {
    let d = dot(n, du);
    let t = norm([du[0] - n[0] * d, du[1] - n[1] * d, du[2] - n[2] * d]);
    let b = cross(n, t);
    let sign = if dot(b, dv) < 0. { -1. } else { 1. };
    [t[0], t[1], t[2], sign]
}

/// Face-aligned rock mapping, including vertical walls and ceilings: texture scale is in
/// metres rather than stretched over a collider, and each face has the matching tangent basis.
pub(crate) fn project_rock(g: &mut Geometry) {
    let tile = Layer::Rock.tile_metres();
    for i in 0..g.p.len() {
        let [x, y, z] = g.p[i];
        let n = g.n[i];
        let (uv, du, dv) = if n[1].abs() > 0.65 {
            ([x / tile, z / tile], [1., 0., 0.], [0., 0., 1.])
        } else if n[0].abs() > n[2].abs() {
            ([z / tile, y / tile], [0., 0., 1.], [0., 1., 0.])
        } else {
            ([x / tile, y / tile], [1., 0., 0.], [0., 1., 0.])
        };
        g.uv.push(uv);
        g.tangents.push(tangent(n, du, dv));
    }
}

/// Texture coordinates and tangents projected from above (`u` along x, `v` along z) for
/// every vertex of `g` that has none yet.
pub(crate) fn project_top(g: &mut Geometry, layer: Layer) {
    let tile = layer.tile_metres();
    for i in g.uv.len()..g.p.len() {
        let [x, _, z] = g.p[i];
        g.uv.push([x / tile, z / tile]);
        g.tangents.push(tangent(g.n[i], [1., 0., 0.], [0., 0., 1.]));
    }
}

/// Appends one overlay vertex of layer weight `weight`.
fn vertex(g: &mut Geometry, p: V, n: V, color: u32, weight: f64) -> u32 {
    let index = g.p.len() as u32;
    g.p.push(p);
    g.n.push(n);
    g.colors.push(rgb(color).map(f64::from));
    g.alpha
        .push(weight.clamp(0., 1.) / f64::from(OVERLAY_ALPHA));
    index
}

/// Gentle seeded brightness variation so a layer's colour is not one flat value.
fn tinted(color: u32, x: f64, z: f64, seed: f64) -> u32 {
    shade(color, 0.92 + 0.16 * noise(x, z, 9., seed))
}

/// Per-vertex weights of the grid overlays over the near terrain grid. Deriving them is most of
/// the terrain tiles' cost, so a client that derived them elsewhere hands them over in the
/// static scene's skeleton (#855). Each layer's values serialize as one byte string
/// ([`packed`]), not value by value.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub(crate) struct Weights {
    #[serde(with = "packed")]
    layers: BTreeMap<Layer, Vec<f64>>,
    #[serde(with = "packed")]
    colors: BTreeMap<Layer, Vec<u32>>,
}

/// A map of per-sample values serialized as one little-endian byte string per entry (#855):
/// value by value, postcard spent ~120 ms in wasm on the ~48 MB of weights each way.
mod packed {
    use super::Layer;
    use serde::de::{Deserializer, Error, Visitor};
    use serde::ser::Serializer;
    use std::collections::BTreeMap;
    use std::marker::PhantomData;

    /// A value with a fixed-width little-endian encoding.
    pub(super) trait Word: Copy {
        const SIZE: usize;
        fn put(self, out: &mut Vec<u8>);
        fn get(bytes: &[u8]) -> Self;
    }

    impl Word for f64 {
        const SIZE: usize = 8;
        fn put(self, out: &mut Vec<u8>) {
            out.extend_from_slice(&self.to_le_bytes());
        }
        fn get(bytes: &[u8]) -> Self {
            Self::from_le_bytes(bytes.try_into().expect("an 8-byte chunk"))
        }
    }

    impl Word for u32 {
        const SIZE: usize = 4;
        fn put(self, out: &mut Vec<u8>) {
            out.extend_from_slice(&self.to_le_bytes());
        }
        fn get(bytes: &[u8]) -> Self {
            Self::from_le_bytes(bytes.try_into().expect("a 4-byte chunk"))
        }
    }

    struct Bytes<'a, T>(&'a [T]);

    impl<T: Word> serde::Serialize for Bytes<'_, T> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            // In blocks through a call of their own, as `Identity::each` (#855).
            #[inline(never)]
            fn block<T: Word>(out: &mut Vec<u8>, values: &[T]) {
                for &value in values {
                    value.put(out);
                }
            }
            let mut out = Vec::with_capacity(self.0.len() * T::SIZE);
            for values in self.0.chunks(4096) {
                block(&mut out, values);
            }
            serializer.serialize_bytes(&out)
        }
    }

    struct Values<T>(Vec<T>);

    impl<'de, T: Word> serde::Deserialize<'de> for Values<T> {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct Packed<T>(PhantomData<T>);
            impl<T: Word> Visitor<'_> for Packed<T> {
                type Value = Values<T>;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    write!(f, "a byte string of {}-byte values", T::SIZE)
                }
                fn visit_bytes<E: Error>(self, bytes: &[u8]) -> Result<Self::Value, E> {
                    if !bytes.len().is_multiple_of(T::SIZE) {
                        return Err(E::invalid_length(bytes.len(), &self));
                    }
                    #[inline(never)]
                    fn block<T: Word>(out: &mut Vec<T>, bytes: &[u8]) {
                        out.extend(bytes.chunks_exact(T::SIZE).map(T::get));
                    }
                    let mut out = Vec::with_capacity(bytes.len() / T::SIZE);
                    for bytes in bytes.chunks(4096 * T::SIZE) {
                        block(&mut out, bytes);
                    }
                    Ok(Values(out))
                }
            }
            deserializer.deserialize_bytes(Packed(PhantomData))
        }
    }

    pub(super) fn serialize<T: Word, S: Serializer>(
        map: &BTreeMap<Layer, Vec<T>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_map(map.iter().map(|(layer, values)| (layer, Bytes(values))))
    }

    pub(super) fn deserialize<'de, T: Word, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<Layer, Vec<T>>, D::Error> {
        let map: BTreeMap<Layer, Values<T>> = serde::Deserialize::deserialize(deserializer)?;
        Ok(map
            .into_iter()
            .map(|(layer, values)| (layer, values.0))
            .collect())
    }
}

impl Weights {
    /// Whether every layer holds one weight and colour per sample of a grid of `count` samples.
    pub(crate) fn fits(&self, count: usize) -> bool {
        self.layers.values().all(|weights| weights.len() == count)
            && self.colors.values().all(|colors| colors.len() == count)
    }

    /// Whether an overlay hides the terrain triangle of grid samples `tri` entirely: one at full
    /// weight on every corner always passes its mask, so the base need not draw there.
    pub(crate) fn covers(&self, tri: [usize; 3]) -> bool {
        self.layers
            .values()
            .any(|weights| tri.iter().all(|&i| weights[i] >= 1.))
    }

    /// The colour grid sample `i` shows from afar (#526): the base colour `base` covered by each
    /// overlay in draw order, by the share of its texels that pass the mask at its weight (`w ×
    /// alpha ≥ 0.5` with height alpha spread over 0.5–1: `2 − 1 / w`).
    pub(crate) fn baked(&self, i: usize, base: u32) -> u32 {
        self.layers.iter().fold(base, |color, (layer, weights)| {
            let w = weights[i];
            let shown = if w <= 0.5 { 0. } else { (2. - 1. / w).min(1.) };
            mix(color, self.colors[layer][i], shown)
        })
    }

    /// Overlay `layer`'s weight at grid sample `i` (0 for a layer the weights do not hold).
    pub(crate) fn weight(&self, layer: Layer, i: usize) -> f64 {
        self.layers.get(&layer).map_or(0., |weights| weights[i])
    }

    /// How much the overlays together cover grid sample `i`: the heaviest one's weight.
    pub(crate) fn cover(&self, i: usize) -> f64 {
        self.layers
            .values()
            .map(|weights| weights[i])
            .fold(0., f64::max)
    }

    /// The bytes [`packed`] serializes the weights and colours to.
    pub(crate) fn packed_len(&self) -> usize {
        self.layers
            .values()
            .map(|weights| weights.len() * 8)
            .sum::<usize>()
            + self
                .colors
                .values()
                .map(|colors| colors.len() * 4)
                .sum::<usize>()
    }

    /// Hashes every weight and colour, in a stable order: identity input for the tiles built
    /// from them.
    pub(crate) fn hash(&self, hash: &mut crate::Identity) {
        for weights in self.layers.values() {
            hash.f64s(weights);
        }
        for colors in self.colors.values() {
            let (pairs, rest) = colors.as_chunks::<2>();
            hash.each(pairs, |[a, b]| u64::from(*a) | u64::from(*b) << 32);
            hash.each(rest, |c| u64::from(*c));
        }
    }
}

/// Box blur of a per-vertex field over `(2 radius + 1)²` samples, clamped at the edges.
fn blur(g: &TerrainGrid, field: &[f64], radius: isize) -> Vec<f64> {
    let (columns, rows) = (g.columns as isize, g.rows as isize);
    let taps = (2 * radius + 1) as f64;
    // Row by row, each sum in tap order: the results equal the per-sample sums (#855).
    let mut across = vec![0.; field.len()];
    for r in 0..rows {
        let row = &field[(r * columns) as usize..((r + 1) * columns) as usize];
        for c in 0..columns {
            let mut sum = 0.;
            for d in -radius..=radius {
                sum += row[(c + d).clamp(0, columns - 1) as usize];
            }
            across[(r * columns + c) as usize] = sum / taps;
        }
    }
    let mut out = vec![0.; field.len()];
    for r in 0..rows {
        for c in 0..columns {
            let mut sum = 0.;
            for d in -radius..=radius {
                sum += across[((r + d).clamp(0, rows - 1) * columns + c) as usize];
            }
            out[(r * columns + c) as usize] = sum / taps;
        }
    }
    out
}

/// The grid overlays [`weights`] derives, in draw order.
const OVERLAYS: [Layer; 6] = [
    Layer::Forest,
    Layer::Gravel,
    Layer::Mud,
    Layer::Sand,
    Layer::Path,
    Layer::Rock,
];

pub(crate) fn weights(s: &Scenery, g: &TerrainGrid) -> Weights {
    let count = g.columns * g.rows;
    let grounds = ground_biomes(g);
    let step = metres(g.step);
    let raw: Vec<f64> = (0..count)
        .map(|i| {
            let (c, r) = ((i % g.columns) as isize, (i / g.columns) as isize);
            let dx = (height(g, c + 1, r) - height(g, c - 1, r)) / (2. * step);
            let dz = (height(g, c, r + 1) - height(g, c, r - 1)) / (2. * step);
            1. - norm([-dx, 1., -dz])[1]
        })
        .collect();
    // The slope over about twelve metres (#1195), so a steep patch's edge no longer follows
    // the four-metre cells in a staircase. No sample is gentler than its own slope, so a
    // wall narrower than that, such as the basin's short cliffs and climbing lanes, stays
    // rock.
    let slope: Vec<f64> = blur(g, &raw, 1)
        .into_iter()
        .zip(&raw)
        .map(|(smooth, raw)| smooth.max(*raw))
        .collect();
    let indicator = |of: &[Biome], wanted: &[&str]| -> Vec<f64> {
        of.iter()
            .map(|b| f64::from(u8::from(wanted.contains(&b.name()))))
            .collect()
    };
    let woods = blur(g, &indicator(&grounds, &["woods"]), 2);
    let hollow = blur(g, &indicator(&grounds, &["hollow"]), 2);
    // Foothills are rough grass (#816); only the high ground takes the gravel.
    let highland = blur(g, &indicator(&grounds, &["highland"]), 2);
    let bare = blur(g, &indicator(&g.biomes, &["rock"]), 1);
    // Each overlay's untinted colour, in `OVERLAYS` order.
    let overlay_colors = [
        mix(0x4d653b, 0x6e5a3c, 0.28),
        0x8f8a7c,
        0x5e5038,
        0xcdbb88,
        0x827154,
        0x8b877e,
    ];
    let roads = mmorpg_scenery::RoadBounds::new(&s.roads);
    // Stillwater's bed is the terrain under its water (#1343).
    let woodland_lake = s
        .greyhaven()
        .then(mmorpg_greyhaven::greyhaven_vale::stillwater_lake);
    let river = s.greyhaven().then(brook::channel);
    let shaped = !s.greyhaven() && s.terrain_land().is_some();
    let mut layers: [Vec<f64>; OVERLAYS.len()] = std::array::from_fn(|_| vec![0.; count]);
    let mut colors: [Vec<u32>; OVERLAYS.len()] = std::array::from_fn(|_| vec![0; count]);
    for i in 0..count {
        let [ux, uz] = g.index_xz(i);
        let (x, z) = (metres(ux), metres(uz));
        let breakup = breakup(x, z);
        // Another terrain zone's lake (Isen Tarn, #2102) has its shore in the ground inside its
        // ellipse: its bed is where the ground lies under the surface, its shore by how high the
        // ground stands over it (10 cm up the bank reads as a metre from the water).
        let shaped_lake = shaped
            .then(|| {
                s.water
                    .iter()
                    .find(|lake| lake.distance_within([ux, uz], 1_200) < 1_200)
            })
            .flatten();
        // Shores, mud and sand reach no farther than 12 m from water (#855).
        let water = s.water_distance_within([ux, uz], 1_200);
        let shore = if let Some(lake) = shaped_lake {
            (metres(g.heights[i]) - metres(lake.surface)).max(0.) * 10.
        } else if shaped {
            f64::INFINITY
        } else if water == i64::MAX {
            f64::INFINITY
        } else {
            metres_of(water as f64)
        };
        // The wetlands' designed ground, not the wider area traced round it (#1063).
        let marsh = mmorpg_greyhaven::greyhaven_vale::footprint_at(ux, uz)
            == Some(mmorpg_greyhaven::greyhaven_vale::marsh::MARSH_LAKE_WETLANDS);
        // Steep ground turns to rock over 30°–46° (#1195), through broad seeded patches at
        // nine and 23 metres, so grass and rock meet in soft, irregular tongues rather than
        // along a contour; the layer's height blend breaks the edge up below the grid.
        // The patches move the slope by 0.07 at most, so ground under 0.05 takes none (#855:
        // most of the terrain, spared two noise samples). Likewise below, where a factor is
        // exactly zero (no hollow, no track within 3.8 m), the noise it scales is not sampled.
        let rock = if slope[i] < 0.05 {
            0.
        } else {
            let rocky = noise(x, z, 23., 61.) * 0.6 + noise(x, z, 9., 67.) * 0.4 - 0.5;
            smoothstep(0.13, 0.30, slope[i] + 0.14 * rocky)
        }
        .max(bare[i]);
        let gravel = smoothstep(0.07, 0.15, slope[i] + 0.05 * breakup).max(smoothstep(
            0.35,
            0.8,
            highland[i] * (0.55 + breakup),
        ));
        let hollow = hollow[i];
        let gravel = gravel.max(if hollow > 0. {
            hollow * 0.78 * smoothstep(0.55, 0.80, noise(x, z, 6., 549.))
        } else {
            0.
        });
        // Exposed soil and washed grit break up the brook slice's flat turf.
        let brook_slice = s.greyhaven() && (-54. ..40.).contains(&x) && (12. ..65.).contains(&z);
        let wash = if brook_slice {
            smoothstep(0.48, 0.76, noise(x + z * 0.35, z, 4.5, 51398.))
                * (0.35 + 0.65 * smoothstep(0.01, 0.12, slope[i]))
        } else {
            0.
        };
        let gravel = gravel.max(wash * 0.92);
        // Leaf litter under the heart's and the region's designed forests alike (#816).
        let forest = smoothstep(0.3, 0.7, woods[i] + 0.45 * breakup);
        let mud = if shore > 0. {
            (1. - smoothstep(2., 6.5, shore + 3.5 * breakup)).max(if marsh {
                smoothstep(0.15, 0.35, breakup) * (1. - smoothstep(4., 12., shore))
            } else {
                0.
            })
        } else {
            0.
        };
        let mud = mud.max(wash * 0.78);
        let sand = if shore > 0. {
            1. - smoothstep(1.2, 3.2, shore + 2. * breakup)
        } else {
            0.
        };
        // Broken patches of trodden earth feather the tracks into the surrounding turf.
        // The narrow ribbon still defines the path; this uses the existing masked material.
        let local = s.greyhaven() && x.abs() < 125. && (-170. ..115.).contains(&z);
        let verge = if local {
            // Nothing past 3.8 m from a track takes the verge (#855: its exact distance is
            // measured only nearer).
            let from_track = metres_of(roads.distance_within([ux, uz], 380) as f64);
            let near = 1. - smoothstep(0., 3.8, from_track.max(0.));
            if near > 0. {
                near * smoothstep(0.38, 0.68, noise(x, z, 4.5, 527.)) * 0.85
            } else {
                0.
            }
        } else {
            0.
        };
        // The camp is a used clearing in grass, not one solid rectangle of dirt. Main
        // tracks draw separately; broad seeded wear leaves turf between the tents.
        let (camp_wear, hearth) = if hollow > 0. {
            (
                hollow * (0.18 + 0.50 * smoothstep(0.30, 0.70, noise(x, z, 8., 547.))),
                if s.greyhaven() {
                    hollow * (1. - smoothstep(1.6, 3.3, (x + 5.).hypot(z + 114.5)))
                } else {
                    0.
                },
            )
        } else {
            (0., 0.)
        };
        let path = camp_wear.max(hearth).max(verge);
        let recipe = crate::terrain_patch::weights_near(s, &roads, ux, uz);
        let gravel = gravel.max(recipe[0]);
        let rock = rock.max(recipe[1]);
        let depth = woodland_lake
            .as_ref()
            .filter(|lake| lake.contains(ux, uz))
            .map(|lake| metres(lake.surface) - metres(g.heights[i]))
            .or_else(|| {
                shaped_lake
                    .filter(|lake| lake.contains(ux, uz))
                    .map(|lake| metres(lake.surface) - metres(g.heights[i]))
            })
            .filter(|depth| *depth > 0.);
        let river_depth = river
            .as_ref()
            .filter(|_| (-4900..=1050).contains(&ux) && (1300..8000).contains(&uz))
            .filter(|river| river.contains(ux, uz))
            .map(|_| metres(brook::SURFACE - g.heights[i]));
        let (forest, gravel, mud, sand, path, rock, bed_colors) = match (depth, river_depth) {
            (Some(depth), _) => {
                let (gravel, mud, sand) = lake_bed(depth, x, z, breakup);
                (0., gravel, mud, sand, 0., 0., Some(LAKE_BED_COLORS))
            }
            (None, Some(depth)) => {
                // Wet gravel on the margins and riffles, dark silt where the bends scour out
                // a pool. Both materials follow the physical bed and feather onto the bank.
                let wet = smoothstep(-0.15, 0.12, depth);
                let silt = smoothstep(0.35, 0.9, depth + breakup * 0.24);
                (
                    forest * (1. - wet),
                    (1. - silt) * (0.6 + 0.4 * wet),
                    (silt * wet).max(0.30 * wet),
                    0.,
                    path * (1. - wet),
                    0.,
                    Some([0x4d653b, 0x9b947b, 0x514b3c, 0xcdbb88, 0x827154, 0x8b877e]),
                )
            }
            (None, None) => (forest, gravel, mud, sand, path, rock, None),
        };
        for (at, (weight, color)) in [forest, gravel, mud, sand, path, rock]
            .into_iter()
            .zip(bed_colors.unwrap_or(overlay_colors))
            .enumerate()
        {
            layers[at][i] = weight;
            let mut color = tinted(color, x, z, f64::from(OVERLAYS[at] as u8) * 7.);
            if OVERLAYS[at] == Layer::Rock {
                // Broad light and dark, warm and cool stretches across a face, so its
                // texture's short repeat does not read as one even carpet (#1195).
                let warm = smoothstep(0.35, 0.75, noise(x, z, 17., 73.));
                color = shade(
                    mix(color, 0x9a8668, 0.45 * warm),
                    0.76 + 0.36 * noise(x, z, 31., 71.),
                );
            }
            colors[at][i] = color;
        }
    }
    Weights {
        layers: OVERLAYS.into_iter().zip(layers).collect(),
        colors: OVERLAYS.into_iter().zip(colors).collect(),
    }
}

/// How an overlay vertex is textured: from above, or (rock only) from the side along x or z.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Projection {
    Top,
    /// Top, turned about 35° (the forest floor): its repeat lines up with neither the terrain
    /// grid nor the world axes, so it does not read as stripes.
    Turned,
    AlongX,
    AlongZ,
}

impl Projection {
    /// The world directions texture `u` and `v` run along.
    fn axes(self) -> (V, V) {
        match self {
            Self::Top => ([1., 0., 0.], [0., 0., 1.]),
            Self::Turned => ([0.819, 0., -0.574], [0.574, 0., 0.819]),
            Self::AlongX => ([0., 0., 1.], [0., -1., 0.]),
            Self::AlongZ => ([1., 0., 0.], [0., -1., 0.]),
        }
    }

    /// Rock uses dominant-axis mapping per triangle: slopes up to about 53° keep the top
    /// projection. Near overlays supply smooth normals; coarse cliffs supply their face
    /// normal so a broad crease cannot turn a vertical wall into a top projection. The forest
    /// floor always takes the turned top projection.
    fn of(layer: Layer, normals: [V; 3]) -> Self {
        if layer == Layer::Forest {
            return Self::Turned;
        }
        if layer != Layer::Rock {
            return Self::Top;
        }
        let n = norm(std::array::from_fn(|axis| {
            normals.iter().map(|n| n[axis]).sum::<f64>()
        }))
        .map(f64::abs);
        if n[1] >= 0.6 {
            Self::Top
        } else if n[0] >= n[2] {
            Self::AlongX
        } else {
            Self::AlongZ
        }
    }
}

/// One coarse cliff face, projected along its actual face rather than its smoothed
/// lighting normals. Keep those normals so the coarse triangle grid is not exposed.
pub(crate) fn coarse_rock_face(g: &mut Geometry, points: [V; 3], normals: [V; 3], colors: [V; 3]) {
    let first = g.p.len() as u32;
    let [p, q, r] = points;
    let face = norm(cross(sub(q, p), sub(r, p)));
    let (du, dv) = Projection::of(Layer::Rock, [face; 3]).axes();
    let tile = Layer::Rock.tile_metres();
    g.p.extend(points);
    g.n.extend(normals);
    g.colors.extend(colors);
    for (p, n) in points.into_iter().zip(normals) {
        g.uv.push([dot(p, du) / tile, dot(p, dv) / tile]);
        g.tangents.push(tangent(n, du, dv));
    }
    g.indices.extend([first, first + 1, first + 2]);
}

/// The grid overlays over the grid cells `cells` (`[first column, first row, end column, end
/// row]`): every triangle where some corner's weight could show, skipping the terrain's
/// holes. Vertices are shared per grid sample and projection.
pub(crate) fn grid_overlays(
    layers: &mut Layers,
    w: &Weights,
    g: &TerrainGrid,
    holes: &[[f64; 4]],
    cells: [usize; 4],
) {
    // The base's own shading normals, so an overlay lights exactly like the ground under it.
    let normals = SampleNormals::new(g, cells);
    let at = |sample: usize| -> (V, V) {
        let (c, r) = (sample % g.columns, sample / g.columns);
        let [x, z] = g.sample_xz(c, r).map(metres);
        ([x, metres(g.heights[sample]), z], normals.at(sample))
    };
    for (&layer, weights) in &w.layers {
        let colors = &w.colors[&layer];
        let (lift, tile) = (layer.lift(), layer.tile_metres());
        let out = layers.entry(Ground::near(layer, true)).or_default();
        let mut shared = BTreeMap::new();
        for r in cells[1]..cells[3] {
            for c in cells[0]..cells[2] {
                let s0 = r * g.columns + c;
                let cell = g.cell_rect(c, r).map(metres);
                if holes.iter().any(|hole| overlaps(*hole, cell)) {
                    continue;
                }
                if let Some(patch) = crate::fine::patch(g, c, r) {
                    let corners = [s0, s0 + 1, s0 + g.columns, s0 + g.columns + 1];
                    let paint = (corners.map(|i| weights[i]), corners.map(|i| colors[i]));
                    fine_overlay(out, &crate::fine::Cell::new(g, patch, c, r), layer, paint);
                    continue;
                }
                for tri in [
                    [s0, s0 + g.columns, s0 + 1],
                    [s0 + 1, s0 + g.columns, s0 + g.columns + 1],
                ] {
                    if tri.iter().all(|&i| weights[i] < 0.5) {
                        continue;
                    }
                    let projection = Projection::of(layer, tri.map(|i| at(i).1));
                    for sample in tri {
                        let index = *shared.entry((sample, projection)).or_insert_with(|| {
                            let (p, n) = at(sample);
                            let index = vertex(
                                out,
                                [p[0], p[1] + lift, p[2]],
                                n,
                                colors[sample],
                                weights[sample],
                            );
                            let (du, dv) = projection.axes();
                            let dot = |d: V| p[0] * d[0] + p[1] * d[1] + p[2] * d[2];
                            out.uv.push([dot(du) / tile, dot(dv) / tile]);
                            out.tangents.push(tangent(n, du, dv));
                            index
                        });
                        out.indices.push(index);
                    }
                }
            }
        }
    }
}

/// `layer`'s overlay over a refined grid cell (#1625): its fine triangles, with the cell's
/// corner weights and colours (`paint`) blended over them. A triangle every corner of which
/// the layer covers less than half is left out, as over the coarse cells.
fn fine_overlay(
    out: &mut Geometry,
    cell: &crate::fine::Cell,
    layer: Layer,
    (weights, colors): ([f64; 4], [u32; 4]),
) {
    let (lift, tile) = (layer.lift(), layer.tile_metres());
    let weight = |u: f64, v: f64| {
        (weights[0] * (1. - u) + weights[1] * u) * (1. - v)
            + (weights[2] * (1. - u) + weights[3] * u) * v
    };
    let mut shared = BTreeMap::new();
    for triangle in cell.triangles() {
        let samples = triangle.map(|(k, l)| cell.sample(k, l));
        if samples.iter().all(|s| weight(s.u, s.v) < 0.5) {
            continue;
        }
        let projection = Projection::of(layer, samples.map(|s| s.n));
        for ((k, l), sample) in triangle.into_iter().zip(samples) {
            let index = *shared.entry((k, l, projection)).or_insert_with(|| {
                let (p, n) = (sample.p, sample.n);
                let index = vertex(
                    out,
                    [p[0], p[1] + lift, p[2]],
                    n,
                    crate::fine::blend(colors, sample.u, sample.v),
                    weight(sample.u, sample.v),
                );
                let (du, dv) = projection.axes();
                let dot = |d: V| p[0] * d[0] + p[1] * d[1] + p[2] * d[2];
                out.uv.push([dot(du) / tile, dot(dv) / tile]);
                out.tangents.push(tangent(n, du, dv));
                index
            });
            out.indices.push(index);
        }
    }
}

/// The width of visible wear, shared with the distant terrain's baked road colour.
pub(crate) fn path_width(s: &Scenery, width: f64, x: f64, z: f64) -> f64 {
    if s.greyhaven() {
        width * (0.58 + 0.30 * noise(x, z, 6., 513.))
    } else {
        width
    }
}

/// Worn dirt paths follow the authoritative road corridor. Seeded wear narrows the drawn
/// track and breaks up its verge without moving its centre off the traversable ground.
pub(crate) fn roads(layers: &mut Layers, s: &Scenery, g: &TerrainGrid) {
    const EDGE: f64 = 1.6;
    let out = layers.entry(Ground::near(Layer::Path, true)).or_default();
    let lift = Layer::Path.lift();
    let up = [0., 1., 0.];
    let color = |x: f64, z: f64| tinted(0x827154, x, z, 5.);
    let waters = mmorpg_greyhaven::greyhaven_vale::brook::waters();
    for road in &s.roads {
        let points: Vec<[f64; 2]> = road.points.iter().map(|p| p.map(metres)).collect();
        let width = metres(road.half_width);
        for p in points.windows(2) {
            let ([ax, az], [bx, bz]) = (p[0], p[1]);
            let l = (bx - ax).hypot(bz - az);
            if l == 0. {
                continue;
            }
            let (nx, nz) = (-(bz - az) / l, (bx - ax) / l);
            let crossing = s.greyhaven()
                && ax.min(bx) < 117.
                && ax.max(bx) > -73.
                && az.min(bz) < 100.
                && az.max(bz) > -132.;
            let pieces = (l / if crossing { 1. } else { 2. }).ceil().max(1.) as usize;
            let strips = if crossing {
                ((width + EDGE) * 4.).ceil() as usize
            } else {
                3
            };
            let base = out.p.len() as u32;
            for i in 0..=pieces {
                let t = i as f64 / pieces as f64;
                let (x, z) = (ax + (bx - ax) * t, az + (bz - az) * t);
                for strip in 0..=strips {
                    let offset = if crossing {
                        -(width + EDGE) + (width + EDGE) * 2. * strip as f64 / strips as f64
                    } else {
                        [-(width + EDGE), -width, width, width + EDGE][strip]
                    };
                    let (px, pz) = (x + nx * offset, z + nz * offset);
                    let ground = surface(g, px, pz);
                    let in_water = crossing
                        && waters.iter().any(|w| {
                            ground < metres(w.surface)
                                && w.contains(
                                    (px * 100.).round() as i32,
                                    (pz * 100.).round() as i32,
                                )
                        });
                    vertex(
                        out,
                        [px, ground + lift, pz],
                        up,
                        color(px, pz),
                        if in_water {
                            0.
                        } else {
                            {
                                let shift = if crossing {
                                    (noise(x, z, 5.5, 51410.) - 0.5) * 0.5
                                } else {
                                    0.
                                };
                                let edge = ((path_width(s, width, px, pz) + EDGE
                                    - (offset - shift).abs())
                                    / EDGE)
                                    .clamp(0., 1.);
                                let breakup = if crossing {
                                    0.68 + 0.32 * noise(px, pz, 0.65, 51411.)
                                } else {
                                    1.
                                };
                                let wear = if crossing
                                    && width > 1.3
                                    && (-54.0..40.0).contains(&x)
                                    && (12.0..65.0).contains(&z)
                                {
                                    // Paired cart tracks wear through the softer verge/median;
                                    // road intersections naturally receive both traffic directions.
                                    let rut = ((0.28 - ((offset - shift).abs() - 0.65).abs())
                                        / 0.28)
                                        .clamp(0., 1.);
                                    0.62 + 0.38 * rut
                                } else {
                                    1.
                                };
                                edge * breakup * wear
                            }
                        },
                    );
                }
            }
            let row = (strips + 1) as u32;
            for i in 0..pieces as u32 {
                for strip in 0..strips as u32 {
                    let a = base + i * row + strip;
                    out.indices
                        .extend([a, a + 1, a + row, a + 1, a + row + 1, a + row]);
                }
            }
        }
        for &[x, z] in &points {
            if s.greyhaven()
                && mmorpg_greyhaven::greyhaven_vale::brook::wet_ground(
                    (x * 100.) as i32,
                    (z * 100.) as i32,
                )
            {
                continue;
            }
            let base = out.p.len() as u32;
            vertex(out, [x, surface(g, x, z) + lift, z], up, color(x, z), 1.);
            const SIDES: u32 = 16;
            for i in 0..SIDES {
                let a = f64::from(i) / f64::from(SIDES) * TAU;
                let worn = path_width(s, width, x + a.sin() * width, z + a.cos() * width);
                for (radius, alpha) in [(worn, 1.), (worn + EDGE, 0.)] {
                    let (px, pz) = (x + a.sin() * radius, z + a.cos() * radius);
                    vertex(
                        out,
                        [px, surface(g, px, pz) + lift, pz],
                        up,
                        color(px, pz),
                        alpha,
                    );
                }
            }
            for i in 0..SIDES {
                let (inner, outer) = (base + 1 + i * 2, base + 2 + i * 2);
                let (next_inner, next_outer) = (
                    base + 1 + (i + 1) % SIDES * 2,
                    base + 2 + (i + 1) % SIDES * 2,
                );
                out.indices.extend([
                    base, inner, next_inner, inner, outer, next_inner, next_inner, outer,
                    next_outer,
                ]);
            }
        }
    }
    project_top(out, Layer::Path);
}

/// A rectangle `lo`..`hi` (metres) of `layer` that fades out over `border` metres outside it.
pub(crate) fn patch(
    layers: &mut Layers,
    g: &TerrainGrid,
    layer: Layer,
    color: u32,
    (lo, hi): ([f64; 2], [f64; 2]),
    border: f64,
) {
    let out = layers.entry(Ground::near(layer, true)).or_default();
    let lift = layer.lift();
    let (lo, hi) = (lo.map(|v| v - border), hi.map(|v| v + border));
    let cols = ((hi[0] - lo[0]) / 2.).ceil().max(1.) as usize;
    let rows = ((hi[1] - lo[1]) / 2.).ceil().max(1.) as usize;
    let base = out.p.len() as u32;
    for r in 0..=rows {
        for c in 0..=cols {
            let x = lo[0] + (hi[0] - lo[0]) * c as f64 / cols as f64;
            let z = lo[1] + (hi[1] - lo[1]) * r as f64 / rows as f64;
            let outside = |v: f64, a: f64, b: f64| (a + border - v).max(v - (b - border)).max(0.);
            let d = outside(x, lo[0], hi[0]).hypot(outside(z, lo[1], hi[1]));
            vertex(
                out,
                [x, surface(g, x, z) + lift, z],
                [0., 1., 0.],
                tinted(color, x, z, 3.),
                if layer == Layer::Path {
                    let cx = (lo[0] + hi[0]) * 0.5;
                    let cz = (lo[1] + hi[1]) * 0.5;
                    let rx = (hi[0] - lo[0]) * 0.5;
                    let rz = (hi[1] - lo[1]) * 0.5;
                    let radius = ((x - cx) / rx).hypot((z - cz) / rz);
                    let edge = 0.10 * (noise(x, z, 3., 519.) - 0.5);
                    (1. - smoothstep(0.72, 1., radius + edge)) * 0.95
                } else {
                    1. - d / border
                },
            );
        }
    }
    for r in 0..rows {
        for c in 0..cols {
            let a = base + (r * (cols + 1) + c) as u32;
            let b = a + cols as u32 + 1;
            out.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    project_top(out, layer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coarse_cliff_keeps_vertical_texture_scale_with_upward_smoothed_normals() {
        let mut g = Geometry::default();
        let points = [[0., 0., 0.], [0., 30., 0.], [6., 0., 0.]];
        let normals = [[0., 0.8, -0.6]; 3];
        coarse_rock_face(&mut g, points, normals, [[1.; 3]; 3]);
        assert_eq!(
            g.n, normals,
            "lighting retains the smoothed terrain normals"
        );
        assert_eq!(g.uv[1][1] - g.uv[0][1], -30. / Layer::Rock.tile_metres());
        assert_eq!(g.uv[2][0] - g.uv[0][0], 6. / Layer::Rock.tile_metres());
    }
}
