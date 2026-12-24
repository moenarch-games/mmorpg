//! The shared static world (`mmorpg-presentation`, #184) for the browser renderer.
//!
//! The browser draws exactly the draws the native client lowers: the same
//! terrain, roads, water and prop geometry, IDs, resource keys, transforms and
//! materials. The layout is JSON (format [`STATIC_SCENE_FORMAT`]); bulk numbers travel as typed arrays:
//!
//! - **geometries**: one entry per distinct resource, with offsets into
//!   [`vertices`] (positions, then normals, then linear vertex colours when
//!   `colored`, three floats per vertex each; then, for a textured ground layer (#525),
//!   or a stream's water surface (#1342), texture coordinates and tangents when `textured`,
//!   two and four floats per vertex, weights when `weighted`, one per vertex, and a stream's
//!   water inputs when `flowing` (#1530), its local current factor and foam allowance, two
//!   per vertex) and [`indices`];
//! - **groups**: static colour batches (`instanced: false`, one draw) and
//!   instance groups (one draw per placement), with their cull class and XZ
//!   bounds; each draw names its geometry, a model matrix index into
//!   [`models`] (16 column-major floats) and its material;
//! - **water** draws (a water surface's draw carries its `water` material, #1342) and
//!   **animated** parts, whose matrices [`motion`] computes per frame.
//!
//! Geometry is built once per page; nothing here is gameplay, and the local
//! zone host never reads it.

use mmorpg_presentation::geometry::Geometry;
use mmorpg_presentation::tiles::{BUILDS_PER_FRAME, Level, Streamer};
use mmorpg_presentation::{Cull, Draw, SkeletonBuild, SkeletonStep, StaticScene};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use wasm_bindgen::prelude::wasm_bindgen;

use crate::scenery::{PerZone, hosted_scenery, presented_zone};

pub const STATIC_SCENE_FORMAT: &str = "mmorpg.static-scene";

static SCENE: PerZone<StaticScene> = PerZone::new();
/// A skeleton seeded by [`seed`], which the scene is rebuilt from instead of derived.
static SKELETON: PerZone<Vec<u8>> = PerZone::new();
static BUFFERS: PerZone<SceneBuffers> = PerZone::new();

/// `kit`'s name in the browser's drawn kits, as a group's `fallback` and a placed kit's
/// `standIn` give it.
#[must_use]
pub fn fallback_name(kit: mmorpg_presentation::Kit) -> &'static str {
    match kit {
        mmorpg_presentation::Kit::Outpost => "outpost",
        mmorpg_presentation::Kit::SettlementProps => "settlementProps",
        mmorpg_presentation::Kit::Nature => "nature",
        mmorpg_presentation::Kit::Limestone => "limestone",
        mmorpg_presentation::Kit::Climbing => "climbing",
        mmorpg_presentation::Kit::Crag => "crag",
        // Graybox fallbacks are animated parts per body, never batched groups.
        mmorpg_presentation::Kit::Graybox(_) => "fortress",
    }
}

#[must_use]
pub fn hosted_static_scene() -> &'static StaticScene {
    SCENE.get(|_| {
        let scenery = hosted_scenery();
        SKELETON
            .peek()
            .and_then(|skeleton| StaticScene::from_skeleton(skeleton, scenery))
            .unwrap_or_else(|| StaticScene::new(scenery))
    })
}

/// The seeded scene's realization while it runs in pieces ([`advance_seeded`]), and for which
/// presented zone.
static SEEDED_BUILD: Mutex<Option<(mmorpg_core::ZoneId, SkeletonBuild)>> = Mutex::new(None);

/// Realizes the seeded scene one piece at a time (#1919): its skeleton decoded, then its terrain
/// tiles a few dozen at a time, so the page's first read of the scene ([`hosted_static_scene`])
/// finds it built instead of building it in one 400 ms task. True once nothing is left: the scene
/// is built, or nothing was seeded or the seed was refused (its first read then derives it).
pub fn advance_seeded() -> bool {
    if SCENE.peek().is_some() {
        return true;
    }
    let Some(skeleton) = SKELETON.peek() else {
        return true;
    };
    let zone = presented_zone();
    let mut build = SEEDED_BUILD.lock().unwrap_or_else(PoisonError::into_inner);
    if build.as_ref().is_none_or(|(built, _)| *built != zone) {
        *build = Some((zone, SkeletonBuild::default()));
    }
    let (_, pieces) = build.as_mut().expect("started above");
    match pieces.advance(skeleton, hosted_scenery()) {
        SkeletonStep::More => false,
        SkeletonStep::Built(scene) => {
            *build = None;
            let _ = SCENE.seed(*scene);
            true
        }
        SkeletonStep::Refused => {
            *build = None;
            true
        }
    }
}

