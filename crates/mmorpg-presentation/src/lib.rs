//! Shared procedural presentation for Greyhaven Vale (#184).
//!
//! One implementation builds the static world both clients draw: vertex-coloured
//! terrain and its far ring, plaza/farmland patches, road ribbons, lake beds and
//! water, and a low-poly model for every scenery prop. The native client lowers
//! these draws to wgpu meshes; `mmorpg-wasm` exports the same draws to the
//! browser renderer. Geometry is built once per scenery value and never copied
//! per frame: [`StaticScene::shown`] only tells which animated parts are drawn and
//! [`StaticScene::motion`] only computes their transforms.
//!
//! Every terrain zone is drawn from its own files: its world dressing
//! ([`world_dressing::placed`], `content/<zone>/dressing/`) and its look
//! ([`look::Look::of_zone`], `content/<zone>/looks/<zone>.json`), Greyhaven's where a zone has none
//! (#2102).
//!
//! [`units`] draws units under the earlier combat rules: imported figures and procedural
//! props, their effects and clip choice. A fighter under the fresh rules is
//! not posed here: its skeleton and combat motions belong to `sim-fight`, and the
//! picture takes them as given (ADR 0025, Atlas 5.2.i1914).
//!
//! This is presentation: it reads `mmorpg-scenery`, never feeds gameplay, and
//! network hosts never depend on it.
#![forbid(unsafe_code)]

pub mod ambient;
pub mod ambient_life;
pub mod assets;
pub mod audio;
pub mod batching;
mod brook;
pub mod buildings;
mod cliffs;
pub mod climbing;
pub mod clock;
pub mod colour;
pub mod composition;
pub mod crag;
pub mod enclosed;
#[cfg(test)]
mod fetched_bundles;
mod fine;
pub mod foliage;
pub mod geometry;
pub mod grading;
pub mod grass;
pub mod ground;
mod handholds;
pub mod lighting;
pub mod lights;
pub mod livestock;
pub mod load_graph;
pub mod lod;
pub mod look;
pub mod minimap;
pub mod mist;
pub mod nature;
pub mod outpost_kit;
pub mod particles;
mod props;
pub mod quality;
pub mod river;
pub mod settlement_props;
pub mod spell_particles;
pub mod structures;
pub mod summoned;
pub mod surface;
pub mod surface_detail;
mod terrain;
pub mod terrain_patch;
pub mod tiles;
pub mod units;
pub mod water;
pub mod weather;
pub mod world_dressing;

use std::sync::Arc;

use geometry::{Affine, Geometry, compose, ry, rz, scale, translate};
use mmorpg_scenery::{Scenery, TerrainGrid};

pub use batching::Cull;
pub use props::{DrawnPart, climbs_up, drawn_parts, prop_frame};

/// Terrain samples are four metres apart.
pub const TERRAIN_STEP_UNITS: i32 = 400;

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// Linear 0–1 channels of the authored sRGB colour.
    pub color: [f32; 3],
    pub emissive: [f32; 3],
    pub opacity: f32,
    pub unlit: bool,
    pub double_sided: bool,
    /// The textured ground layer this terrain draw shows, or `None` for a plain material.
    pub ground: Option<ground::Ground>,
    /// A water surface (#1342): drawn with the renderer's water material, which shows the
    /// opaque bed through it by depth; `color` and `opacity` are then unused.
    pub water: Option<water::Water>,
}

/// One draw: immutable shared geometry, a column-major model matrix and a material.
#[derive(Clone, Debug)]
pub struct Draw {
    pub id: String,
    /// Stable identity of `geometry`; equal keys always carry equal geometry.
    pub resource_key: String,
    pub geometry: Arc<Geometry>,
    pub model: [f32; 16],
    pub material: Material,
}

