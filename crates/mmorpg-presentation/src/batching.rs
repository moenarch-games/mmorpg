//! Spatial batching and immutable resources for Greyhaven's procedural world.
use super::colour::rgb;
use super::geometry::*;
use super::{Draw, Group, Kit, Material};
use std::{collections::BTreeMap, sync::Arc};
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize,
)]
/// Distance class of a static group.
pub enum Cull {
    Always,
    Far,
    Mid,
    Near,
    /// Ankle-high ground cover (turf, ferns, grass clumps): small cells and a short reach, so
    /// the main pass and every sun cascade draw only the cover around the camera.
    Detail,
    /// Recipe ground dressing, visible to 60 m.
    Scatter,
}
impl Cull {
    pub fn name(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Far => "far",
            Self::Mid => "mid",
            Self::Near => "near",
            Self::Detail => "detail",
            Self::Scatter => "scatter",
        }
    }
    pub fn size(self) -> f64 {
        match self {
            Self::Always => 120.,
            Self::Far => 80.,
            Self::Mid => 60.,
            Self::Near => 40.,
            Self::Detail | Self::Scatter => 10.,
        }
    }
    /// Camera distance (metres, to the group's bounding circle) beyond which the class is hidden;
    /// the browser reads it from `mmorpg-wasm`'s static-scene layout (`cullReach`).
    #[must_use]
    pub fn reach(self) -> f64 {
        match self {
            Self::Always => f64::INFINITY,
            Self::Far => 420.,
            Self::Mid => 150.,
            Self::Near => 75.,
            Self::Detail => 30.,
            Self::Scatter => 60.,
        }
    }
}
/// Where a colour bucket's pieces stand, named once per bucket by [`Batcher::finish`] (#855).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Chunk {
    /// `all-{name}`, [`Batcher::global`]'s: the name's index in [`Batcher::names`].
    All(usize),
    /// `{size}m{x}_{z}`: the cell of `size` metres at `x` and `z` cells, each `f64` as its bits.
    Cell([u64; 3]),
}
/// A colour bucket: its chunk, distance class, fallback kit and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct BucketKey {
    chunk: Chunk,
    cull: Cull,
    kit: Option<Kit>,
    color: u32,
}
/// An instance batch: its cell (`size`, `x` and `z` as for [`Chunk::Cell`]), distance class,
/// fallback kit, name (in [`Batcher::names`]) and geometry (in [`Batcher::geometries`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct InstanceKey {
    cell: [u64; 3],
    cull: Cull,
    kit: Option<Kit>,
    name: usize,
    geometry: usize,
}
/// What tells geometries apart cheaply: every attribute's length and the first and last
/// positions, `-0.0` as `0.0` since `==` takes them alike. Equal geometries share it.
type Fingerprint = ([usize; 7], [u64; 6]);
fn fingerprint(g: &Geometry) -> Fingerprint {
    let ends = [g.p.first(), g.p.last()].map(|p| p.copied().unwrap_or_default());
    (
        [
            g.p.len(),
            g.n.len(),
            g.colors.len(),
            g.uv.len(),
            g.tangents.len(),
            g.alpha.len(),
            g.indices.len(),
        ],
        std::array::from_fn(|i| (ends[i / 3][i % 3] + 0.).to_bits()),
    )
}
/// What batching did (#855), counted for `.performance/contract.json`'s `static-scene-batching`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatchWork {
    /// Colour buckets and instance batches.
    pub batches: usize,
    /// Batch names formatted: one per batch.
    pub names: usize,
    /// Instance geometries compared with a piece's and found unequal: none while their
    /// fingerprints tell them apart.
    pub failed_comparisons: usize,
}
#[derive(Default)]
pub struct Batcher {
    /// The kit whose fallback the following pieces are (#49): they batch apart from the rest.
    pub fallback: Option<Kit>,
    work: BatchWork,
    /// Colour buckets in the order they were opened, each with its key.
    buckets: Vec<(BucketKey, Geometry)>,
    /// Each colour bucket's index in `buckets`, by key.
    bucket_keys: BTreeMap<BucketKey, usize>,
    /// The global buckets' and instance batches' names, in the order first used.
    names: Vec<String>,
    geometries: Vec<Arc<Geometry>>,
    /// Indices into `geometries` by [`fingerprint`], ascending.
    shapes: BTreeMap<Fingerprint, Vec<usize>>,
    /// Instance batches in the order they were opened, with their placements.
    instances: Vec<(InstanceKey, Vec<(Affine, u32)>)>,
    /// Each instance batch's index in `instances`, by key.
    instance_keys: BTreeMap<InstanceKey, usize>,
    /// When set, every procedural part a structure draws as its final art is also recorded here
    /// (#683): the offline collision generator's view of what the models draw.
    pub(crate) drawn: Option<Vec<crate::props::DrawnPart>>,
}
pub fn material(c: u32, glow: bool) -> Material {
    Material {
        color: rgb(c),
        emissive: if glow { rgb(c) } else { [0.; 3] },
        opacity: 1.,
        unlit: false,
        double_sided: false,
        ground: None,
        water: None,
    }
}
pub fn emissive(c: u32) -> bool {
    [0x7fe6ff, 0xffd98a, 0xf2c46a, 0xff8a2a, 0xffb03a, 0xffe27a].contains(&c)
}
impl Batcher {
    pub fn global(&mut self, name: &str, c: u32) -> &mut Geometry {
        let name = self.name(name);
        self.bucket(Chunk::All(name), c, Cull::Always)
    }
    /// `name`'s index in [`Self::names`], added if new; there are a handful.
    fn name(&mut self, name: &str) -> usize {
        self.names
            .iter()
            .position(|known| known == name)
            .unwrap_or_else(|| {
                self.names.push(name.to_owned());
                self.names.len() - 1
            })
    }
    fn bucket(&mut self, chunk: Chunk, color: u32, cull: Cull) -> &mut Geometry {
        let key = BucketKey {
            chunk,
            cull,
            kit: self.fallback,
            color,
        };
        let buckets = &mut self.buckets;
        let i = *self.bucket_keys.entry(key).or_insert_with(|| {
            buckets.push((key, Geometry::default()));
            buckets.len() - 1
        });
        &mut self.buckets[i].1
    }
    /// The cell of `size` metres holding `x` and `z` (metres).
    fn cell(size: f64, x: f64, z: f64) -> [u64; 3] {
        [size, (x / size).floor(), (z / size).floor()].map(f64::to_bits)
    }
    /// A cell's name in batch keys: `{size}m{x}_{z}`.
    fn cell_name([size, x, z]: [u64; 3]) -> String {
        let [size, x, z] = [size, x, z].map(f64::from_bits);
        format!("{size}m{x}_{z}")
    }
    pub fn put(
        &mut self,
        c: u32,
        s: &Geometry,
        a: Affine,
        x: f64,
        z: f64,
        cull: Cull,
        instance: bool,
    ) {
        if !instance {
            let chunk = Chunk::Cell(Self::cell(cull.size(), x, z));
            self.bucket(chunk, c, cull).add(s, a);
            return;
        }
        self.instance("scenery", c, s, a, [x, z], cull);
    }
    /// One instance of the shared geometry `s` placed by `a`, batched by `name`, distance
    /// class and spatial chunk (around `at`, x and z in metres). Every batch of the same
    /// geometry shares one vertex buffer, so many small repeated pieces cost one mesh.
    pub fn instance(
        &mut self,
        name: &str,
        c: u32,
        s: &Geometry,
        a: Affine,
        at: [f64; 2],
        cull: Cull,
    ) {
        // The first equal geometry among those that share its fingerprint (#855).
        let geometries = &mut self.geometries;
        let shapes = self.shapes.entry(fingerprint(s)).or_default();
        let found = shapes.iter().position(|&i| *geometries[i] == *s);
        self.work.failed_comparisons += found.unwrap_or(shapes.len());
        let index = if let Some(at) = found {
            shapes[at]
        } else {
            geometries.push(Arc::new(s.clone()));
            shapes.push(geometries.len() - 1);
            geometries.len() - 1
        };
        let key = InstanceKey {
            cell: Self::cell(cull.size() * 2., at[0], at[1]),
            cull,
            kit: self.fallback,
            name: self.name(name),
            geometry: index,
        };
        let instances = &mut self.instances;
        let i = *self.instance_keys.entry(key).or_insert_with(|| {
            instances.push((key, Vec::new()));
            instances.len() - 1
        });
        self.instances[i].1.push((a, c));
    }
    pub fn finish(self) -> Vec<Group> {
        self.finish_counted().0
    }
    /// [`Self::finish`] and what the batching did.
    pub fn finish_counted(mut self) -> (Vec<Group>, BatchWork) {
        let mut groups = self.take_merged();
        let work = self.finish_instanced(&mut groups);
        (groups, work)
    }