/// About the heap the world-build worker's whole derivation peaks at (#855): the zone content,
/// terrain grids and scenery (~60 MB) and the static scene with its encoded buffers (~650 MB).
const DERIVATION_HEAP: usize = 720 << 20;

/// Grows the module's memory once to about the derivation's peak, which its allocator then
/// keeps (#855). The allocator (dlmalloc) grows the memory by just the shortfall of each
/// allocation it cannot place, a 64 KiB page at a time for small ones, and every grow is a call
/// into the engine: the worker's derivation grew it thousands of times, ~270 ms of the static
/// scene's ~1.9 s in wasm on V8. A block freed at the top of the heap stays the allocator's, as
/// it never returns memory, so later allocations take it without growing. Pages stay untouched,
/// so no physical memory, until used. A derivation that outgrows it grows as before.
pub fn reserve_derivation_heap() {
    drop(std::hint::black_box(Vec::<u8>::with_capacity(
        DERIVATION_HEAP,
    )));
}

/// Reuses the scene another instance of this module derived for the presented content (#855:
/// the page's derivation worker): its [`StaticScene::skeleton`] and its encoded buffers, so this
/// instance builds only the terrain tiles, on first use. False, nothing seeded, for another
/// content revision's or once the scene was built.
#[must_use]
pub fn seed(skeleton: Vec<u8>, buffers: SceneBuffers) -> bool {
    let prefix = format!(
        "{{\"format\":\"{STATIC_SCENE_FORMAT}\",\"prefix\":\"scenery:{}:",
        hosted_scenery().content_revision
    );
    if SCENE.peek().is_some() || BUFFERS.peek().is_some() || !buffers.0.starts_with(&prefix) {
        return false;
    }
    SKELETON.seed(skeleton) && BUFFERS.seed(buffers)
}

/// The hosted scene's [`StaticScene::skeleton`], for [`seed`] in another instance.
#[must_use]
pub fn skeleton() -> Vec<u8> {
    hosted_static_scene().skeleton()
}

/// Where the hosted scene's grass grows, built on the first cell asked for, from a seeded
/// [`grass_seed`] when another instance derived it (#855).
#[must_use]
pub fn hosted_grass() -> &'static mmorpg_presentation::grass::Grass {
    static GRASS: PerZone<mmorpg_presentation::grass::Grass> = PerZone::new();
    GRASS.get(|_| {
        let (scene, scenery) = (hosted_static_scene(), hosted_scenery());
        GRASS_SEED
            .peek()
            .and_then(|seed| mmorpg_presentation::grass::Grass::from_seed(seed, scene, scenery))
            .unwrap_or_else(|| mmorpg_presentation::grass::Grass::new(scene, scenery))
    })
}

/// A [`grass_seed`] seeded by [`seed_grass`], which the grass is rebuilt from instead of derived.
static GRASS_SEED: PerZone<Vec<u8>> = PerZone::new();

/// The hosted grass's per-sample fields (`Grass::seed`), for [`seed_grass`] in another instance.
#[must_use]
pub fn grass_seed() -> Vec<u8> {
    hosted_grass().seed(hosted_static_scene())
}

/// Reuses the grass another instance of this module derived for the presented content (#855):
/// false, nothing seeded, once a seed was given. A seed of another scene is ignored on first use.
#[must_use]
pub fn seed_grass(seed: Vec<u8>) -> bool {
    GRASS_SEED.seed(seed)
}

/// Every terrain tile's far level another instance derived (#855), packed by [`pack`] one after
/// another, for the scene with `prefix`; `offsets` (one more than the tiles) delimit them.
struct FarLevels {
    prefix: String,
    levels: Vec<f32>,
    offsets: Vec<usize>,
}