/// A static group's draws are built ahead of its cull distance by this much (#526).
pub const GROUP_PREFETCH_METRES: f64 = 40.;
/// A static group's draws are dropped once the camera is this far beyond its cull distance
/// (#526), so walking along a border does not build them again and again.
pub const GROUP_RETAIN_METRES: f64 = 64.;
/// Groups this close to the eye are built before the first frame; the rest stream in (#526).
pub const GROUP_ENTRY_METRES: f64 = 72.;
/// How many static groups a streaming client builds per frame (#526).
pub const GROUP_BUILDS_PER_FRAME: usize = 8;

/// Draws hidden together beyond their cull class's camera distance.
#[derive(Clone, Debug)]
pub struct Group {
    pub draws: Vec<Draw>,
    pub cull: Cull,
    /// Whether the group shares one geometry across many instance transforms.
    pub instanced: bool,
    /// The kit whose procedural stand-in the group is: hidden while the client draws it.
    pub fallback: Option<Kit>,
    /// XZ bounds of the group's vertices, in metres.
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl Group {
    /// Whether the group is drawn for the camera eye (XZ, metres): within its class's
    /// distance, and not the fallback of a kit the client draws (`kits`).
    #[must_use]
    pub fn shown(&self, eye: [f32; 3], kits: Kits) -> bool {
        !self.fallback.is_some_and(|kit| kits.draws(kit)) && self.visible(eye)
    }

    /// Whether the group is within its class's distance of the camera eye (XZ, metres).
    #[must_use]
    pub fn visible(&self, eye: [f32; 3]) -> bool {
        self.distance(eye) <= self.cull.reach()
    }

    /// The group as a streamed site (#526) for the camera eye and the drawn `kits`: its class's
    /// reach bounds what must be resident to draw it, and the fallback of a drawn kit is dropped.
    #[must_use]
    pub fn site(&self, eye: [f32; 3], kits: Kits) -> tiles::Site {
        let reach = if self.fallback.is_some_and(|kit| kits.draws(kit)) {
            f64::NEG_INFINITY
        } else {
            self.cull.reach()
        };
        let distance = self.distance(eye);
        tiles::Site {
            distance,
            near: reach,
            prefetch: reach + GROUP_PREFETCH_METRES,
            evict: reach + GROUP_RETAIN_METRES,
            always: false,
            essential: distance <= GROUP_ENTRY_METRES,
        }
    }

    /// XZ distance (metres) from the camera eye to the group's bounding circle.
    #[must_use]
    pub fn distance(&self, eye: [f32; 3]) -> f64 {
        let centre = [
            (self.min[0] + self.max[0]) / 2.,
            (self.min[1] + self.max[1]) / 2.,
        ];
        // `sqrt` rather than `hypot`, which is a slow software routine in wasm; the static scene
        // streams every group by this each frame.
        let (w, d) = (self.max[0] - self.min[0], self.max[1] - self.min[1]);
        let (x, z) = (centre[0] - f64::from(eye[0]), centre[1] - f64::from(eye[2]));
        (x * x + z * z).sqrt() - (w * w + d * d).sqrt() / 2.
    }
}

/// How an animated part moves.
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
pub enum Motion {
    /// Windmill sails turn about their hub: the stand-in for the `greyhaven-workings` kit's
    /// ([`units::UnitFrame::pieces`]), hidden once the client draws that kit.
    Sail { hub: [f64; 3], yaw: f64 },
    /// Cosmetic stream or waterfall foam flowing between authored endpoints.
    Flow {
        start: [f64; 3],
        end: [f64; 3],
        period: f64,
        phase: f64,
    },
    /// A campfire flame flickers and turns.
    Flame { base: [f64; 3], seed: f64 },
    /// A cave roof (#159) stands at `at` (metres) and is cut away while the viewer's feet are
    /// under it: inside the XZ rect `[min, max]` and below its base.
    Roof {
        at: [f64; 3],
        min: [f64; 2],
        max: [f64; 2],
    },
    /// The procedural stand-in for an asset-tooling `kit`'s models, standing at `frame`: drawn
    /// only while the client does not draw the kit (not yet loaded, or failed to load).
    Fallback { frame: Affine, kit: Kit },
}

/// An asset-tooling bundle the clients draw over a procedural fallback.
#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Deserialize, serde::Serialize,
)]
pub enum Kit {
    /// The Outpost kit buildings (#420); their blockouts are the fallback.
    Outpost,
    /// The market square's settlement props (#421); boxes of their collision proxies are the
    /// fallback.
    SettlementProps,
    /// Graybox level geometry (#552), by its index in the scenery's props: the fallback for a
    /// composition kit's piece over that body (the Battle Royale fortress kit, #591).
    Graybox(usize),
    /// The `greyhaven-nature` trees and bushes (#49, [`nature`]); the procedural trees and bushes
    /// are the fallback.
    Nature,
    /// The `limestone-rocks` blocks the nature-drawn rocks are (asset-tooling#536,
    /// [`nature::LIMESTONE_ROCKS`]), a bundle of its own: the procedural rocks are the fallback,
    /// hidden only once that bundle is drawn (#1011).
    Limestone,
    /// The climbing kit's ladders and ropes (#621, [`climbing`]); the procedural ladders and
    /// ropes are the fallback.
    Climbing,
    /// The crag kit's rock modules over the highland crags (#668, [`crag`]) and the outcrops
    /// the world dressing places (#683, [`world_dressing`]); the plain rock boxes with their
    /// worn handholds and the outcrops' collision surfaces are the fallback.
    Crag,
    /// The `greyhaven-workings` kit over the procedural tents, stockades, graves, docks, mines
    /// and watchtowers ([`world_dressing`]), which are the fallback.
    Workings,
}