    /// The merged groups, in the order of their names, leaving the instances to
    /// [`Self::finish_instanced`]: a page takes a task for each (#1919).
    pub(crate) fn take_merged(&mut self) -> Vec<Group> {
        let mut groups = Vec::new();
        self.work.batches = self.buckets.len() + self.instances.len();
        self.work.names += self.buckets.len();
        let mut buckets: Vec<_> = std::mem::take(&mut self.buckets)
            .into_iter()
            .map(|(key, g)| {
                let chunk = match key.chunk {
                    Chunk::All(name) => format!("all-{}", self.names[name]),
                    Chunk::Cell(cell) => Self::cell_name(cell),
                };
                let name = format!(
                    "{chunk}:{}{}:{:06x}",
                    key.cull.name(),
                    fallback_name(key.kit),
                    key.color
                );
                (name, key, g)
            })
            .collect();
        buckets.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        debug_assert!(buckets.windows(2).all(|pair| pair[0].0 != pair[1].0));
        for (name, key, g) in buckets {
            let BucketKey {
                cull,
                kit: fallback,
                color: c,
                ..
            } = key;
            if g.indices.is_empty() {
                continue;
            }
            let (min, max) = bounds(g.p.iter().copied());
            let id = format!("static-{name}");
            let draw = Draw {
                id,
                resource_key: format!("scenery:{name}"),
                geometry: Arc::new(g),
                model: matrix(ID),
                material: material(c, emissive(c)),
            };
            groups.push(Group {
                draws: vec![draw],
                cull,
                instanced: false,
                fallback,
                min,
                max,
            });
        }
        groups
    }