static FAR_LEVELS: PerZone<FarLevels> = PerZone::new();

/// The hosted scene's prefix (`StaticScene::prefix`), which [`seed_far_levels`] checks.
#[must_use]
pub fn prefix() -> String {
    hosted_static_scene().prefix.clone()
}

/// Every terrain tile's far level of the hosted scene, packed by [`pack`] in tile order, for
/// [`seed_far_levels`] in another instance (#855).
#[must_use]
pub fn far_levels() -> Vec<f32> {
    let tiles = &hosted_static_scene().terrain;
    let mut out = Vec::new();
    for index in 0..tiles.tiles.len() {
        out.extend(pack(&tiles.far_level(index)));
    }
    out
}

/// Where each of `levels`' packed tiles starts, and their end; `None` for truncated data.
fn far_offsets(levels: &[f32]) -> Option<Vec<usize>> {
    let mut offsets = vec![0];
    let mut at = 0;
    while at < levels.len() {
        let draws = levels[at] as usize;
        at += 1;
        for _ in 0..draws {
            let header = levels.get(at..at + 5)?;
            let (vertices, indices) = (header[3] as usize, header[4] as usize);
            at += 5 + vertices * PACKED_FLOATS_PER_VERTEX + indices;
        }
        if at > levels.len() {
            return None;
        }
        offsets.push(at);
    }
    Some(offsets)
}

/// Reuses the far levels another instance of this module derived for the scene with `prefix`
/// (#855: [`far_levels`]), so this instance's terrain stream hands them out instead of building
/// them. False, nothing seeded, for truncated data or once seeded; levels of another scene, or
/// of another tile count, are ignored on use.
#[must_use]
pub fn seed_far_levels(prefix: String, levels: Vec<f32>) -> bool {
    far_offsets(&levels).is_some_and(|offsets| {
        FAR_LEVELS.seed(FarLevels {
            prefix,
            levels,
            offsets,
        })
    })
}

/// Camera distance (metres, to a group's bounding circle) beyond which each limited class hides.
#[derive(Serialize)]
struct CullReach {
    far: f64,
    mid: f64,
    near: f64,
    detail: f64,
    scatter: f64,
}