/// Which kits a client draws; the static scene hides a drawn kit's fallback.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Kits<'a> {
    pub outpost: bool,
    pub settlement_props: bool,
    /// The graybox props ([`Kit::Graybox`], sorted) a drawn composition kit dresses
    /// ([`composition::Dressing::props`]); empty while no such kit is drawn.
    pub dressed: &'a [usize],
    pub nature: bool,
    pub limestone: bool,
    pub climbing: bool,
    pub crag: bool,
    pub workings: bool,
}

impl Kits<'_> {
    /// Every kit drawn: the native client embeds them all.
    pub const ALL: Self = Self {
        outpost: true,
        settlement_props: true,
        dressed: &[],
        nature: true,
        limestone: true,
        climbing: true,
        crag: true,
        workings: true,
    };

    #[must_use]
    pub fn draws(self, kit: Kit) -> bool {
        match kit {
            Kit::Outpost => self.outpost,
            Kit::SettlementProps => self.settlement_props,
            Kit::Graybox(prop) => self.dressed.binary_search(&prop).is_ok(),
            Kit::Nature => self.nature,
            Kit::Limestone => self.limestone,
            Kit::Climbing => self.climbing,
            Kit::Crag => self.crag,
            Kit::Workings => self.workings,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Animated {
    /// Geometry in the part's own frame; [`StaticScene::motion`] places it.
    pub draws: Vec<Draw>,
    pub motion: Motion,
}

/// Everything static both clients draw for one scenery value.
#[derive(Clone, Debug)]
pub struct StaticScene {
    /// `scenery:<content revision>:<geometry hash>`; prefixes every ID and resource key.
    pub prefix: String,
    pub groups: Vec<Group>,
    pub water: Vec<Draw>,
    pub animated: Vec<Animated>,
    /// The terrain grid in visual tiles with two levels of detail (#526).
    pub terrain: tiles::Tiles,
}

/// [`StaticScene::skeleton`]'s serialized form; `W` borrows the weights to serialize them.
#[derive(serde::Deserialize, serde::Serialize)]
struct Skeleton<W = ground::Weights> {
    prefix: String,
    groups: Vec<GroupSkeleton>,
    motions: Vec<Motion>,
    /// The terrain's overlay weights, most of the cost of its tiles.
    weights: W,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct GroupSkeleton {
    cull: Cull,
    instanced: bool,
    fallback: Option<Kit>,
    min: [f64; 2],
    max: [f64; 2],
}

/// Builds the static scene in independently schedulable pieces. Native callers drain the same
/// builder synchronously; the browser yields between steps while preparing a projection.
#[derive(Default)]
pub struct SceneBuild {
    step: usize,
    batcher: batching::Batcher,
    props: props::PropBuild,
    groups: Vec<Group>,
    /// The batcher's merged groups are in `groups`; its instances are not yet.
    merged: bool,
    brook: Vec<Group>,
    water: Vec<Draw>,
    animated: Vec<Animated>,
    /// The terrain tiles while they are built in pieces.
    tiles: Option<tiles::TilesBuild>,
    terrain: Option<tiles::Tiles>,
    seed: Option<(String, ground::Weights)>,
    prefix: Option<String>,
    far: usize,
    work: batching::BatchWork,
}

impl SceneBuild {
    /// Reuse the canonical identity and terrain weights already derived in the browser's
    /// scenery worker for this content. Geometry is still built through the same draw owners.
    pub fn seed(&mut self, bytes: &[u8], scenery: &Scenery) {
        let Ok(scene) = postcard::from_bytes::<Skeleton>(bytes) else {
            return;
        };
        let revision = format!("scenery:{}:", scenery.content_revision);
        let grid = scenery.terrain_grid(TERRAIN_STEP_UNITS);
        if scene.prefix.starts_with(&revision) && scene.weights.fits(grid.columns * grid.rows) {
            self.seed = Some((scene.prefix, scene.weights));
        }
    }

    /// The named work the next slice performs, for the browser entry report.
    pub fn phase(&self) -> &'static str {
        [
            "water",
            "props",
            "ground cover",
            "brook",
            "batching",
            "cliffs",
            "terrain layers",
            "far tiles",
            "small chunks",
            "large chunks",
            "scene assembly",
        ]
        .get(self.step)
        .copied()
        .unwrap_or("scene assembly")
    }

    fn batch_step(&mut self, scenery: &Scenery, grid: &TerrainGrid) {
        match self.step {
            0 => self.water = terrain::build(&mut self.batcher, scenery, grid),
            1 => {
                if !props::build(
                    &mut self.props,
                    &mut self.batcher,
                    scenery,
                    grid,
                    &mut self.animated,
                ) {
                    return;
                }
            }
            2 => props::ground_cover(&mut self.batcher, scenery, grid),
            3 => {
                self.brook = brook::build(
                    &mut self.batcher,
                    scenery,
                    grid,
                    &mut self.water,
                    &mut self.animated,
                )
            }
            4 => {
                lights::cave_torches(&mut self.batcher, scenery);
            }
            _ => {
                if !self.merged {
                    self.groups = self.batcher.take_merged();
                    self.merged = true;
                    return;
                }
                self.work = std::mem::take(&mut self.batcher).finish_instanced(&mut self.groups);
            }
        }
        self.step += 1;
    }

    /// Advances one piece, returning the finished scene once. Use one builder per scenery.
    pub fn advance(&mut self, scenery: &Scenery) -> Option<StaticScene> {
        let grid = scenery.terrain_grid(TERRAIN_STEP_UNITS);
        match self.step {
            0..6 => {
                self.batch_step(scenery, &grid);
                return None;
            }
            6 => {
                self.groups.extend(cliffs::groups(scenery));
                self.groups.append(&mut self.brook);
                self.groups.extend(outpost_kit::fallbacks(scenery));
                self.groups.extend(outpost_kit::west_lane_windows(scenery));
            }
            7 => {
                // The tiles in pieces (#1919: in one, the browser's page blocked for 700 ms).
                if self.tiles.is_none() {
                    let weights = if let Some((prefix, weights)) = self.seed.take() {
                        self.prefix = Some(prefix);
                        weights
                    } else {
                        ground::weights(scenery, &grid)
                    };
                    self.tiles = Some(tiles::TilesBuild::new(weights));
                    return None;
                }
                let built = self
                    .tiles
                    .as_mut()
                    .and_then(|build| build.advance(scenery, &grid))?;
                self.tiles = None;
                self.terrain = Some(built);
            }
            8 => {
                let terrain = self
                    .terrain
                    .as_mut()
                    .expect("tiles prepared in preceding step");
                let end = (self.far + 24).min(terrain.tiles.len());
                for index in self.far..end {
                    terrain.tiles[index].far = terrain.far_level(index);
                }
                self.far = end;
                if end < terrain.tiles.len() {
                    return None;
                }
            }
            9 | 10 => {
                let terrain = self.terrain.as_mut().expect("far tiles prepared");
                terrain
                    .chunks
                    .push(terrain.merge_far(tiles::CHUNK_SIDES[self.step - 9]));
            }
            _ => {
                return Some(StaticScene::assembled(
                    scenery,
                    std::mem::take(&mut self.groups),
                    std::mem::take(&mut self.water),
                    std::mem::take(&mut self.animated),
                    self.terrain.take().expect("finished terrain"),
                    self.prefix.take(),
                ));
            }
        }
        self.step += 1;
        None
    }
}

/// What one [`SkeletonBuild::advance`] did.
pub enum SkeletonStep {
    /// It built a piece; more follow.
    More,
    /// The scene is built.
    Built(Box<StaticScene>),
    /// The skeleton is damaged or another content revision's.
    Refused,
}

/// [`StaticScene::from_skeleton`] in pieces (#1919): the skeleton decoded, then its terrain tiles a
/// few dozen at a time. The browser's page realizes the scene its world-build worker derived one
/// piece per task, so it never blocks on the whole (400 ms in one).
#[derive(Default)]
pub struct SkeletonBuild {
    decoded: Option<(Skeleton<()>, tiles::TilesBuild)>,
}

impl SkeletonBuild {
    /// Builds the next piece of `scenery`'s scene from its skeleton `bytes`, the same every call.
    pub fn advance(&mut self, bytes: &[u8], scenery: &Scenery) -> SkeletonStep {
        let grid = scenery.terrain_grid(TERRAIN_STEP_UNITS);
        if self.decoded.is_none() {
            let Ok(skeleton) = postcard::from_bytes::<Skeleton>(bytes) else {
                return SkeletonStep::Refused;
            };
            let revision = format!("scenery:{}:", scenery.content_revision);
            if !skeleton.prefix.starts_with(&revision)
                || !skeleton.weights.fits(grid.columns * grid.rows)
            {
                return SkeletonStep::Refused;
            }
            let Skeleton {
                prefix,
                groups,
                motions,
                weights,
            } = skeleton;
            let parts = Skeleton {
                prefix,
                groups,
                motions,
                weights: (),
            };
            self.decoded = Some((parts, tiles::TilesBuild::new(weights)));
            return SkeletonStep::More;
        }
        let (_, tiles) = self.decoded.as_mut().expect("decoded above");
        let Some(terrain) = tiles.advance(scenery, &grid) else {
            return SkeletonStep::More;
        };
        let (skeleton, _) = self.decoded.take().expect("decoded above");
        SkeletonStep::Built(Box::new(StaticScene::from_parts(skeleton, terrain)))
    }
}

impl StaticScene {
    #[must_use]
    pub fn new(scenery: &Scenery) -> Self {
        let mut builder = SceneBuild::default();
        loop {
            if let Some(scene) = builder.advance(scenery) {
                return scene;
            }
        }
    }

    fn assembled(
        scenery: &Scenery,
        mut groups: Vec<Group>,
        mut water: Vec<Draw>,
        mut animated: Vec<Animated>,
        mut terrain: tiles::Tiles,
        prefix: Option<String>,
    ) -> Self {
        let prefix = prefix.unwrap_or_else(|| {
            let hash = identity(
                groups
                    .iter()
                    .flat_map(|group| &group.draws)
                    .chain(&water)
                    .chain(animated.iter().flat_map(|part| &part.draws))
                    .chain(terrain.tiles.iter().flat_map(|tile| &tile.far)),
                &terrain,
            );
            format!("scenery:{}:{hash:016x}", scenery.content_revision)
        });
        for draw in groups
            .iter_mut()
            .flat_map(|group| &mut group.draws)
            .chain(&mut water)
            .chain(animated.iter_mut().flat_map(|part| &mut part.draws))
        {
            reprefix(&mut draw.resource_key, &prefix);
            reprefix(&mut draw.id, &prefix);
        }
        terrain.set_prefix(&prefix);
        Self {
            prefix,
            groups,
            water,
            animated,
            terrain,
        }
    }

    /// What batching `scenery`'s static scene does (#855): the work counters of
    /// `.performance/contract.json`'s `static-scene-batching`, from the same batching as
    /// [`Self::new`].
    #[must_use]
    pub fn batch_work(scenery: &Scenery) -> batching::BatchWork {
        let grid = scenery.terrain_grid(TERRAIN_STEP_UNITS);
        let mut build = SceneBuild::default();
        while build.step < 6 {
            build.batch_step(scenery, &grid);
        }
        build.work
    }

    /// The scene without its geometry (#855), serialized: the prefix, every group's cull class,
    /// fallback and bounds, every animated part's motion and the terrain's overlay weights. A
    /// client that hands the draws to its renderer elsewhere rebuilds the rest with
    /// [`Self::from_skeleton`].
    #[must_use]
    pub fn skeleton(&self) -> Vec<u8> {
        let skeleton = Skeleton {
            prefix: self.prefix.clone(),
            groups: self
                .groups
                .iter()
                .map(|group| GroupSkeleton {
                    cull: group.cull,
                    instanced: group.instanced,
                    fallback: group.fallback,
                    min: group.min,
                    max: group.max,
                })
                .collect(),
            motions: self.animated.iter().map(|part| part.motion).collect(),
            weights: self.terrain.weights(),
        };
        // Room for the packed weights up front, so the ~48 MB are not regrown and copied (#855).
        let room =
            skeleton.weights.packed_len() + 64 * (skeleton.groups.len() + skeleton.motions.len());
        postcard::to_extend(&skeleton, Vec::with_capacity(room))
            .expect("the scene skeleton is plain data")
    }

    /// The scene of `scenery` from its [`Self::skeleton`] `bytes`, without draws: no group,
    /// water or animated part carries geometry, so motion, visibility, streaming, lights and
    /// the terrain tiles (built here over the skeleton's weights) answer as [`Self::new`]'s
    /// would, but nothing static is drawn. The tiles hold no far levels or far
    /// chunks either: such a client receives them where the scene was derived, or builds one
    /// with [`tiles::Tiles::far_level`] (#855). `None` for damaged bytes or another content
    /// revision's.
    #[must_use]
    pub fn from_skeleton(bytes: &[u8], scenery: &Scenery) -> Option<Self> {
        let mut build = SkeletonBuild::default();
        loop {
            match build.advance(bytes, scenery) {
                SkeletonStep::More => {}
                SkeletonStep::Built(scene) => return Some(*scene),
                SkeletonStep::Refused => return None,
            }
        }
    }

    /// The scene of a decoded `skeleton` over its finished `terrain` tiles ([`Self::from_skeleton`]).
    fn from_parts(skeleton: Skeleton<()>, mut terrain: tiles::Tiles) -> Self {
        terrain.set_prefix(&skeleton.prefix);
        Self {
            prefix: skeleton.prefix,
            groups: skeleton
                .groups
                .into_iter()
                .map(|group| Group {
                    draws: Vec::new(),
                    cull: group.cull,
                    instanced: group.instanced,
                    fallback: group.fallback,
                    min: group.min,
                    max: group.max,
                })
                .collect(),
            water: Vec::new(),
            animated: skeleton
                .motions
                .into_iter()
                .map(|motion| Animated {
                    draws: Vec::new(),
                    motion,
                })
                .collect(),
            terrain,
        }
    }

    /// Height of the rendered terrain triangles at `(x, z)` metres, in metres.
    #[must_use]
    pub fn surface_y(&self, x: f64, z: f64) -> f64 {
        terrain::surface(self.terrain.grid(), x, z)
    }

    /// The rendered terrain's surface alone, shared.
    #[must_use]
    pub fn land(&self) -> Land {
        Land(Some(self.terrain.shared_grid()))
    }

    /// Model matrices of the animated parts at a cosmetic clock, one per
    /// [`Self::animated`] entry; without motion every part holds its rest pose.
    #[must_use]
    pub fn motion(&self, seconds: f64, animate: bool) -> Vec<[f32; 16]> {
        let t = if animate && seconds.is_finite() {
            seconds
        } else {
            0.
        };
        self.animated
            .iter()
            .map(|part| geometry::matrix(motion(part.motion, t, animate)))
            .collect()
    }

    /// Whether each animated part is drawn for the `viewer`'s feet (metres), one per
    /// [`Self::animated`] entry: a cave roof is cut away while the viewer stands under it, and
    /// a kit's fallback ([`Motion::Fallback`]) is hidden while the client draws that kit
    /// (`kits`).
    #[must_use]
    pub fn shown(&self, viewer: Option<[f64; 3]>, kits: Kits) -> Vec<bool> {
        self.animated
            .iter()
            .map(|part| match part.motion {
                Motion::Roof { at, min, max } => !viewer.is_some_and(|[x, y, z]| {
                    (min[0]..=max[0]).contains(&x) && (min[1]..=max[1]).contains(&z) && y < at[1]
                }),
                Motion::Fallback { kit, .. } => !kits.draws(kit),
                Motion::Sail { .. } => !kits.workings,
                _ => true,
            })
            .collect()
    }
}

fn motion(motion: Motion, t: f64, animate: bool) -> Affine {
    match motion {
        Motion::Fallback { frame, .. } => frame,
        Motion::Roof { at, .. } => translate(at[0], at[1], at[2]),
        Motion::Flow {
            start,
            end,
            period,
            phase,
        } => {
            let f = (t / period + phase).rem_euclid(1.);
            let p = std::array::from_fn::<_, 3, _>(|i| start[i] + (end[i] - start[i]) * f);
            translate(p[0], p[1], p[2])
        }
        Motion::Sail { hub, yaw } => compose(&[
            translate(hub[0], hub[1], hub[2]),
            ry(yaw),
            rz(t * units::SAIL_RADIANS_PER_SECOND),
        ]),
        Motion::Flame { base, seed } => {
            let flicker = if animate {
                [
                    1. + 0.1 * (t * 9.1 + seed).sin(),
                    1. + 0.18 * (t * 7.3 + seed * 2.).sin() * (t * 3.1).sin(),
                    1. + 0.1 * (t * 8.3).cos(),
                ]
            } else {
                [1.; 3]
            };
            compose(&[
                translate(base[0], base[1], base[2]),
                ry(t * 0.7),
                scale(flicker[0], flicker[1], flicker[2]),
            ])
        }
    }
}

/// `text` with its first `scenery` replaced by `prefix`, in place (#855): as
/// `text.replacen("scenery", prefix, 1)`, without building a new string for every draw.
pub(crate) fn reprefix(text: &mut String, prefix: &str) {
    if let Some(at) = text.find("scenery") {
        text.replace_range(at..at + "scenery".len(), prefix);
    }
}

/// The rendered terrain's surface ([`StaticScene::land`]); flat at 0 m without one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Land(Option<std::sync::Arc<mmorpg_scenery::TerrainGrid>>);

impl Land {
    /// Its height at `(x, z)` metres, in metres.
    #[must_use]
    pub fn surface_y(&self, x: f64, z: f64) -> f64 {
        self.0
            .as_ref()
            .map_or(0., |grid| terrain::surface(grid, x, z))
    }
}

/// A hash over every draw's identity, placement, material and unique geometry, then the
/// terrain's near-level inputs ([`tiles::Tiles::hash`]).
fn identity<'a>(draws: impl Iterator<Item = &'a Draw>, terrain: &tiles::Tiles) -> u64 {
    let mut hash = Identity(0xcbf2_9ce4_8422_2325);
    let mut seen = std::collections::BTreeSet::new();
    for draw in draws {
        hash.text(&draw.id);
        hash.f32s(&draw.model);
        hash.f32s(&draw.material.color);
        hash.f32s(&draw.material.emissive);
        hash.f32s(&[draw.material.opacity]);
        if let Some(ground) = draw.material.ground {
            hash.text(ground.layer.name());
            hash.word(u64::from(ground.overlay) | u64::from(ground.far) << 1);
        }
        if seen.insert(draw.resource_key.as_str()) {
            let g = &draw.geometry;
            for values in [
                g.p.as_flattened(),
                g.n.as_flattened(),
                g.colors.as_flattened(),
                g.uv.as_flattened(),
                g.tangents.as_flattened(),
                &g.alpha,
                g.water.as_flattened(),
            ] {
                hash.narrowed(values);
            }
            for pair in g.indices.chunks(2) {
                hash.word(
                    pair.iter()
                        .rev()
                        .fold(0, |word, &i| word << 32 | u64::from(i)),
                );
            }
        }
    }
    terrain.hash(&mut hash);
    hash.finish()
}

/// [`identity`]'s hash, fed one 64-bit word at a time over plain slices (#855): byte-at-a-time
/// FNV-1a over chained iterators of the geometry and the terrain's weights cost the browser's
/// scene derivation ~190 ms in wasm. Rotate, xor and multiply per word (as `FxHasher`), then
/// splitmix64's finalizer, so every input bit reaches every output bit.
pub(crate) struct Identity(u64);

impl Identity {
    pub(crate) fn word(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    pub(crate) fn f64s(&mut self, values: &[f64]) {
        self.each(values, |value| value.to_bits());
    }

    /// One `word` per value, in blocks through a call of their own: a wasm engine runs a long
    /// loop in its baseline tier until the call returns (V8's Liftoff, twice as slow here),
    /// and switches to its optimized code between calls (#855).
    pub(crate) fn each<T>(&mut self, values: &[T], word: impl Fn(&T) -> u64 + Copy) {
        #[inline(never)]
        fn block<T>(hash: &mut Identity, values: &[T], word: impl Fn(&T) -> u64) {
            for value in values {
                hash.word(word(value));
            }
        }
        for values in values.chunks(4096) {
            block(self, values, word);
        }
    }

    fn f32s(&mut self, values: &[f32]) {
        for pair in values.chunks(2) {
            self.word(
                pair.iter()
                    .rev()
                    .fold(0, |word, value| word << 32 | u64::from(value.to_bits())),
            );
        }
    }

    /// `values` as the `f32`s the clients draw, two to a word.
    fn narrowed(&mut self, values: &[f64]) {
        let (pairs, rest) = values.as_chunks::<2>();
        self.each(pairs, |[a, b]| {
            u64::from((*a as f32).to_bits()) | u64::from((*b as f32).to_bits()) << 32
        });
        for value in rest {
            self.word(u64::from((*value as f32).to_bits()));
        }
    }

    /// `text`'s length, then its bytes in little-endian words (the last one zero-padded).
    fn text(&mut self, text: &str) {
        self.word(text.len() as u64);
        for chunk in text.as_bytes().chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.word(u64::from_le_bytes(word));
        }
    }

    fn finish(self) -> u64 {
        mmorpg_core::rng::splitmix64_finish(self.0)
    }
}