    /// Adds the instanced groups to the merged ones.
    pub(crate) fn finish_instanced(self, groups: &mut Vec<Group>) -> BatchWork {
        let mut work = self.work;
        for (key, instances) in self.instances {
            let InstanceKey {
                cell,
                cull,
                kit: fallback,
                name,
                geometry: index,
            } = key;
            work.names += 1;
            let key = format!(
                "{}:{}{}:{}:instance-geometry:{index}",
                Self::cell_name(cell),
                cull.name(),
                fallback_name(fallback),
                self.names[name]
            );
            let g = &self.geometries[index];
            let (min, max) = bounds(
                instances
                    .iter()
                    .flat_map(|(a, _)| g.p.iter().map(move |p| point(*a, *p))),
            );
            let resource_key = format!("scenery:instance-geometry:{index}");
            let draws = instances
                .into_iter()
                .enumerate()
                .map(|(i, (a, c))| Draw {
                    id: format!("instances:{key}:{i}"),
                    resource_key: resource_key.clone(),
                    geometry: Arc::clone(g),
                    model: matrix(a),
                    material: material(c, false),
                })
                .collect();
            groups.push(Group {
                draws,
                cull,
                instanced: true,
                fallback,
                min,
                max,
            });
        }
        work
    }
}
/// A fallback kit's suffix in batch keys.
fn fallback_name(kit: Option<Kit>) -> &'static str {
    match kit {
        None => "",
        Some(Kit::Outpost) => ":fallback-outpost",
        Some(Kit::SettlementProps) => ":fallback-settlement",
        Some(Kit::Nature) => ":fallback-nature",
        Some(Kit::Limestone) => ":fallback-limestone",
        Some(Kit::Climbing) => ":fallback-climbing",
        Some(Kit::Crag) => ":fallback-crag",
        Some(Kit::Workings) => ":fallback-workings",
        // Graybox fallbacks are animated parts (`Motion::Fallback`), never batched.
        Some(Kit::Graybox(_)) => ":fallback-graybox",
    }
}
pub(crate) fn bounds(points: impl Iterator<Item = V>) -> ([f64; 2], [f64; 2]) {
    points.fold(
        ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
        |(mut lo, mut hi), p| {
            for (i, j) in [0, 2].into_iter().enumerate() {
                lo[i] = lo[i].min(p[j]);
                hi[i] = hi[i].max(p[j]);
            }
            (lo, hi)
        },
    )
}