impl CullReach {
    fn new() -> Self {
        Self {
            far: Cull::Far.reach(),
            mid: Cull::Mid.reach(),
            near: Cull::Near.reach(),
            detail: Cull::Detail.reach(),
            scatter: Cull::Scatter.reach(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Layout<'a> {
    format: &'static str,
    prefix: &'a str,
    /// How far each cull class shows (`Cull::reach`); `always` has no limit and is left out.
    cull_reach: CullReach,
    geometries: Vec<GeometryEntry<'a>>,
    groups: Vec<GroupEntry<'a>>,
    water: Vec<DrawEntry<'a>>,
    animated: Vec<Vec<DrawEntry<'a>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeometryEntry<'a> {
    resource_key: &'a str,
    vertex_offset: usize,
    vertex_count: usize,
    colored: bool,
    /// Texture coordinates (two floats per vertex) then tangents (four) follow.
    textured: bool,
    /// One weight per vertex (the vertex colour alpha) follows.
    weighted: bool,
    /// A water surface's inputs (two floats per vertex, #1530) follow; left out when not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    flowing: bool,
    index_offset: usize,
    index_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupEntry<'a> {
    cull: &'static str,
    instanced: bool,
    /// `"nature"` for the procedural trees and bushes the nature bundle replaces (#49),
    /// `"limestone"` for the rocks the limestone bundle replaces (#1011).
    fallback: Option<&'static str>,
    min: [f64; 2],
    max: [f64; 2],
    draws: Vec<DrawEntry<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DrawEntry<'a> {
    id: &'a str,
    geometry: usize,
    model: usize,
    color: String,
    /// `None` for the default lit material.
    emissive: Option<String>,
    opacity: f32,
    /// The textured ground layer a terrain draw shows (#525).
    #[serde(skip_serializing_if = "Option::is_none")]
    ground: Option<GroundEntry>,
    /// A water surface's material (#1342), as three-lighting `WaterParameters`.
    #[serde(skip_serializing_if = "Option::is_none")]
    water: Option<WaterEntry>,
}

/// `mmorpg_presentation::water::Water` as three-lighting `WaterParameters`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WaterEntry {
    absorption: [f32; 3],
    scattering: [f32; 3],
    flow: [f32; 2],
    /// `"uv"` or `"world"`.
    flow_space: &'static str,
    ripple_scale: f32,
    ripple_strength: f32,
    ripple_drift: f32,
    perceptual_roughness: f32,
    refraction: f32,
    fallback_depth: f32,
    waves: f32,
    wave_length: f32,
    foam: f32,
    foam_depth: f32,
    foam_width: f32,
    caustics: f32,
    caustic_scale: f32,
    /// The surface's `color` attribute holds its inputs (#1530): its geometry is `flowing`.
    vertex_inputs: bool,
    double_sided: bool,
}

#[derive(Serialize)]
struct GroundEntry {
    /// `mmorpg_presentation::ground::Layer::name`; its material is bundle entry
    /// `greyhaven.terrain.<layer>`.
    layer: &'static str,
    /// A masked overlay (weights in the vertex alpha), else the opaque base.
    overlay: bool,
}

/// The layout's entries and the buffers' sizes, gathered before any buffer is written (#855):
/// the buffers are then filled once at their final size, not grown and copied draw by draw.
struct Buffers<'a> {
    /// Each geometry's index by resource key.
    keys: HashMap<&'a str, usize>,
    geometries: Vec<GeometryEntry<'a>>,
    /// Each geometry entry's geometry.
    sources: Vec<&'a Geometry>,
    /// Floats and indices of the geometries so far.
    vertices: usize,
    indices: usize,
    models: Vec<f32>,
}

fn hex(color: [f32; 3]) -> String {
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(color[0]),
        byte(color[1]),
        byte(color[2])
    )
}

impl<'a> Buffers<'a> {
    fn draw(&mut self, draw: &'a Draw) -> DrawEntry<'a> {
        let geometry = if let Some(&index) = self.keys.get(draw.resource_key.as_str()) {
            index
        } else {
            let g = &*draw.geometry;
            let colored = !g.colors.is_empty();
            // Ground layers (#525): texture coordinates, tangents and per-vertex weights.
            let textured = !g.uv.is_empty();
            let weighted = !g.alpha.is_empty();
            let flowing = !g.water.is_empty();
            let vertex_offset = self.vertices;
            self.vertices +=
                3 * (g.p.len() + g.n.len() + g.colors.len()) + g.alpha.len() + 2 * g.water.len();
            if textured {
                self.vertices += 2 * g.uv.len() + 4 * g.tangents.len();
            }
            let index_offset = self.indices;
            self.indices += g.indices.len();
            self.keys.insert(&draw.resource_key, self.geometries.len());
            self.sources.push(g);
            self.geometries.push(GeometryEntry {
                resource_key: &draw.resource_key,
                vertex_offset,
                vertex_count: g.p.len(),
                colored,
                textured,
                weighted,
                flowing,
                index_offset,
                index_count: g.indices.len(),
            });
            self.keys.len() - 1
        };
        let model = self.models.len() / 16;
        self.models.extend(draw.model);
        let material = &draw.material;
        DrawEntry {
            id: &draw.id,
            geometry,
            model,
            color: hex(material.color),
            emissive: (material.emissive != [0.; 3]).then(|| hex(material.emissive)),
            opacity: material.opacity,
            ground: material.ground.map(|ground| GroundEntry {
                layer: ground.layer.name(),
                overlay: ground.overlay,
            }),
            water: material.water.map(|w| WaterEntry {
                absorption: w.absorption,
                scattering: w.scattering,
                flow: w.flow,
                flow_space: if w.along_uv { "uv" } else { "world" },
                ripple_scale: w.ripple_scale,
                ripple_strength: w.ripple_strength,
                ripple_drift: w.ripple_drift,
                perceptual_roughness: w.perceptual_roughness,
                refraction: w.refraction,
                fallback_depth: w.fallback_depth,
                waves: w.waves,
                wave_length: w.wave_length,
                foam: w.foam,
                foam_depth: w.foam_depth,
                foam_width: w.foam_width,
                caustics: w.caustics,
                caustic_scale: w.caustic_scale,
                vertex_inputs: w.vertex_inputs && !draw.geometry.water.is_empty(),
                double_sided: material.double_sided,
            }),
        }
    }
}

pub(crate) type SceneBuffers = (String, Vec<f32>, Vec<u32>, Vec<f32>);

fn buffers() -> &'static SceneBuffers {
    BUFFERS.get(|_| encode(hosted_static_scene()))
}

pub(crate) fn encode(scene: &StaticScene) -> SceneBuffers {
    let draws = scene
        .groups
        .iter()
        .map(|group| group.draws.len())
        .sum::<usize>()
        + scene.water.len()
        + scene
            .animated
            .iter()
            .map(|part| part.draws.len())
            .sum::<usize>();
    let mut buffers = Buffers {
        keys: HashMap::new(),
        geometries: Vec::new(),
        sources: Vec::new(),
        vertices: 0,
        indices: 0,
        models: Vec::with_capacity(16 * draws),
    };
    let groups = scene
        .groups
        .iter()
        .map(|group| GroupEntry {
            cull: group.cull.name(),
            instanced: group.instanced,
            fallback: group.fallback.map(fallback_name),
            min: group.min,
            max: group.max,
            draws: group.draws.iter().map(|draw| buffers.draw(draw)).collect(),
        })
        .collect();
    let water = scene.water.iter().map(|draw| buffers.draw(draw)).collect();
    let animated = scene
        .animated
        .iter()
        .map(|part| part.draws.iter().map(|draw| buffers.draw(draw)).collect())
        .collect();
    // Each geometry once, in entry order, into buffers of their final size.
    let mut vertices = Vec::with_capacity(buffers.vertices);
    let mut indices = Vec::with_capacity(buffers.indices);
    for (g, entry) in buffers.sources.iter().zip(&buffers.geometries) {
        for values in [&g.p, &g.n, &g.colors] {
            vertices.extend(values.as_flattened().iter().map(|&value| value as f32));
        }
        if entry.textured {
            vertices.extend(g.uv.as_flattened().iter().map(|&value| value as f32));
            vertices.extend(g.tangents.as_flattened().iter().map(|&value| value as f32));
        }
        vertices.extend(g.alpha.iter().map(|&value| value as f32));
        vertices.extend(g.water.as_flattened().iter().map(|&value| value as f32));
        indices.extend_from_slice(&g.indices);
    }
    debug_assert_eq!(
        (vertices.len(), indices.len()),
        (buffers.vertices, buffers.indices)
    );
    let layout = Layout {
        format: STATIC_SCENE_FORMAT,
        prefix: &scene.prefix,
        cull_reach: CullReach::new(),
        geometries: buffers.geometries,
        groups,
        water,
        animated,
    };
    (
        serde_json::to_string(&layout).expect("the static scene layout is plain data"),
        vertices,
        indices,
        buffers.models,
    )
}

/// The JSON layout of the hosted static scene.
#[must_use]
pub fn layout() -> &'static str {
    &buffers().0
}

/// Every geometry's positions, normals and optional colours, in layout order.
#[must_use]
pub fn vertices() -> &'static [f32] {
    &buffers().1
}

#[must_use]
pub fn indices() -> &'static [u32] {
    &buffers().2
}

/// Column-major model matrices, 16 floats per draw.
#[must_use]
pub fn models() -> &'static [f32] {
    &buffers().3
}

/// One model matrix (16 floats) per animated part at a cosmetic clock.
#[must_use]
pub fn motion(seconds: f64, animate: bool) -> Vec<f32> {
    hosted_static_scene()
        .motion(seconds, animate)
        .into_iter()
        .flatten()
        .collect()
}

/// Per animated part 1 (drawn) or 0 (cut away, a cave roof over the `viewer`'s feet in
/// metres; empty without a viewer), or a kit's fallback while `kits` draws that kit.
#[must_use]
pub fn shown(viewer: &[f64], kits: mmorpg_presentation::Kits) -> Vec<u8> {
    let viewer = (viewer.len() == 3).then(|| [viewer[0], viewer[1], viewer[2]]);
    hosted_static_scene()
        .shown(viewer, kits)
        .into_iter()
        .map(u8::from)
        .collect()
}

/// Rendered terrain height in metres at `(x, z)` metres.
#[must_use]
pub fn surface_y(x: f64, z: f64) -> f64 {
    hosted_static_scene().surface_y(x, z)
}

/// The scenery's point lights (`mmorpg_presentation::lights`, #600) at a cosmetic clock, as the
/// native client lights them: per light its position (metres), sRGB colour (0–1), lumens at
/// this frame's flicker and range (metres), eight floats each.
#[must_use]
pub fn point_lights(seconds: f64, animate: bool) -> Vec<f32> {
    static LIGHTS: PerZone<Vec<mmorpg_presentation::lights::PointLight>> = PerZone::new();
    let lights = LIGHTS.get(|_| {
        mmorpg_presentation::lights::point_lights(hosted_static_scene(), hosted_scenery())
    });
    lights
        .iter()
        .flat_map(|light| {
            let [x, y, z] = light.position;
            let channel = |shift: u32| ((light.color >> shift) & 255) as f32 / 255.0;
            [
                x as f32,
                y as f32,
                z as f32,
                channel(16),
                channel(8),
                channel(0),
                light.lumens_at(seconds, animate) as f32,
                light.range as f32,
            ]
        })
        .collect()
}

/// The terrain's visual tiles (#526, `mmorpg_presentation::tiles`) for one page renderer: the
/// renderer keeps every tile's far level and the near levels this stream says are resident.
#[wasm_bindgen]
pub struct TerrainStream {
    arena: bool,
    streamer: Streamer<()>,
}

#[wasm_bindgen]
impl TerrainStream {
    /// A stream over the hosted zone's terrain, or the Battle Royale arena's (#552).
    #[must_use]
    pub(crate) fn new(arena: bool) -> Self {
        Self {
            arena,
            streamer: Streamer::default(),
        }
    }

    fn scene(&self) -> &'static StaticScene {
        if self.arena {
            crate::arena_presentation::scene()
        } else {
            hosted_static_scene()
        }
    }

    /// How many tiles the terrain has.
    #[must_use]
    pub fn count(&self) -> usize {
        self.scene().terrain.tiles.len()
    }

    /// Tile `index`'s far level, packed by [`pack`]: as another instance derived it when seeded
    /// for this scene ([`seed_far_levels`], #855), otherwise built now.
    #[must_use]
    pub fn far(&self, index: usize) -> Vec<f32> {
        let scene = self.scene();
        if !self.arena
            && let Some(seeded) = FAR_LEVELS.peek()
            && seeded.prefix == scene.prefix
            && seeded.offsets.len() == scene.terrain.tiles.len() + 1
        {
            return seeded.levels[seeded.offsets[index]..seeded.offsets[index + 1]].to_vec();
        }
        pack(&scene.terrain.far_level(index))
    }

    /// Tile `index`'s near level, built now, packed by [`pack`].
    #[must_use]
    pub fn near(&self, index: usize) -> Vec<f32> {
        pack(&self.scene().terrain.near(index))
    }

    /// Advances residency for the camera eye (metres): the tiles whose near level the renderer
    /// builds now (it calls [`Self::near`] for each), those it drops, then one level per tile
    /// (1 near, 0 far): `[built count, built…, evicted count, evicted…, levels…]`.
    #[must_use]
    pub fn update(&mut self, x: f64, y: f64, z: f64) -> Vec<u32> {
        let tiles = &self.scene().terrain;
        let mut built = Vec::new();
        let evicted = self
            .streamer
            .update(tiles, [x, y, z], BUILDS_PER_FRAME, |index| {
                built.push(index)
            });
        let mut out = Vec::with_capacity(2 + built.len() + evicted.len() + tiles.tiles.len());
        out.push(built.len() as u32);
        out.extend(built.iter().map(|&index| index as u32));
        out.push(evicted.len() as u32);
        out.extend(evicted.iter().map(|&(index, ())| index as u32));
        out.extend(
            (0..tiles.tiles.len())
                .map(|index| u32::from(self.streamer.level(index) == Level::Near)),
        );
        out
    }
}

/// The static groups (#526, indexed as the layout's `groups`) for one page renderer: the
/// renderer builds the groups this stream says are resident and drops the rest.
#[wasm_bindgen]
pub struct GroupStream {
    arena: bool,
    streamer: Streamer<()>,
}

#[wasm_bindgen]
impl GroupStream {
    /// A stream over the hosted zone's groups, or the Battle Royale arena's (#552).
    #[must_use]
    pub(crate) fn new(arena: bool) -> Self {
        Self {
            arena,
            streamer: Streamer::default(),
        }
    }

    /// Advances residency for the camera eye (metres) and the kits the client draws (a
    /// drawn kit's fallback groups are not resident): the groups the renderer builds now and
    /// those it drops, `[built count, built…, evicted count, evicted…]`. `dressed` are the
    /// graybox props a drawn composition kit dresses, sorted.
    #[must_use]
    pub fn update(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        outpost: bool,
        settlement_props: bool,
        nature: bool,
        limestone: bool,
        climbing: bool,
        crag: bool,
        dressed: &[usize],
    ) -> Vec<u32> {
        let scene = if self.arena {
            crate::arena_presentation::scene()
        } else {
            hosted_static_scene()
        };
        let eye = [x as f32, y as f32, z as f32];
        let kits = mmorpg_presentation::Kits {
            outpost,
            settlement_props,
            dressed,
            nature,
            limestone,
            climbing,
            crag,
        };
        let mut built = Vec::new();
        let evicted = self.streamer.stream(
            scene.groups.iter().map(|group| group.site(eye, kits)),
            mmorpg_presentation::GROUP_BUILDS_PER_FRAME,
            |index| built.push(index),
        );
        let mut out = Vec::with_capacity(2 + built.len() + evicted.len());
        out.push(built.len() as u32);
        out.extend(built.iter().map(|&index| index as u32));
        out.push(evicted.len() as u32);
        out.extend(evicted.iter().map(|&(index, ())| index as u32));
        out
    }
}

/// The floats [`pack`] writes per vertex.
const PACKED_FLOATS_PER_VERTEX: usize = 3 + 3 + 3 + 2 + 4 + 1;

/// Ground draws as one float array: the draw count, then per draw its layer
/// (`mmorpg_presentation::ground::Layer` order), overlay and far flags (0 or 1), vertex and index
/// counts, then positions and normals (three floats per vertex), sRGB colours (three), texture
/// coordinates (two, zero when untextured), tangents (four, likewise), the vertex colour alpha
/// (one, 1 for the opaque base) and the indices.
fn pack(draws: &[Draw]) -> Vec<f32> {
    let mut out = vec![draws.len() as f32];
    for draw in draws {
        let ground = draw
            .material
            .ground
            .expect("terrain tile draws are ground layers");
        let g = &draw.geometry;
        let n = g.p.len();
        out.extend([
            f32::from(ground.layer as u8),
            f32::from(u8::from(ground.overlay)),
            f32::from(u8::from(ground.far)),
            n as f32,
            g.indices.len() as f32,
        ]);
        out.extend(g.p.iter().flatten().map(|&v| v as f32));
        out.extend(g.n.iter().flatten().map(|&v| v as f32));
        out.extend(g.colors.iter().flatten().map(|&v| v as f32));
        if g.uv.len() == n {
            out.extend(g.uv.iter().flatten().map(|&v| v as f32));
            out.extend(g.tangents.iter().flatten().map(|&v| v as f32));
        } else {
            out.extend(std::iter::repeat_n(0., n * 6));
        }
        if g.alpha.len() == n {
            out.extend(g.alpha.iter().map(|&v| v as f32));
        } else {
            out.extend(std::iter::repeat_n(1., n));
        }
        out.extend(g.indices.iter().map(|&i| i as f32));
    }
    out
}

/// The hosted grass field's tiles (#1760) for one page renderer, as
/// `mmorpg_presentation::grass::FieldStream` keeps them round the eye: three-lighting's
/// `GrassField` holds a tile while [`Self::update`] lists it.
#[wasm_bindgen]
pub struct GrassStream {
    stream: mmorpg_presentation::grass::FieldStream,
}

impl Default for GrassStream {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl GrassStream {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            stream: mmorpg_presentation::grass::FieldStream::default(),
        }
    }

    /// Advances the tiles for the camera eye (metres): the indices of the resident tiles that
    /// grow grass, ascending.
    #[must_use]
    pub fn update(&mut self, x: f64, y: f64, z: f64) -> Vec<u32> {
        self.stream.update(hosted_grass(), [x, y, z]);
        self.stream.tiles().map(|(index, _)| index as u32).collect()
    }

    fn tile(&self, index: u32) -> Option<&mmorpg_presentation::grass::FieldTile> {
        self.stream
            .tiles()
            .find(|(at, _)| *at == index as usize)
            .map(|(_, tile)| tile.as_ref())
    }

    /// A listed tile's square: world x and z of its first sample, its side (metres) and samples
    /// a side; empty for a tile not listed.
    #[must_use]
    pub fn frame(&self, index: u32) -> Vec<f64> {
        self.tile(index).map_or_else(Vec::new, |tile| {
            vec![
                f64::from(tile.origin[0]),
                f64::from(tile.origin[1]),
                f64::from(tile.size),
                f64::from(tile.samples),
            ]
        })
    }

    /// A listed tile's heights (world y, metres), rows along +z.
    #[must_use]
    pub fn heights(&self, index: u32) -> Vec<f32> {
        self.tile(index)
            .map_or_else(Vec::new, |tile| tile.heights.clone())
    }

    /// A listed tile's coverage, four bytes a sample (one per species, `grassSpecies` order).
    #[must_use]
    pub fn coverage(&self, index: u32) -> Vec<u8> {
        self.tile(index)
            .map_or_else(Vec::new, |tile| tile.coverage.concat())
    }

    /// The last update's work (#1760): tiles considered, built, their samples, dropped,
    /// resident and listed.
    #[must_use]
    pub fn work(&self) -> Vec<u32> {
        let work = self.stream.work;
        [
            work.tiles_considered,
            work.tiles_built,
            work.samples_built,
            work.tiles_dropped,
            work.resident,
            work.listed,
        ]
        .map(|count| count as u32)
        .to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_indexes_every_draw_into_the_shared_buffers() {
        mmorpg_greyhaven::install();
        let layout: serde_json::Value = serde_json::from_str(layout()).unwrap();
        let geometries = layout["geometries"].as_array().unwrap();
        let last = geometries.last().unwrap();
        let floats_per_vertex = |entry: &serde_json::Value| {
            if entry["colored"].as_bool().unwrap() {
                9
            } else {
                6
            }
        };
        assert_eq!(
            vertices().len(),
            last["vertexOffset"].as_u64().unwrap() as usize
                + last["vertexCount"].as_u64().unwrap() as usize * floats_per_vertex(last)
        );
        assert_eq!(
            indices().len(),
            last["indexOffset"].as_u64().unwrap() as usize
                + last["indexCount"].as_u64().unwrap() as usize
        );
        let scene = hosted_static_scene();
        let draws = scene
            .groups
            .iter()
            .map(|group| group.draws.len())
            .sum::<usize>()
            + scene.water.len()
            + scene
                .animated
                .iter()
                .map(|part| part.draws.len())
                .sum::<usize>();
        assert_eq!(models().len(), draws * 16);
        assert_eq!(motion(1.0, true).len(), scene.animated.len() * 16);
    }

    /// Seeded far levels (#855) are handed out as the stream would build them; truncated ones
    /// are refused.
    #[test]
    fn seeded_far_levels_match_the_built_ones() {
        mmorpg_greyhaven::install();
        let stream = TerrainStream::new(false);
        let built: Vec<_> = (0..stream.count()).map(|index| stream.far(index)).collect();
        let levels = far_levels();
        assert_eq!(levels, built.concat());
        assert!(!seed_far_levels(
            prefix(),
            levels[..levels.len() - 1].to_vec()
        ));
        assert!(seed_far_levels(prefix(), levels));
        for (index, level) in built.iter().enumerate() {
            assert_eq!(&stream.far(index), level, "tile {index}");
        }
    }
}
