//! The physics-engine backend (physics-engine #330): a thin adapter over
//! `physics_engine::approximate::World`, the default for supported zone content.
//! Rapier remains the independent behavioural oracle.
//!
//! Units: the engine world is configured with `Config::length_unit = 100`, so it works in the
//! game's centimetre units directly; nothing is converted. Its built-in character defaults
//! scale to the same 0.25-unit contact offset and 5-unit snap the Rapier backend uses.
//!
//! What maps where:
//!
//! - Fixed boxes, door leaves, world-limit slabs and NPCs are static `Shape::Box` bodies, the
//!   flat ground and the bottom world limit `Shape::HalfSpace` bodies, and the authored hills
//!   one `add_heightfield` terrain. Every body is keyed by its game [`BodyId`], so traversal
//!   and ties follow game-ID order as on Rapier; the terrain shares its game ID with the floor
//!   it rises from, so it stays keyless and is mapped back to that ID here.
//! - Players and creatures are external capsules made characters with the world's default
//!   [`CharacterSettings`]. A step moves all of them in one `move_characters` batch, in body
//!   order, each seeing the earlier movers at their new positions, as the Rapier step does
//!   body by body.
//! - Rays, overlaps and segment checks are `cast_ray`/`cast_ray_first` and `overlap_shape`.
//! - Debris (#288) and movable props (#58) use dynamic boxes, boulders (#299) real spheres.
//!   Every zone retains one isolated static response world, built with the zone
//!   ([`World::prepare_response_lanes`]) and kept in step with only the static bodies that
//!   change (#666). Moving pieces transfer in and out on every tick; resting debris stays as
//!   fixed bodies keyed by its game identity until it despawns. Props, debris and boulders
//!   share it: per-body solver iterations (physics-engine #521) give each kind its own
//!   passes, and collision layers keep resting debris and a step's excluded bodies out of the
//!   other kinds' way.
//!
//! Intentional differences from the Rapier backend (listed in `docs/PHYSICS_AB.md`):
//!
//! - Characters touching another moving character turn their moves with the shared game
//!   `slide_around` intent before the batch (#534), which sees every body at its position from before
//!   the step (Rapier's sees earlier movers already moved); characters do not push each other.
//! - Grounded is the engine's own support test: walkable static support whose gap along its
//!   contact normal is within the contact offset plus 5 cm (Rapier: any static ground within
//!   offset + 5 cm). A move leaves its result; a body placed, added or recovered since, or
//!   whose static geometry changed, is answered by the same test cast from its pose, so a
//!   restored zone answers as the unbroken run does (#1148).
//! - Overlap queries see the terrain (Rapier skips box–heightfield pairs). Flat terrain cells
//!   are removed on both backends and left to the floor half-space.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use physics_engine::approximate::{
    Autostep, Body, CharacterMove, CharacterMoveResult, CharacterSettings, Config, HeightfieldDesc,
    Material, Medium, PreparedConvexHull, PreparedHeightfield, PreparedTriangleMesh, Quaternion,
    QueryFilter, QueryHit, QueryPose, RayCast, Shape, ShapeCast, Vector,
};
use physics_engine::{BodyId as EngineId, CollisionLayers3d};

use super::mover_grid::MoverGrid;
use super::shared::{
    BOULDER_ANGULAR_DAMPING, BOULDER_DENSITY, BOULDER_LINEAR_DAMPING, Dynamic, RISER_REACH_UNITS,
    TICKS_PER_SECOND, comes_to_rest, nearby, over_open_floor,
};
use super::{
    Aabb, BodyId, CONTACT_OFFSET_UNITS, DebrisBody, GroundedWork, Kind, PhysicsError, PieceMedium,
    PieceShape, RayHit, RigidBody, StepStats, StepUp, Vec3i, WATER_ANGULAR_DRAG, WATER_LINEAR_DRAG,
    error, exact, from_subunits,
};

/// The game's centimetres per metre: the engine's length unit.
const UNITS_PER_METRE: f32 = 100.0;
/// Debris and props weigh as the Rapier backend's colliders do (kg/m³).
const DEBRIS_DENSITY: f32 = 600.0;
/// The pieces' material on both backends. Fixed geometry and the heightfield keep the engine's
/// defaults (friction 0.5, restitution 0, `CombineRule::Average`), which are Rapier's.
const PIECE_FRICTION: f32 = 0.8;
const PIECE_RESTITUTION: f32 = 0.15;
/// Ground within the contact offset plus this (5 cm) counts as support, as in Rapier.
const GROUND_PREDICTION_UNITS: f32 = 5.0;
/// A ceiling stops a rising body when it realizes less than this much (units) of its rise.
const CEILING_TOLERANCE_UNITS: f32 = 1.0e-3;
/// Solver passes of tumbling debris and boulders in an authored zone.
const AUTHORED_PASSES: u8 = 4;
/// How far beyond a moving body's box a platform can be and still matter to that body's ground
/// probe, support test or platform support cast (a metre): each of them reaches only the contact
/// offset, the ground prediction, the snap to ground or the step height beyond the capsule, a
/// few centimetres to a step's height, so a platform's box farther off than this from the body's
/// box is seen by none of them.
const PLATFORM_REACH_UNITS: f32 = 100.0;

/// A platform's box as `(centre, half extents)`, in units.
type PlatformBox = ([f32; 3], [f32; 3]);

fn platform_box(platform: &RigidBody) -> PlatformBox {
    (platform.position, exact(platform.half_extents))
}

/// Whether a moving `body` standing at `position` is within [`PLATFORM_REACH_UNITS`] of a
/// platform's box: its own box grown to hold any capsule the body's trim leaves and its rise.
#[allow(clippy::cast_precision_loss)]
fn near_platform(body: &RigidBody, position: [f32; 3], (centre, half): PlatformBox) -> bool {
    let radius = body.half_extents.x.max(body.half_extents.z) as f32;
    let height = body.half_extents.y as f32 + radius + body.rise().abs();
    let reach = [radius, height, radius];
    (0..3).all(|axis| {
        (position[axis] - centre[axis]).abs() <= reach[axis] + half[axis] + PLATFORM_REACH_UNITS
    })
}

fn vector(value: [f32; 3]) -> Vector {
    Vector(value[0], value[1], value[2])
}

fn array(value: Vector) -> [f32; 3] {
    [value.0, value.1, value.2]
}

/// A moving body's engine position: its game centre raised by the contact offset.
fn lifted(position: [f32; 3]) -> Vector {
    Vector(position[0], position[1] + CONTACT_OFFSET_UNITS, position[2])
}

fn lowered(position: Vector) -> [f32; 3] {
    [position.0, position.1 - CONTACT_OFFSET_UNITS, position.2]
}

/// The capsule moving `body` meets the world with, trimmed as it is (#1605), in units.
fn collider(body: &RigidBody) -> Shape {
    let (half_segment, radius) = body.capsule();
    Shape::capsule(half_segment, radius)
}

/// A unit's upright capsule inside its box (`super::capsule_dimensions`), in units.
fn capsule(half_extents: Vec3i) -> Shape {
    let (half_height, radius) = super::capsule_dimensions(half_extents);
    Shape::capsule(half_height, radius)
}

/// A piece's engine shape and mass (kg): a real sphere for a boulder (#299), else its box.
fn piece_shape(piece: &DebrisBody) -> (Shape, f32) {
    let [hx, hy, hz] = exact(piece.half_extents);
    match piece.shape {
        PieceShape::Cuboid => (
            Shape::Box(Vector(hx, hy, hz)),
            DEBRIS_DENSITY * 8. * hx * hy * hz
                / (UNITS_PER_METRE * UNITS_PER_METRE * UNITS_PER_METRE),
        ),
        PieceShape::Sphere => (
            Shape::Sphere(hx),
            BOULDER_DENSITY * 4. / 3. * std::f32::consts::PI * hx * hx * hx
                / (UNITS_PER_METRE * UNITS_PER_METRE * UNITS_PER_METRE),
        ),
    }
}

/// `(linear, angular)` damping of a piece (#288; a rolling boulder loses speed faster, #299).
const fn piece_damping(piece: &DebrisBody) -> (f32, f32) {
    match piece.shape {
        PieceShape::Cuboid => (0.2, 0.8),
        PieceShape::Sphere => (BOULDER_LINEAR_DAMPING, BOULDER_ANGULAR_DAMPING),
    }
}

fn engine_error(what: &str, failure: impl fmt::Debug) -> PhysicsError {
    error(format!("physics-engine {what} failed: {failure:?}"))
}

/// The authored ground: the content it came from, its heightfields prepared once for the zone
/// world and its response lane (#855: the grid, then one per fine patch, #1625), their engine
/// bodies and the game ID they share with the floor they rise from.
#[derive(Clone)]
struct Ground {
    terrain: crate::Terrain,
    prepared: Prepared,
    bodies: Vec<EngineId>,
    floor: BodyId,
}

/// A terrain's prepared heightfields: its grid, with any refined cells removed, then each patch.
type Prepared = std::sync::Arc<[PreparedHeightfield]>;

/// The isolated static-response world (#666): the zone's static bodies, kept in step with the
/// ones that changed, and the resting debris it retains as fixed bodies. Props, debris and
/// boulders all step in it, each with its own solver passes (physics-engine #521).
#[derive(Clone)]
struct ResponseLane {
    engine: physics_engine::approximate::World,
    fixed: BTreeMap<BodyId, (RigidBody, EngineId)>,
    /// Static bodies added, removed or moved since the lane's last sync.
    dirty: BTreeSet<BodyId>,
    /// The bodies the lane's last sync hid from its pieces ([`HIDDEN`]): the moving props' own
    /// boxes, a boulder's own sphere.
    excluded: Vec<BodyId>,
    /// Resting pieces kept as fixed bodies, by engine key ([`piece_key`]).
    resting: BTreeMap<u64, (DebrisBody, EngineId)>,
}

/// A keyed piece's engine key: above every game body ID and ascending with the piece's game
/// identity, so keyed pieces keep the body order (slice order) they had as unkeyed bodies, and
/// a lane rebuilt from canonical state orders them the same (#666).
const fn piece_key(id: u32) -> u64 {
    (1 << 63) | id as u64
}

/// A moving body's last ground probe (#666): exact while the character world's static revision
/// (`World::static_revision`) and the body's position are unchanged.
#[derive(Clone, Copy)]
struct GroundGap {
    revision: u64,
    position: [u32; 3],
    gap: Option<f32>,
}

/// A moving body's last support test (#666, #1148): its move's own result, or the same test
/// cast by [`World::grounded`]. A pure function of the body's position, its open floor and the
/// static geometry, so it stands while none of them changed.
#[derive(Clone, Copy)]
struct Support {
    revision: u64,
    position: [u32; 3],
    open: Option<EngineId>,
    grounded: bool,
}

/// The ground casts' reused hit buffer, [`World::grounded`]'s cached answers (#666) and their
/// work counters (#1148), and the first engine query failure since the zone last took it (#1151).
#[derive(Clone, Default)]
struct Probes {
    hits: Vec<QueryHit>,
    support: BTreeMap<BodyId, Support>,
    grounded: GroundedWork,
    failure: Option<PhysicsError>,
}

impl Probes {
    /// Keeps the first failed engine query (#1151): the query answers as if it hit nothing,
    /// and the zone reports the failure from its tick ([`World::take_query_failure`]) instead
    /// of the host panicking. A successful query never reaches here, so results are unchanged.
    fn fail(&mut self, what: &str, failure: impl fmt::Debug) {
        self.failure
            .get_or_insert_with(|| engine_error(what, failure));
    }
}

/// [`Probes`] behind a mutex, because the casts are reached through `&self` and the world stays
/// `Sync`; never contended, as the zone steps on one thread.
#[derive(Default)]
struct ProbeCache(Mutex<Probes>);

impl Clone for ProbeCache {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.lock().clone()))
    }
}

impl ProbeCache {
    fn lock(&self) -> MutexGuard<'_, Probes> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get_mut(&mut self) -> &mut Probes {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub(super) struct World {
    gravity: [f32; 3],
    engine: physics_engine::approximate::World,
    settings: CharacterSettings,
    /// Every character move's step-up (#750), in units.
    autostep: Option<Autostep>,
    bodies: BTreeMap<BodyId, RigidBody>,
    ground: Option<Ground>,
    /// Game body → engine body.
    handles: BTreeMap<BodyId, EngineId>,
    /// Engine body bits → game body (the terrain maps to its floor's ID).
    games: BTreeMap<u64, BodyId>,
    moves: Vec<CharacterMove>,
    results: Vec<CharacterMoveResult>,
    velocities: Vec<(BodyId, [f32; 3])>,
    response: Option<ResponseLane>,
    /// The moving bodies, the platforms and the count of authored meshes and rocks, kept on
    /// add and remove so a step never scans every body for them (#666).
    moving: BTreeSet<BodyId>,
    platforms: BTreeSet<BodyId>,
    authored: usize,
    ground_gaps: BTreeMap<BodyId, GroundGap>,
    probes: ProbeCache,
    /// The moving bodies by horizontal cell, and a reused buffer of one mover's neighbours from
    /// it: slide-around examines only those (#1149).
    movers_by_cell: MoverGrid,
    near: Vec<BodyId>,
    /// The rolling bodies (#1640, [`super::World::set_stepless`]): they never step.
    stepless: BTreeSet<BodyId>,
    /// Whether each of this step's moves walks, beside `velocities`.
    walks: Vec<bool>,
}

impl fmt::Debug for World {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("World")
            .field("backend", &"physics-engine")
            .field("bodies", &self.bodies.len())
            .finish_non_exhaustive()
    }
}

impl World {
    /// An empty world; `gravity` is in subunits per tick squared and stays the game's: the
    /// engine never integrates (every body is static or a character).
    pub fn new(gravity: Vec3i) -> Self {
        let engine = physics_engine::approximate::World::new(Config {
            gravity: Vector::ZERO,
            length_unit: UNITS_PER_METRE,
            ..Config::default()
        })
        .expect("the adapter's engine configuration is valid");
        let settings = CharacterSettings {
            offset: CONTACT_OFFSET_UNITS,
            ..engine.character_settings()
        };
        Self {
            gravity: from_subunits(gravity),
            engine,
            settings,
            autostep: None,
            bodies: BTreeMap::new(),
            ground: None,
            handles: BTreeMap::new(),
            games: BTreeMap::new(),
            moves: Vec::new(),
            results: Vec::new(),
            velocities: Vec::new(),
            response: None,
            moving: BTreeSet::new(),
            platforms: BTreeSet::new(),
            authored: 0,
            ground_gaps: BTreeMap::new(),
            probes: ProbeCache::default(),
            movers_by_cell: MoverGrid::default(),
            near: Vec::new(),
            stepless: BTreeSet::new(),
            walks: Vec::new(),
        }
    }

    /// Records a static body's change for the response lane's next sync.
    fn static_changed(&mut self, id: BodyId) {
        if let Some(lane) = &mut self.response {
            lane.dirty.insert(id);
        }
    }

    /// Keeps the moving, platform and authored indexes and the lanes' change sets in step with
    /// `body` being added or removed.
    fn track(&mut self, body: &RigidBody, added: bool) {
        let set = |ids: &mut BTreeSet<BodyId>| {
            if added {
                ids.insert(body.id);
            } else {
                ids.remove(&body.id);
            }
        };
        if body.is_moving() {
            set(&mut self.moving);
            if added {
                self.movers_by_cell.insert(body);
            } else {
                self.movers_by_cell.remove(body);
            }
            self.ground_gaps.remove(&body.id);
            self.probes.get_mut().support.remove(&body.id);
            return;
        }
        if body.is_platform() {
            set(&mut self.platforms);
        }
        if body.mesh.is_some() || matches!(body.kind, Kind::Rock(_)) {
            if added {
                self.authored += 1;
            } else {
                self.authored -= 1;
            }
        }
        self.static_changed(body.id);
    }

    fn insert(&mut self, body: &RigidBody) -> Result<EngineId, PhysicsError> {
        let handle = insert_response_body(&mut self.engine, body)?;
        if body.is_moving() {
            self.engine
                .add_character(handle, self.settings)
                .map_err(|failure| engine_error("add_character", failure))?;
        }
        self.games.insert(handle.to_bits(), body.id);
        Ok(handle)
    }
}

/// Insert the exact geometry into either the character world or an isolated response lane.
fn insert_response_body(
    engine: &mut physics_engine::approximate::World,
    body: &RigidBody,
) -> Result<EngineId, PhysicsError> {
    match prepared_shape(body)? {
        Some(PreparedShape::Mesh(prepared)) => {
            let mesh = body
                .mesh
                .as_ref()
                .expect("a prepared mesh comes from a mesh body");
            engine.add_prepared_triangle_mesh(
                &prepared,
                vector(super::from_units(mesh.position)),
                Material::default(),
                Some(body.id.0),
            )
        }
        Some(PreparedShape::Hull(prepared)) => engine.add_prepared_convex_hull(
            &prepared,
            vector(body.position),
            Material::default(),
            Some(body.id.0),
        ),
        None => engine.add_body(engine_body(body)),
    }
    .map_err(|failure| engine_error("add authored or primitive body", failure))
}

/// An authored mesh's or rock's geometry prepared for the engine (its BVH or hull): what
/// [`World::add_triangle_mesh`] and [`World::add_convex_hull`] would prepare on admission.
#[derive(Clone)]
enum PreparedShape {
    Mesh(PreparedTriangleMesh),
    Hull(PreparedConvexHull),
}

/// What a prepared shape was made from. A mesh's position and a rock's are not part of it: the
/// engine prepares local geometry and places it on admission.
enum ShapeSource {
    /// A mesh's local vertices and triangles, kept by the mesh they came from.
    Mesh(std::sync::Arc<crate::StaticMesh>),
    Rock(crate::RockShape, Vec3i),
}

impl ShapeSource {
    /// Whether `body`'s geometry is this source's: a mesh's local vertices and triangles, or a
    /// rock's shape and size.
    fn matches(&self, body: &RigidBody) -> bool {
        match (self, &body.mesh, body.kind) {
            (Self::Mesh(known), Some(mesh), _) => {
                std::sync::Arc::ptr_eq(known, mesh)
                    || (known.vertices == mesh.vertices && known.triangles == mesh.triangles)
            }
            (Self::Rock(shape, half), None, Kind::Rock(rock)) => {
                *shape == rock && *half == body.half_extents
            }
            _ => false,
        }
    }
}

/// The key prepared shapes are found by: cheap to make, and each candidate under it is compared
/// whole ([`ShapeSource::matches`]).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum ShapeKey {
    /// Vertex and triangle counts and the first vertex.
    Mesh(usize, usize, [i32; 3]),
    Rock(crate::RockShape, Vec3i),
}

/// `body`'s shape key, when it has authored geometry the engine prepares.
fn shape_key(body: &RigidBody) -> Option<ShapeKey> {
    match (&body.mesh, body.kind) {
        (Some(mesh), _) => Some(ShapeKey::Mesh(
            mesh.vertices.len(),
            mesh.triangles.len(),
            mesh.vertices.first().copied().unwrap_or_default(),
        )),
        (None, Kind::Rock(shape)) => Some(ShapeKey::Rock(shape, body.half_extents)),
        _ => None,
    }
}

/// How many prepared shapes [`SHAPES`] keeps: well above one zone's (Greyhaven has about 2,500),
/// so a zone rebuilt or recovered finds all of its own.
const PREPARED_SHAPES: usize = 16_384;

/// Authored shapes prepared in this process, each with the use that last asked for it.
#[derive(Default)]
struct Shapes {
    by_key: BTreeMap<ShapeKey, Vec<(ShapeSource, PreparedShape, u64)>>,
    count: usize,
    uses: u64,
}

static SHAPES: Mutex<Shapes> = Mutex::new(Shapes {
    by_key: BTreeMap::new(),
    count: 0,
    uses: 0,
});

/// `body`'s authored geometry prepared, shared with every earlier world admitting the same
/// geometry (#1919), as the terrain is (#869): the zone and its response lane admit one
/// preparation, and the browser prepares its zone's shapes in idle moments before the zone is
/// built ([`prepare_shape`]). Prepared geometry is immutable and a pure function of its source,
/// and the engine admits a prepared shape exactly as it admits the same desc, so sharing it
/// changes no result. `None` for a body without authored geometry.
fn prepared_shape(body: &RigidBody) -> Result<Option<PreparedShape>, PhysicsError> {
    let Some(key) = shape_key(body) else {
        return Ok(None);
    };
    if let Some(known) = SHAPES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .find(key, body)
    {
        return Ok(Some(known));
    }
    // Prepared without the lock, so zones built on other threads are not held up.
    let (source, prepared) = prepare_source(body)?;
    let mut shapes = SHAPES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = shapes.find(key, body) {
        return Ok(Some(known));
    }
    let now = shapes.used();
    shapes
        .by_key
        .entry(key)
        .or_default()
        .push((source, prepared.clone(), now));
    shapes.count += 1;
    if shapes.count > PREPARED_SHAPES {
        shapes.forget_oldest();
    }
    Ok(Some(prepared))
}

impl Shapes {
    /// The next use's stamp.
    fn used(&mut self) -> u64 {
        self.uses += 1;
        self.uses
    }

    /// `body`'s shape under `key`, prepared already, stamped as used now.
    fn find(&mut self, key: ShapeKey, body: &RigidBody) -> Option<PreparedShape> {
        let now = self.used();
        let entry = self
            .by_key
            .get_mut(&key)?
            .iter_mut()
            .find(|entry| entry.0.matches(body))?;
        entry.2 = now;
        Some(entry.1.clone())
    }

    /// Forgets the least recently used quarter of the shapes.
    fn forget_oldest(&mut self) {
        let mut uses: Vec<u64> = self
            .by_key
            .values()
            .flatten()
            .map(|entry| entry.2)
            .collect();
        uses.sort_unstable();
        let keep_from = uses[uses.len() / 4];
        for candidates in self.by_key.values_mut() {
            candidates.retain(|entry| entry.2 >= keep_from);
        }
        self.by_key.retain(|_, candidates| !candidates.is_empty());
        self.count = self.by_key.values().map(Vec::len).sum();
    }
}

/// Prepares `body`'s authored geometry, as the engine's own admission would.
/// Authored shapes this process prepared ([`shape_preparations`]).
static PREPARATIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many authored shapes this process prepared so far: work evidence (#1919), since each
/// distinct shape is prepared once, however many worlds admit it.
pub(super) fn shape_preparations() -> u64 {
    PREPARATIONS.load(std::sync::atomic::Ordering::Relaxed)
}

fn prepare_source(body: &RigidBody) -> Result<(ShapeSource, PreparedShape), PhysicsError> {
    PREPARATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let failed = |failure| engine_error("prepare authored body", failure);
    if let Some(mesh) = &body.mesh {
        let vertices: Vec<Vector> = mesh
            .vertices
            .iter()
            .map(|&vertex| vector(super::from_units(vertex)))
            .collect();
        let prepared =
            PreparedTriangleMesh::new(&vertices, mesh.triangles.clone()).map_err(failed)?;
        return Ok((
            ShapeSource::Mesh(std::sync::Arc::clone(mesh)),
            PreparedShape::Mesh(prepared),
        ));
    }
    let Kind::Rock(shape) = body.kind else {
        unreachable!("only meshes and rocks are prepared");
    };
    let points: Vec<Vector> = shape
        .hull(body.half_extents)
        .into_iter()
        .map(vector)
        .collect();
    let prepared = PreparedConvexHull::new(&points).map_err(failed)?;
    Ok((
        ShapeSource::Rock(shape, body.half_extents),
        PreparedShape::Hull(prepared),
    ))
}

/// Prepares `body`'s authored geometry ahead of the first world admitting it (#1919); see
/// [`prepared_shape`]. Returns the work it took: the mesh's triangles, or the rock's hull points,
/// and 0 when it was prepared already or the body has no authored geometry.
pub(super) fn prepare_shape(body: &RigidBody) -> Result<usize, PhysicsError> {
    let Some(key) = shape_key(body) else {
        return Ok(0);
    };
    let known = SHAPES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .find(key, body)
        .is_some();
    if known {
        return Ok(0);
    }
    prepared_shape(body)?;
    Ok(body
        .mesh
        .as_ref()
        .map_or(ROCK_PREPARATION_WORK, |mesh| mesh.triangles.len()))
}

/// The work of preparing one rock's hull, in triangles of mesh preparation: the hull's QuickHull
/// over its few dozen points.
const ROCK_PREPARATION_WORK: usize = 64;

/// The collision layer of the floor half-space in the dynamic-piece worlds: a piece over ground
/// that dips below it masks it out (#667, [`super::shared::over_open_floor`]).
const FLOOR_LAYER: u32 = 1 << 1;

/// `body`'s engine body in a dynamic-piece world: the floor on its own layer.
fn response_body(body: &RigidBody) -> Body {
    let mut engine = engine_body(body);
    if matches!(body.kind, Kind::Floor) {
        engine.layers = CollisionLayers3d::new(FLOOR_LAYER, u32::MAX);
    }
    engine
}

/// [`insert_response_body`] into a dynamic-piece lane, the floor on its own layer.
fn insert_lane_body(
    engine: &mut physics_engine::approximate::World,
    body: &RigidBody,
) -> Result<EngineId, PhysicsError> {
    if matches!(body.kind, Kind::Floor) {
        return engine
            .add_body(response_body(body))
            .map_err(|failure| engine_error("add lane floor", failure));
    }
    insert_response_body(engine, body)
}

/// The collision layer of the resting debris the response lane retains: only debris meets it,
/// so props and boulders, which step in the same lane, pass it as they did in lanes of their
/// own (#521).
const RESTING_DEBRIS_LAYER: u32 = 1 << 2;
/// A static body a step leaves out (a moving prop's own box, a boulder's own sphere) stays in
/// the lane on no layer, so nothing meets it until a later step takes it back.
const HIDDEN: CollisionLayers3d = CollisionLayers3d::new(0, 0);

/// A piece's layers: everything, less the floor where the ground dips below it and less the
/// resting debris unless the piece is debris itself.
fn piece_layers(open_floor: bool, debris: bool) -> CollisionLayers3d {
    let mut mask = u32::MAX;
    if open_floor {
        mask &= !FLOOR_LAYER;
    }
    if !debris {
        mask &= !RESTING_DEBRIS_LAYER;
    }
    CollisionLayers3d::new(u32::MAX, mask)
}

/// A static lane body's own layers: the floor's, else every layer.
fn static_layers(body: &RigidBody) -> CollisionLayers3d {
    if matches!(body.kind, Kind::Floor) {
        response_body(body).layers
    } else {
        CollisionLayers3d::ALL
    }
}

/// `body`'s engine body, keyed by its game ID: a unit is an external capsule, everything else
/// static.
fn engine_body(body: &RigidBody) -> Body {
    let key = body.id.0;
    match body.kind {
        Kind::Moving => {
            let mut engine_body =
                Body::keyed(key, collider(body), lifted(body.collider_centre()), 1.0);
            engine_body.external = true;
            engine_body
        }
        Kind::Floor => Body::keyed(key, Shape::HalfSpace, vector(body.position), 0.0),
        // A ramp (#59) is the engine's wedge, which rises toward local -X, turned about Y
        // toward the ramp's rise; along Z its local X extent is the box's Z extent.
        Kind::Ramp(rises) => {
            let [hx, hy, hz] = exact(body.half_extents);
            let (half, turn) = match rises {
                crate::RampRise::NegX => (Vector(hx, hy, hz), 0.0),
                crate::RampRise::PosX => (Vector(hx, hy, hz), std::f32::consts::PI),
                crate::RampRise::PosZ => (Vector(hz, hy, hx), std::f32::consts::FRAC_PI_2),
                crate::RampRise::NegZ => (Vector(hz, hy, hx), -std::f32::consts::FRAC_PI_2),
            };
            let mut wedge = Body::keyed(key, Shape::Wedge(half), vector(body.position), 0.0);
            let (sin, cos) = libm::sincosf(turn / 2.0);
            wedge.orientation = Quaternion(0.0, sin, 0.0, cos);
            wedge
        }
        // A boulder as units meet it (#299) is the engine's real sphere, never a box.
        Kind::Sphere => {
            let radius = exact(body.half_extents)[0];
            Body::keyed(key, Shape::Sphere(radius), vector(body.position), 0.0)
        }
        // A moving platform (#56) is a static box the adapter moves in place where the zone
        // moves it; authored meshes and rocks are admitted through their geometry APIs above.
        // A summoned wall (#293) is the engine's own oriented box, not an axis-aligned bound.
        Kind::TurnedBox { half, yaw } => {
            let mut turned = Body::keyed(
                key,
                Shape::Box(vector(exact(half))),
                vector(body.position),
                0.0,
            );
            let [x, y, z, w] = super::yaw_quaternion(yaw);
            turned.orientation = Quaternion(x, y, z, w);
            turned
        }
        Kind::Fixed | Kind::Platform => Body::keyed(
            key,
            Shape::Box(vector(exact(body.half_extents))),
            vector(body.position),
            0.0,
        ),
        Kind::Rock(_) => unreachable!("authored rocks use add_convex_hull"),
    }
}

impl World {
    pub fn add_body(&mut self, body: RigidBody) -> Result<(), PhysicsError> {
        if self.bodies.contains_key(&body.id) {
            return Err(error(format!("physics body {} already exists", body.id.0)));
        }
        if body
            .position
            .iter()
            .chain(&body.velocity)
            .any(|value| !value.is_finite())
        {
            return Err(error("physics body state must be finite"));
        }
        let handle = self.insert(&body)?;
        self.handles.insert(body.id, handle);
        self.track(&body, true);
        self.bodies.insert(body.id, body);
        Ok(())
    }

    pub fn replace_body(&mut self, body: RigidBody) -> Result<(), PhysicsError> {
        if self.remove_body(body.id).is_none() {
            return Err(error(format!("physics body {} is missing", body.id.0)));
        }
        self.add_body(body)
    }

    /// Trims a moving body's capsule and raises its centre `rise` units (#1605). The engine has
    /// no resize, so the body leaves and joins again keyed by its game ID, at the same place in
    /// the body order; its support and ground-gap answers are cast afresh, as for a body placed
    /// or recovered.
    pub fn retrim(&mut self, id: BodyId, trim: super::Trim, rise: u16) -> Result<(), PhysicsError> {
        let mut body = self
            .remove_body(id)
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        body.trim = trim;
        body.position[1] += f32::from(rise);
        self.add_body(body)
    }

    pub fn remove_body(&mut self, id: BodyId) -> Option<RigidBody> {
        let body = self.bodies.remove(&id)?;
        if let Some(handle) = self.handles.remove(&id) {
            self.engine.remove_body(handle);
            self.games.remove(&handle.to_bits());
        }
        self.track(&body, false);
        Some(body)
    }

    pub fn body(&self, id: BodyId) -> Option<&RigidBody> {
        self.bodies.get(&id)
    }

    pub fn set_position(&mut self, id: BodyId, position: Vec3i) -> Result<(), PhysicsError> {
        let position = exact(position);
        let body = self
            .bodies
            .get_mut(&id)
            .filter(|body| body.is_moving())
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        if body.position == position {
            return Ok(());
        }
        body.position = position;
        let centre = body.collider_centre();
        self.movers_by_cell.moved(id, position);
        let handle = self.handles[&id];
        self.engine
            .set_kinematic_position(handle, lifted(centre))
            .map_err(|failure| engine_error("set_kinematic_position", failure))
    }

    fn platform_mut(&mut self, id: BodyId) -> Result<&mut RigidBody, PhysicsError> {
        self.bodies
            .get_mut(&id)
            .filter(|body| body.is_platform())
            .ok_or_else(|| error(format!("platform body {} is missing", id.0)))
    }

    pub fn move_platform(&mut self, id: BodyId, to: Vec3i) -> Result<(), PhysicsError> {
        let platform = self.platform_mut(id)?;
        let to = exact(to);
        platform.velocity = [0, 1, 2].map(|axis| to[axis] - platform.position[axis]);
        Ok(())
    }

    pub fn place_platform(&mut self, id: BodyId, to: Vec3i) -> Result<(), PhysicsError> {
        let platform = self.platform_mut(id)?;
        let by = [0, 1, 2].map(|axis| exact(to)[axis] - platform.position[axis]);
        self.shift_platform(id, by)
    }

    /// Moves platform `id`'s static box by `by`, in place (`set_static_position`).
    fn shift_platform(&mut self, id: BodyId, by: [f32; 3]) -> Result<(), PhysicsError> {
        let platform = self.platform_mut(id)?;
        for (axis, delta) in platform.position.iter_mut().zip(by) {
            *axis += delta;
        }
        platform.velocity = [0.0; 3];
        let position = platform.position;
        let before = [0, 1, 2].map(|axis| position[axis] - by[axis]);
        self.shift_static(id, before)
    }

    pub fn move_fixed(&mut self, id: BodyId, to: Vec3i) -> Result<(), PhysicsError> {
        let body = self
            .bodies
            .get_mut(&id)
            .filter(|body| matches!(body.kind, Kind::Fixed) && body.mesh.is_none())
            .ok_or_else(|| error(format!("fixed physics body {} is missing", id.0)))?;
        let before = std::mem::replace(&mut body.position, exact(to));
        // The support answers are cast afresh, as after a replacement: a move reports a body
        // pressed into geometry grounded where a cast from its pose, a restored zone's answer,
        // may not.
        self.probes.get_mut().support.clear();
        self.shift_static(id, before)
    }

    /// Moves the engine's static box of body `id` from `before` to the body's position, in place.
    fn shift_static(&mut self, id: BodyId, before: [f32; 3]) -> Result<(), PhysicsError> {
        let (position, half) = platform_box(&self.bodies[&id]);
        let handle = self.handles[&id];
        self.static_changed(id);
        let revision = self.engine.static_revision();
        self.engine
            .set_static_position(handle, vector(position))
            .map_err(|failure| engine_error("set_static_position", failure))?;
        self.keep_far_probes(revision, [(before, half), (position, half)]);
        Ok(())
    }

    /// Keeps the cached ground probes and support tests that moving a static box (a platform's
    /// #1869, a walking NPC's) cannot have changed.
    /// The shift raised the engine's static revision from `revision`, which every cached answer
    /// is keyed by, but it changed the static geometry only inside the box `before`
    /// and after it. An answer that held at `revision` for a pose out of reach of both boxes
    /// ([`near_platform`]) is the answer a fresh cast would give now, so it is carried to the new
    /// revision; one within reach stays behind and is cast again. Without this, one lift
    /// anywhere in a zone had every moving body's probes cast again on each tick it moved.
    fn keep_far_probes(&mut self, revision: u64, boxes: [PlatformBox; 2]) {
        let now = self.engine.static_revision();
        if now == revision {
            return;
        }
        let bodies = &self.bodies;
        let far = |id: &BodyId, position: [u32; 3]| {
            let position = position.map(f32::from_bits);
            bodies.get(id).is_some_and(|body| {
                boxes
                    .iter()
                    .all(|&platform| !near_platform(body, position, platform))
            })
        };
        for (id, gap) in &mut self.ground_gaps {
            if gap.revision == revision && far(id, gap.position) {
                gap.revision = now;
            }
        }
        for (id, support) in &mut self.probes.get_mut().support {
            if support.revision == revision && far(id, support.position) {
                support.revision = now;
            }
        }
    }

    /// Whether moving `body` stands on platform `platform`: walkable top within the ground
    /// prediction below it.
    fn stands_on(&self, body: &RigidBody, platform: BodyId) -> Result<bool, PhysicsError> {
        let Some(&target) = self.handles.get(&platform) else {
            return Ok(false);
        };
        let offset = self.settings.offset;
        let predict = offset + GROUND_PREDICTION_UNITS;
        let reach = predict + offset;
        let cast = ShapeCast::new(
            QueryPose::new(collider(body), lifted(body.collider_centre())),
            Vector(0.0, -reach, 0.0),
        );
        let filter = QueryFilter {
            exclude: Some(self.handles[&body.id]),
            ..QueryFilter::default()
        };
        let mut probes = self.probes.lock();
        let hits = &mut probes.hits;
        hits.clear();
        self.engine
            .cast_shape(cast, filter, hits)
            .map_err(|failure| engine_error("platform support cast", failure))?;
        let min_up = libm::cosf(self.settings.max_slope);
        Ok(hits.iter().any(|hit| {
            hit.body == target
                && (hit.starts_overlapping || hit.normal.1 >= min_up)
                && hit.fraction * reach <= predict
        }))
    }

    pub fn set_velocity(&mut self, id: BodyId, velocity: Vec3i) -> Result<(), PhysicsError> {
        let body = self
            .bodies
            .get_mut(&id)
            .filter(|body| body.is_moving())
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        body.velocity = from_subunits(velocity);
        Ok(())
    }

    /// Step-up for walking moves, and following ground down as far as it climbs (#1640,
    /// [`Self::step_down`]). The engine's own 5 cm snap stays for every move, so a fall or a
    /// jump is never pulled down a step.
    #[allow(clippy::cast_precision_loss, clippy::unnecessary_wraps)]
    pub fn set_step_up(&mut self, step_up: Option<StepUp>) -> Result<(), PhysicsError> {
        self.autostep = step_up.map(|step| Autostep {
            max_height: step.max_height as f32,
            min_width: step.min_width as f32,
        });
        Ok(())
    }

    /// With step-up on (#1640), after a batch of moves: weightless bodies keep their own
    /// vertical motion ([`Self::unsnap_weightless`]) and walks follow steps down
    /// ([`Self::follow_steps_down`]).
    fn step_down(&mut self, moves: &[CharacterMove], walks: &[bool]) -> Result<(), PhysicsError> {
        if self.autostep.is_none() {
            return Ok(());
        }
        self.unsnap_weightless(moves)?;
        self.follow_steps_down(walks)
    }

    /// Takes back the engine's own snap to ground from a weightless body's move (#1640): a
    /// swimmer or climber keeps the vertical motion the zone gave it, so one swimming level
    /// along a lake's bank is never pulled down the bank. The snap is the only thing that
    /// leaves a grounded move lower than it asked, and it is a straight drop at the move's
    /// end, so the body is raised back by it.
    fn unsnap_weightless(&mut self, moves: &[CharacterMove]) -> Result<(), PhysicsError> {
        let reach = self.settings.offset + self.settings.snap_to_ground.unwrap_or(0.0);
        let mut results = std::mem::take(&mut self.results);
        let mut outcome = Ok(());
        for (result, request) in results.iter_mut().zip(moves) {
            let id = self.games[&result.body.to_bits()];
            let snapped = request.desired.1 - result.translation.1;
            if !result.grounded || snapped <= 1.0e-3 {
                continue;
            }
            let Some(body) = self.bodies.get_mut(&id).filter(|body| body.weightless) else {
                continue;
            };
            let lift = snapped.min(reach);
            body.position[1] += lift;
            let (position, centre) = (body.position, body.collider_centre());
            self.movers_by_cell.moved(id, position);
            self.probes.get_mut().support.remove(&id);
            if let Err(failure) = self
                .engine
                .set_kinematic_position(result.body, lifted(centre))
                .map_err(|failure| engine_error("set_kinematic_position", failure))
            {
                outcome = Err(failure);
                break;
            }
            result.translation.1 += lift;
            result.grounded = false;
        }
        self.results = results;
        outcome
    }

    /// Follows a walk down a step (#1640): a walking move that left its support without rising
    /// sets the body down on walkable static support within the step height below, as the
    /// engine's snap to ground would with that reach, and reports it grounded. Only walks:
    /// a swimmer, a fall or a jump keeps its own vertical motion.
    fn follow_steps_down(&mut self, walks: &[bool]) -> Result<(), PhysicsError> {
        let Some(step) = self.autostep else {
            return Ok(());
        };
        let mut results = std::mem::take(&mut self.results);
        let mut outcome = Ok(());
        for (result, _) in results
            .iter_mut()
            .zip(walks)
            .filter(|(result, walked)| **walked && !result.grounded && result.translation.1 <= 0.0)
        {
            let id = self.games[&result.body.to_bits()];
            let gap = match self.probe_gap(&self.bodies[&id], step.max_height) {
                Ok(Some(gap)) if gap > 1.0e-3 => gap,
                Ok(_) => continue,
                Err(failure) => {
                    outcome = Err(failure);
                    break;
                }
            };
            let Some(body) = self.bodies.get_mut(&id) else {
                continue;
            };
            body.position[1] -= gap;
            let (position, centre) = (body.position, body.collider_centre());
            self.movers_by_cell.moved(id, position);
            self.probes.get_mut().support.remove(&id);
            if let Err(failure) = self
                .engine
                .set_kinematic_position(result.body, lifted(centre))
                .map_err(|failure| engine_error("set_kinematic_position", failure))
            {
                outcome = Err(failure);
                break;
            }
            result.translation.1 -= gap;
            result.grounded = true;
        }
        self.results = results;
        outcome
    }

    pub fn set_stepless(&mut self, id: BodyId, stepless: bool) {
        if stepless {
            self.stepless.insert(id);
        } else {
            self.stepless.remove(&id);
        }
    }

    pub fn set_weightless(&mut self, id: BodyId, weightless: bool) -> Result<(), PhysicsError> {
        let body = self
            .bodies
            .get_mut(&id)
            .filter(|body| body.is_moving())
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        body.weightless = weightless;
        Ok(())
    }

    pub fn set_asleep(&mut self, id: BodyId, asleep: bool) -> Result<(), PhysicsError> {
        let body = self
            .bodies
            .get_mut(&id)
            .filter(|body| body.is_moving())
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        body.asleep = asleep;
        Ok(())
    }

    /// Lays `terrain` as an engine heightfield: rows along +Z, columns along +X, heights
    /// row-major as the content stores them, with the flat cells removed like the Rapier
    /// backend removes them.
    pub fn set_terrain(&mut self, id: BodyId, terrain: crate::Terrain) {
        let prepared = prepared_heightfield(&terrain);
        self.install_terrain(id, terrain, prepared);
    }

    pub fn set_query_terrain(&mut self, id: BodyId, terrain: crate::Terrain) {
        let prepared = prepare(&terrain);
        self.install_terrain(id, terrain, prepared);
    }

    fn install_terrain(&mut self, id: BodyId, terrain: crate::Terrain, prepared: Prepared) {
        self.response = None;
        if let Some(ground) = self.ground.take() {
            for body in ground.bodies {
                self.engine.remove_body(body);
                self.games.remove(&body.to_bits());
            }
        }
        let bodies = prepared
            .iter()
            .map(|field| {
                let body = self
                    .engine
                    .add_prepared_heightfield(field, Material::default(), None)
                    .expect("a prepared heightfield is admitted");
                self.games.insert(body.to_bits(), id);
                body
            })
            .collect();
        self.ground = Some(Ground {
            terrain,
            prepared,
            bodies,
            floor: id,
        });
    }
}

/// `terrain`'s heightfields prepared now: the grid, then each fine patch (#1625).
fn prepare(terrain: &crate::Terrain) -> Prepared {
    std::iter::once(heightfield(terrain))
        .chain(
            terrain
                .patches
                .iter()
                .map(|patch| patch_heightfield(terrain, patch)),
        )
        .map(|desc| {
            // Content validation already bounds the grid; an engine refusal is a broken
            // invariant.
            PreparedHeightfield::new(&desc).expect("validated terrain is a valid heightfield")
        })
        .collect()
}

/// Prepares `terrain` as a heightfield now, so the next world laid on it ([`World::set_terrain`])
/// reuses it (#855: the browser does this in an idle moment before entering the world).
pub(super) fn prepare_terrain(terrain: &crate::Terrain) {
    drop(prepared_heightfield(terrain));
}

/// A terrain being prepared a part at a time ([`prepare_terrain_part`]).
struct PartlyPrepared {
    terrain: crate::Terrain,
    /// The grid's description, made and not yet prepared.
    grid: Option<HeightfieldDesc>,
    /// The heightfields prepared so far, in [`prepare`]'s order.
    fields: Vec<PreparedHeightfield>,
}

/// The one terrain [`prepare_terrain_part`] is preparing.
static PARTLY: Mutex<Option<PartlyPrepared>> = Mutex::new(None);

/// Prepares the next part of `terrain` (#1919): the grid's description, the grid, then one fine
/// patch, each a part of [`prepare_terrain`] (the grid alone about 60 % of it). The last part
/// makes the prepared terrain what [`prepare_terrain`] makes, for every world laid on it.
/// Returns whether `terrain` is prepared.
pub(super) fn prepare_terrain_part(terrain: &crate::Terrain) -> bool {
    let known = PREPARED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|(known, _)| known == terrain);
    if known {
        return true;
    }
    let mut partly = PARTLY.lock().unwrap_or_else(PoisonError::into_inner);
    let state = match &mut *partly {
        Some(state) if state.terrain == *terrain => state,
        other => other.insert(PartlyPrepared {
            terrain: terrain.clone(),
            grid: None,
            fields: Vec::new(),
        }),
    };
    let prepare = |desc: &HeightfieldDesc| {
        // Content validation already bounds the grid; an engine refusal is a broken invariant.
        PreparedHeightfield::new(desc).expect("validated terrain is a valid heightfield")
    };
    if state.fields.is_empty() {
        match state.grid.take() {
            None => state.grid = Some(heightfield(terrain)),
            Some(grid) => state.fields.push(prepare(&grid)),
        }
        return false;
    }
    if let Some(patch) = terrain.patches.get(state.fields.len() - 1) {
        state
            .fields
            .push(prepare(&patch_heightfield(terrain, patch)));
        return false;
    }
    let fields: Prepared = std::mem::take(&mut state.fields).into();
    *partly = None;
    drop(partly);
    let mut prepared = PREPARED.lock().unwrap_or_else(PoisonError::into_inner);
    if !prepared.iter().any(|(known, _)| known == terrain) {
        if prepared.len() == PREPARED_TERRAINS {
            prepared.remove(0);
        }
        prepared.push((terrain.clone(), fields));
    }
    true
}

/// How many distinct terrains [`prepared_heightfield`] keeps prepared.
const PREPARED_TERRAINS: usize = 4;

/// Terrains this process prepared most recently, newest last.
static PREPARED: Mutex<Vec<(crate::Terrain, Prepared)>> = Mutex::new(Vec::new());

/// `terrain` prepared as engine heightfields, shared with every earlier world on the same
/// terrain (#869). Preparing the zone grid takes about 160 ms, and the browser's local host
/// rebuilds a world from its snapshot for each world save every 5 s; the prepared terrain is
/// immutable and a pure function of `terrain`, so sharing it changes no result.
fn prepared_heightfield(terrain: &crate::Terrain) -> Prepared {
    let mut prepared = PREPARED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(index) = prepared.iter().position(|(known, _)| known == terrain) {
        let entry = prepared.remove(index);
        let shared = entry.1.clone();
        prepared.push(entry);
        return shared;
    }
    let shared = prepare(terrain);
    if prepared.len() == PREPARED_TERRAINS {
        prepared.remove(0);
    }
    prepared.push((terrain.clone(), shared.clone()));
    shared
}

/// `terrain` as an engine heightfield (see [`World::set_terrain`]).
fn heightfield(terrain: &crate::Terrain) -> HeightfieldDesc {
    let (columns, rows) = (usize::from(terrain.columns), usize::from(terrain.rows));
    // Flat cells are left to the floor half-space, as on the Rapier backend; flat cells next to
    // a basin stay, since a body straddling its edge has the floor opened under it (#274).
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let cell_centre =
        |index: usize, origin: i32| origin + index as i32 * terrain.step + terrain.step / 2;
    // A cell a fine patch refines is that patch's heightfield's (#1625).
    #[allow(clippy::cast_possible_wrap)]
    let refined = |row: usize, column: usize| {
        !terrain.patches.is_empty() && terrain.patch_of(column as i64, row as i64).is_some()
    };
    let removed_cells = (0..rows - 1)
        .flat_map(|row| (0..columns - 1).map(move |column| (row, column)))
        .map(|(row, column)| {
            refined(row, column)
                || [
                    (row, column),
                    (row + 1, column),
                    (row, column + 1),
                    (row + 1, column + 1),
                ]
                .iter()
                .all(|&(r, c)| terrain.heights[r * columns + c] == 0)
                    && terrain.low_within(
                        cell_centre(column, terrain.origin[0]),
                        cell_centre(row, terrain.origin[1]),
                        terrain.step,
                    ) >= 0
        })
        .collect();
    #[allow(clippy::cast_precision_loss)]
    HeightfieldDesc {
        origin: Vector(terrain.origin[0] as f32, 0.0, terrain.origin[1] as f32),
        cell_size: (terrain.step as f32, terrain.step as f32),
        columns,
        rows,
        heights: terrain
            .heights
            .iter()
            .map(|&height| height as f32)
            .collect(),
        removed_cells: Some(removed_cells),
        material: Material::default(),
    }
}

/// `patch` of `terrain` as an engine heightfield over its fine samples (#1625). Its border lies
/// exactly on the coarse cells' edges around it. Flat fine cells are left to the floor like
/// flat grid cells.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn patch_heightfield(terrain: &crate::Terrain, patch: &crate::TerrainPatch) -> HeightfieldDesc {
    let (columns, rows) = (patch.columns(), patch.rows());
    let heights = terrain.fine_heights(patch);
    let ([x0, z0], fine) = terrain.fine_origin(patch);
    let centre = |index: usize, origin: i32| origin + index as i32 * fine + fine / 2;
    let removed_cells = (0..rows - 1)
        .flat_map(|row| (0..columns - 1).map(move |column| (row, column)))
        .map(|(row, column)| {
            [(0, 0), (1, 0), (0, 1), (1, 1)]
                .iter()
                .all(|&(dc, dr)| heights[(row + dr) * columns + column + dc] == 0.0)
                && terrain.low_within(centre(column, x0), centre(row, z0), fine) >= 0
        })
        .collect();
    HeightfieldDesc {
        origin: Vector(x0 as f32, 0.0, z0 as f32),
        cell_size: (fine as f32, fine as f32),
        columns,
        rows,
        heights: heights.iter().map(|&height| height as f32).collect(),
        removed_cells: Some(removed_cells),
        material: Material::default(),
    }
}

impl World {
    pub fn terrain_height(&self, x: i32, z: i32) -> Option<f32> {
        let ground = self.ground.as_ref()?;
        let (top, distance) = super::terrain_probe_span(&ground.terrain, x, z);
        // The same probe as the Rapier backend: a hundredth of a unit off the grid lines.
        #[allow(clippy::cast_precision_loss)]
        let ray = RayCast::new(
            Vector(x as f32 + 0.01, top, z as f32 + 0.01),
            Vector(0.0, -distance, 0.0),
        );
        let mut hits = Vec::new();
        if let Err(failure) = self.engine.cast_ray(ray, QueryFilter::default(), &mut hits) {
            self.probes.lock().fail("terrain ray", failure);
            return None;
        }
        hits.iter()
            .find(|hit| ground.bodies.contains(&hit.body))
            .map(|hit| top - hit.fraction * distance)
    }

    /// Moves `moves` in one engine batch and takes the results back into game state: exact
    /// positions from the engine's poses, and each body's grounded result.
    fn run_batch(&mut self, moves: &[CharacterMove]) -> Result<(), PhysicsError> {
        let mut results = std::mem::take(&mut self.results);
        let outcome = self
            .engine
            .move_characters(moves, &mut results)
            .map_err(|failure| engine_error("move_characters", failure));
        if outcome.is_ok() {
            let revision = self.engine.static_revision();
            let support = &mut self.probes.get_mut().support;
            for (result, request) in results.iter().zip(moves) {
                let id = self.games[&result.body.to_bits()];
                let Some(body) = self.bodies.get_mut(&id) else {
                    continue;
                };
                if result.translation != Vector::ZERO || result.depenetration != Vector::ZERO {
                    // A trimmed capsule (#1605) or a wide body's ball (#1692) sits its rise
                    // above the body's centre; any other one's rise is zero, which leaves its
                    // position exact.
                    let rise = body.rise();
                    let left = self
                        .engine
                        .body(result.body)
                        .map(|engine| engine.position)
                        .ok_or_else(|| error("moved engine body vanished"))?;
                    let [x, y, z] = lowered(left);
                    body.position = [x, y - rise, z];
                    self.movers_by_cell.moved(id, body.position);
                    // The body's position is canonical, the engine's pose is not: where the
                    // offsets between them round (a low capsule under a centre past a power of
                    // two), the engine goes on from the pose a restored body gets, and its
                    // support is cast from there (#1951).
                    let own = lifted(body.collider_centre());
                    if own != left {
                        self.engine
                            .set_kinematic_position(result.body, own)
                            .map_err(|failure| engine_error("set_kinematic_position", failure))?;
                        support.remove(&id);
                        continue;
                    }
                }
                // The move's grounded result is the engine's support test at the pose it left,
                // [`World::grounded`]'s own test, so it answers until that would differ.
                support.insert(
                    id,
                    Support {
                        revision,
                        position: body.position.map(f32::to_bits),
                        open: request.exclude,
                        grounded: result.grounded,
                    },
                );
            }
        }
        self.results = results;
        outcome
    }

    /// Advances one tick like the Rapier backend: gravity unless grounded and not rising, one
    /// character move per moving body (all in one batch), then landing, a ceiling or a fall that
    /// moved nowhere (#1893) ends the vertical velocity and the horizontal velocity becomes what
    /// the move realized.
    ///
    /// Moving platforms (#56) carry the units standing on them that are not rising, as on the
    /// Rapier backend: a platform's displacement is added to each rider's move, a platform that
    /// does not rise moves before the units and a rising one after them.
    pub fn step(&mut self) -> Result<StepStats, PhysicsError> {
        let platforms: Vec<_> = self
            .platforms
            .iter()
            .map(|id| &self.bodies[id])
            .filter(|body| body.velocity != [0.0; 3])
            .map(|body| (body.id, body.velocity))
            .collect();
        let mut carried = BTreeMap::new();
        let mut platform_casts = 0;
        for &(platform, displacement) in &platforms {
            // Only a body beside the platform can stand on it (#1869): the others are passed
            // over without a cast, so a lift costs the zone's other units nothing.
            let bounds = platform_box(&self.bodies[&platform]);
            for body in self.moving.iter().map(|id| &self.bodies[id]) {
                if body.velocity[1] > 0.0
                    || carried.contains_key(&body.id)
                    || !near_platform(body, body.position, bounds)
                {
                    continue;
                }
                platform_casts += 1;
                if self.stands_on(body, platform)? {
                    carried.insert(body.id, displacement);
                }
            }
        }
        for &(platform, displacement) in &platforms {
            if displacement[1] <= 0.0 {
                self.shift_platform(platform, displacement)?;
            }
        }
        let stats = self.step_characters(&carried)?;
        for &(platform, displacement) in &platforms {
            if displacement[1] > 0.0 {
                self.shift_platform(platform, displacement)?;
            }
        }
        Ok(StepStats {
            platform_casts,
            ..stats
        })
    }

    fn step_characters(
        &mut self,
        carried: &BTreeMap<BodyId, [f32; 3]>,
    ) -> Result<StepStats, PhysicsError> {
        let mut moves = std::mem::take(&mut self.moves);
        moves.clear();
        let mut velocities = std::mem::take(&mut self.velocities);
        velocities.clear();
        let mut walks = std::mem::take(&mut self.walks);
        walks.clear();
        let mut ground_gaps = std::mem::take(&mut self.ground_gaps);
        let revision = self.engine.static_revision();
        let movers = || self.moving.iter().map(|id| &self.bodies[id]);
        let mut mover_pairs = 0;
        let mut near = std::mem::take(&mut self.near);
        // Asleep bodies (#814) sit the step out; the others still slide around them.
        for body in movers().filter(|body| !body.asleep) {
            let mut velocity = body.velocity;
            let mut settle = 0.0;
            // Only a walk steps up (#1640): a body standing (not rolling, its legs untucked), not
            // rising, swimming or climbing, on support or walking off a nosing. A jump, a fall
            // or a roll never climbs a ledge it meets.
            let mut walking = false;
            // Standing: neither rolling nor with tucked legs (#1605).
            let standing = body.trim.bottom == 0 && !self.stepless.contains(&body.id);
            // A swimmer (#274) keeps the zone's vertical velocity.
            if !body.weightless {
                // The probe sees only static geometry: it stands while neither that nor the
                // body's position changed (physics-engine `World::static_revision`).
                let position = body.position.map(f32::to_bits);
                let gap = match ground_gaps.get(&body.id) {
                    Some(cached) if cached.revision == revision && cached.position == position => {
                        cached.gap
                    }
                    _ => {
                        let gap = self.probe_ground_gap(body)?;
                        ground_gaps.insert(
                            body.id,
                            GroundGap {
                                revision,
                                position,
                                gap,
                            },
                        );
                        gap
                    }
                };
                let walks_off = match self.autostep {
                    Some(step) if standing && super::shared::walks_off(velocity, gap) => {
                        self.probe_gap(body, step.max_height)?.is_some()
                    }
                    _ => false,
                };
                if walks_off {
                    // Off a nosing ([`super::shared::walks_off`]): no fall; the step down sets
                    // it on the tread below.
                    walking = true;
                } else if let Some(gap) = gap.filter(|_| velocity[1] <= 0.0) {
                    velocity[1] = 0.0;
                    walking = standing;
                    if gap > 1.0e-3 {
                        settle = -gap;
                    }
                } else {
                    for (axis, gravity) in velocity.iter_mut().zip(self.gravity) {
                        *axis += gravity;
                    }
                }
            }
            velocities.push((body.id, velocity));
            walks.push(walking);
            let carry = carried.get(&body.id).copied().unwrap_or([0.0; 3]);
            if carried.contains_key(&body.id) {
                settle = 0.0;
            }
            let desired = [
                velocity[0] + carry[0],
                velocity[1] + settle + carry[1],
                velocity[2] + carry[2],
            ];
            // A slow walk into a riser reaches far enough to step it (#1640).
            let desired = if walking
                && self.autostep.is_some()
                && libm::hypotf(velocity[0], velocity[2]) < super::shared::STEP_REACH_UNITS
            {
                super::shared::reach_step(desired, self.riser_ahead(body)?)
            } else {
                desired
            };
            // Turned around touching characters as on the Rapier arm (#534, Rapier oracle),
            // examining only the movers whose cells its reach covers (#1149): a move with no
            // horizontal part is never turned, so it looks up none.
            if desired[0] != 0.0 || desired[2] != 0.0 {
                self.movers_by_cell.near(body, &mut near);
            } else {
                near.clear();
            }
            let desired = super::shared::slide_around(
                near.iter().map(|id| &self.bodies[id]),
                body,
                desired,
                &mut mover_pairs,
            );
            moves.push(CharacterMove {
                body: self.handles[&body.id],
                desired: vector(desired),
                exclude: self.open_floor(body),
                autostep: self.autostep.filter(|_| walking),
            });
        }
        self.ground_gaps = ground_gaps;
        self.near = near;
        let outcome = self
            .run_batch(&moves)
            .and_then(|()| self.step_down(&moves, &walks));
        self.moves = moves;
        if let Err(failure) = outcome {
            self.velocities = velocities;
            self.walks = walks;
            return Err(failure);
        }
        let mut moved_bodies = 0;
        for ((id, mut velocity), result) in velocities.iter().copied().zip(&self.results) {
            let moved = array(result.translation);
            // A fall that realized no movement at all is held where it is (a body between a
            // steep edge and the units around it, #1893): it ends like a landing, or the body
            // would gather fall speed on the spot without limit.
            let held =
                velocity[1] < 0.0 && moved == [0.0; 3] && result.depenetration == Vector::ZERO;
            if (result.grounded && velocity[1] <= 0.0)
                || (velocity[1] > 0.0 && moved[1] < velocity[1] - CEILING_TOLERANCE_UNITS)
                || held
            {
                velocity[1] = 0.0;
            }
            if moved != [0.0; 3] || result.depenetration != Vector::ZERO {
                moved_bodies += 1;
            }
            // The horizontal velocity is what the move realized, less what the platform carried.
            let carry = carried.get(&id).copied().unwrap_or([0.0; 3]);
            velocity[0] = moved[0] - carry[0];
            velocity[2] = moved[2] - carry[2];
            if let Some(body) = self.bodies.get_mut(&id) {
                body.velocity = velocity;
            }
        }
        let moving = velocities.len();
        self.velocities = velocities;
        self.walks = walks;
        Ok(StepStats {
            moving,
            moved_bodies,
            bodies: self.bodies.len(),
            visited: self.moving.len() + self.platforms.len(),
            mover_pairs,
            platform_casts: 0,
        })
    }

    /// The floor half-space's engine body when `body` stands over terrain that dips below it
    /// (a lake basin, #274; the same footprint test as the Rapier backend): there only the
    /// heightfield is ground, and the body's move (`CharacterMove::exclude`), its support cast
    /// and the casts of its own capsule ([`Self::cast_body`]) pass through the floor.
    fn open_floor(&self, body: &RigidBody) -> Option<EngineId> {
        let ground = self.ground.as_ref()?;
        #[allow(clippy::cast_possible_truncation)]
        let (x, z) = (
            body.position[0].round() as i32,
            body.position[2].round() as i32,
        );
        let reach = body.half_extents.x.max(body.half_extents.z) + 1;
        if ground.terrain.low_within(x, z, reach) >= 0 {
            return None;
        }
        self.handles.get(&ground.floor).copied()
    }

    /// Whether a moving body stands on static ground: physics-engine's own support test after a
    /// character move (`CharacterMoveResult::grounded`), walkable static support whose gap
    /// along its contact normal is within the ground prediction (offset + 5 cm). A body's move
    /// leaves its result; a body placed, added or recovered since, or whose static geometry or
    /// open floor changed, is answered by the same test cast here, so a restored zone answers
    /// as the unbroken run would (#1148).
    pub fn grounded(&self, id: BodyId) -> bool {
        let Some(body) = self.bodies.get(&id).filter(|body| body.is_moving()) else {
            return false;
        };
        let revision = self.engine.static_revision();
        let position = body.position.map(f32::to_bits);
        let open = self.open_floor(body);
        {
            let mut probes = self.probes.lock();
            if let Some(support) = probes.support.get(&id).copied()
                && support.revision == revision
                && support.position == position
                && support.open == open
            {
                probes.grounded.cached += 1;
                return support.grounded;
            }
            probes.grounded.casts += 1;
        }
        let grounded = match self.support_test(body) {
            Ok(grounded) => grounded,
            Err(failure) => {
                let mut probes = self.probes.lock();
                probes.failure.get_or_insert(failure);
                return false;
            }
        };
        self.probes.lock().support.insert(
            id,
            Support {
                revision,
                position,
                open,
                grounded,
            },
        );
        grounded
    }

    /// physics-engine's grounded test after a move that did not snap (its `support_hit` and
    /// prediction, `approximate::character`), cast from the body's pose: the body's capsule
    /// cast straight down by the controller's reach meets walkable static support whose gap,
    /// measured along the contact normal, is within the ground prediction. A move that snapped
    /// left the body at the contact offset, which this test also accepts.
    fn support_test(&self, body: &RigidBody) -> Result<bool, PhysicsError> {
        let offset = self.settings.offset;
        let predict = offset + GROUND_PREDICTION_UNITS;
        let min_up = libm::cosf(self.settings.max_slope);
        let reach =
            (predict / min_up).max(offset + self.settings.snap_to_ground.unwrap_or(0.0)) + offset;
        let hit = self.support_hit(body, collider(body), -Vector::Y * reach)?;
        Ok(hit.is_some_and(|hit| hit.fraction * reach * hit.normal.1 <= predict))
    }

    fn probe_ground_gap(&self, body: &RigidBody) -> Result<Option<f32>, PhysicsError> {
        self.probe_gap(body, GROUND_PREDICTION_UNITS)
    }

    /// The gap to walkable static support within `depth` (units) beyond the contact offset
    /// below `body`.
    fn probe_gap(&self, body: &RigidBody, depth: f32) -> Result<Option<f32>, PhysicsError> {
        let offset = self.settings.offset;
        let reach = offset + depth;
        let (half_segment, radius) = body.capsule();
        Ok(self
            .support_hit(
                body,
                Shape::capsule(half_segment, radius + offset),
                Vector(0.0, -reach, 0.0),
            )?
            .map(|hit| hit.fraction * reach))
    }

    /// The first walkable static support `shape` meets cast from `body` by `down`, from the
    /// reused hit buffer: a too-steep face met first (a ramp's chute end) is passed over, as
    /// physics-engine's own support test does (physics-engine #395), and a terrain's steep face
    /// gives way to the walkable contact beside it that it hid, by the engine's own rule
    /// (`World::support_of`, #1580). Over the lake basin the floor is open, as in the body's
    /// moves.
    fn support_hit(
        &self,
        body: &RigidBody,
        shape: Shape,
        down: Vector,
    ) -> Result<Option<QueryHit>, PhysicsError> {
        let cast = ShapeCast::new(QueryPose::new(shape, lifted(body.collider_centre())), down);
        let filter = QueryFilter {
            exclude: Some(self.handles[&body.id]),
            ..QueryFilter::default()
        };
        let mut probes = self.probes.lock();
        let hits = &mut probes.hits;
        hits.clear();
        self.engine
            .cast_shape(cast, filter, hits)
            .map_err(|failure| engine_error("grounded cast", failure))?;
        let open = self.open_floor(body);
        Ok(hits.iter().find_map(|hit| {
            (Some(hit.body) != open
                && (hit.starts_overlapping || hit.normal.1 > 0.0)
                && self
                    .games
                    .get(&hit.body.to_bits())
                    .and_then(|game| self.bodies.get(game))
                    .is_none_or(|body| !body.is_moving()))
            // Up within the slope limit and, on a mesh or terrain, some face at the touched
            // point too, so a palisade stake's tip or a crease of two steep terrain faces is
            // no ground (physics-engine #603, #683, #1580).
            .then(|| self.engine.support_of(hit, cast, self.settings.max_slope))
            .flatten()
        }))
    }

    /// Whether a static face too steep to stand on lies just ahead of `body` along its
    /// horizontal velocity and facing it within 45° (#1640): a riser a walk heads into. One short
    /// sweep of the sphere at the foot of its capsule, as far as the contact offset and
    /// [`RISER_REACH_UNITS`]: the feet alone, whatever its capsule's top and bottom trim (a restored
    /// world grows capsules back from low, so they are no canonical state), as narrow as its side
    /// trim (#1692).
    fn riser_ahead(&self, body: &RigidBody) -> Result<bool, PhysicsError> {
        let [x, _, z] = body.velocity;
        let length = libm::hypotf(x, z);
        if length == 0.0 {
            return Ok(false);
        }
        let reach = self.settings.offset + RISER_REACH_UNITS;
        let ahead = Vector(x / length * reach, 0.0, z / length * reach);
        let radius = body.capsule().1;
        #[allow(clippy::cast_precision_loss)]
        let feet = body.position[1] - body.half_extents.y as f32 + radius;
        let cast = ShapeCast::new(
            QueryPose::new(
                Shape::Sphere(radius),
                lifted([body.position[0], feet, body.position[2]]),
            ),
            ahead,
        );
        let filter = QueryFilter {
            exclude: Some(self.handles[&body.id]),
            ..QueryFilter::default()
        };
        let mut probes = self.probes.lock();
        let hits = &mut probes.hits;
        hits.clear();
        self.engine
            .cast_shape(cast, filter, hits)
            .map_err(|failure| engine_error("riser cast", failure))?;
        let min_up = libm::cosf(self.settings.max_slope);
        let (forward_x, forward_z) = (x / length, z / length);
        Ok(hits.iter().any(|hit| {
            let Vector(nx, ny, nz) = hit.normal;
            // Head-on within 45°: a walk along a wall is not slowed into a step.
            let facing = -(nx * forward_x + nz * forward_z);
            ny < min_up
                && facing >= std::f32::consts::FRAC_1_SQRT_2 * libm::hypotf(nx, nz)
                && facing > 0.0
                && self
                    .games
                    .get(&hit.body.to_bits())
                    .and_then(|game| self.bodies.get(game))
                    .is_none_or(|body| !body.is_moving())
        }))
    }

    pub fn overlap_query(&self, aabb: Aabb) -> Result<Vec<BodyId>, PhysicsError> {
        self.overlap_box(exact(aabb.center), exact(aabb.half_extents))
    }

    pub fn overlap_box(
        &self,
        centre: [f32; 3],
        half_extents: [f32; 3],
    ) -> Result<Vec<BodyId>, PhysicsError> {
        let pose = QueryPose::new(Shape::Box(vector(half_extents)), vector(centre));
        self.overlap_pose(pose)
    }

    pub fn overlap_capsule(
        &self,
        centre: [f32; 3],
        half_extents: [f32; 3],
    ) -> Result<Vec<BodyId>, PhysicsError> {
        // As `capsule_dimensions` and `capsule_lift`: a wide body is a ball on its feet (#1692).
        let radius = half_extents[0].max(half_extents[2]);
        let half_height = (half_extents[1] - radius).max(0.0);
        let lift = (radius - half_extents[1]).max(0.0);
        let [x, y, z] = centre;
        self.overlap_pose(QueryPose::new(
            Shape::capsule(half_height, radius),
            vector([x, y + lift, z]),
        ))
    }

    fn overlap_pose(&self, pose: QueryPose) -> Result<Vec<BodyId>, PhysicsError> {
        let mut hits = Vec::new();
        self.engine
            .overlap_shape(pose, QueryFilter::default(), &mut hits)
            .map_err(|failure| engine_error("overlap_shape", failure))?;
        let mut bodies: Vec<_> = hits
            .iter()
            .filter_map(|hit| self.games.get(&hit.body.to_bits()).copied())
            .collect();
        bodies.sort_unstable();
        bodies.dedup();
        Ok(bodies)
    }

    /// The first ray hit on a body accepted by `accept`, in the engine's order (fraction, then
    /// body order). The common case, an accepted first hit, needs no hit list.
    ///
    /// Where the terrain dips below the floor half-space (a lake basin or low land, #274), only
    /// the heightfield is ground, as for moves ([`Self::open_floor`]): a floor hit over such
    /// terrain is no hit, so a ray from low ground is not stopped at its start by the solid
    /// below y = 0 (#1019: an NPC on ground below 0 was out of every player's sight).
    fn first_ray_hit(
        &self,
        origin: [f32; 3],
        translation: [f32; 3],
        accept: &impl Fn(BodyId) -> bool,
    ) -> Option<(BodyId, physics_engine::approximate::RayHit)> {
        let ray = RayCast::new(vector(origin), vector(translation));
        let floor = self
            .ground
            .as_ref()
            .and_then(|ground| Some((ground, *self.handles.get(&ground.floor)?)));
        let open_floor = |hit: &physics_engine::approximate::RayHit| {
            floor.is_some_and(|(ground, floor)| {
                // Heights and coordinates stay within ±2³⁰ units, far inside `i32`.
                #[allow(clippy::cast_possible_truncation)]
                let (x, z) = (
                    (origin[0] + translation[0] * hit.fraction).round() as i32,
                    (origin[2] + translation[2] * hit.fraction).round() as i32,
                );
                hit.body == floor && ground.terrain.low_within(x, z, 1) < 0
            })
        };
        let game = |hit: &physics_engine::approximate::RayHit| {
            self.games
                .get(&hit.body.to_bits())
                .copied()
                .filter(|_| !open_floor(hit))
        };
        let first = match self.engine.cast_ray_first(ray, QueryFilter::default()) {
            Ok(first) => first?,
            Err(failure) => {
                self.probes.lock().fail("ray query", failure);
                return None;
            }
        };
        if let Some(id) = game(&first).filter(|&id| accept(id)) {
            return Some((id, first));
        }
        let mut hits = Vec::new();
        if let Err(failure) = self.engine.cast_ray(ray, QueryFilter::default(), &mut hits) {
            self.probes.lock().fail("ray query", failure);
            return None;
        }
        hits.into_iter()
            .find_map(|hit| game(&hit).filter(|&id| accept(id)).map(|id| (id, hit)))
    }

    pub fn segment_blocked(
        &self,
        origin: Vec3i,
        translation: Vec3i,
        blocks: impl Fn(BodyId) -> bool,
    ) -> bool {
        if translation == Vec3i::ZERO {
            return false;
        }
        self.first_ray_hit(exact(origin), exact(translation), &blocks)
            .is_some_and(|(_, hit)| hit.fraction < 1.0)
    }

    pub fn cast_ray(
        &self,
        origin: [f32; 3],
        translation: [f32; 3],
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        if translation == [0.0; 3] {
            return None;
        }
        self.first_ray_hit(origin, translation, &hits)
            .map(|(body, hit)| RayHit {
                body,
                fraction: hit.fraction,
                normal: array(hit.normal),
            })
    }

    pub fn cast_shape(
        &self,
        origin: [f32; 3],
        half_extents: Vec3i,
        translation: [f32; 3],
        accept: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        if translation == [0.0; 3] {
            return None;
        }
        let [x, y, z] = origin;
        let lift = super::capsule_lift(half_extents);
        let pose = QueryPose::new(capsule(half_extents), vector([x, y + lift, z]));
        self.cast_pose(pose, translation, QueryFilter::default(), None, accept)
    }

    /// Moving body `id`'s own capsule, trimmed and placed as the engine holds it, swept along
    /// `translation` (#1605); the body itself is never met.
    pub fn cast_body(
        &self,
        id: BodyId,
        translation: [f32; 3],
        inset: f32,
        accept: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        let body = self.bodies.get(&id).filter(|body| body.is_moving())?;
        if translation == [0.0; 3] {
            return None;
        }
        let (half_segment, radius) = body.capsule();
        let inset = inset.clamp(0.0, radius - 1.0);
        let shape = Shape::capsule(half_segment + inset, radius - inset);
        let pose = QueryPose::new(shape, lifted(body.collider_centre()));
        let filter = QueryFilter {
            exclude: Some(self.handles[&id]),
            ..QueryFilter::default()
        };
        // The body's own capsule passes the floor where its move does: over terrain that dips
        // below it a body partly under y = 0 starts inside the half-space, which would answer
        // every cast at once (a body in a crease at a basin's rim hung there uncradled).
        self.cast_pose(pose, translation, filter, self.open_floor(body), accept)
    }

    /// The first hit of `pose` swept along `translation` on a body `accept` takes, the `open`
    /// floor passed over.
    fn cast_pose(
        &self,
        pose: QueryPose,
        translation: [f32; 3],
        filter: QueryFilter,
        open: Option<EngineId>,
        accept: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        let cast = ShapeCast::new(pose, vector(translation));
        let mut hits = Vec::new();
        if let Err(failure) = self.engine.cast_shape(cast, filter, &mut hits) {
            self.probes.lock().fail("shape cast", failure);
            return None;
        }
        // Hits come ordered by fraction, then body order (game ID).
        hits.iter()
            .filter(|hit| Some(hit.body) != open)
            .find_map(|hit| {
                let id = self.games.get(&hit.body.to_bits()).copied()?;
                accept(id).then_some(RayHit {
                    body: id,
                    fraction: hit.fraction,
                    normal: array(hit.normal),
                })
            })
    }

    /// Debris (#288): free pieces keyed by their game identities `ids`.
    pub fn step_debris(
        &mut self,
        debris: &mut [DebrisBody],
        ids: &[u32],
        settle: &[bool],
        media: &[Option<PieceMedium>],
    ) -> usize {
        let options = Dynamic {
            media,
            ..Dynamic::default()
        };
        self.step_pieces(debris, Some(ids), settle, &options)
            .unwrap_or_else(|failure| self.piece_failure(failure))
    }

    /// Movable props are upright boxes stopped by units' capsules.
    pub fn step_props(
        &mut self,
        props: &mut [DebrisBody],
        exclude: &[BodyId],
        media: &[Option<PieceMedium>],
    ) -> usize {
        let settle = vec![true; props.len()];
        let options = Dynamic {
            upright: true,
            units_block: true,
            exclude,
            media,
        };
        self.step_pieces(props, None, &settle, &options)
            .unwrap_or_else(|failure| self.piece_failure(failure))
    }

    /// Rolling boulders (#299): free spheres; only slow ones stop at units.
    pub fn step_boulders(
        &mut self,
        boulders: &mut [DebrisBody],
        exclude: &[BodyId],
        units_block: bool,
        media: &[Option<PieceMedium>],
    ) -> usize {
        let settle = vec![true; boulders.len()];
        let options = Dynamic {
            upright: false,
            units_block,
            exclude,
            media,
        };
        self.step_pieces(boulders, None, &settle, &options)
            .unwrap_or_else(|failure| self.piece_failure(failure))
    }

    /// A failed piece step (#1151): none moved, and the zone reports it from its tick.
    fn piece_failure(&mut self, failure: PhysicsError) -> usize {
        self.probes.get_mut().failure.get_or_insert(failure);
        0
    }

    /// The first engine query or piece-step failure since the last call (#1151), cleared:
    /// the zone checks it once per tick and fails the tick with it.
    pub fn take_query_failure(&mut self) -> Result<(), PhysicsError> {
        self.probes.get_mut().failure.take().map_or(Ok(()), Err)
    }

    /// [`World::grounded`]'s reads since the world was built, by how each was answered.
    pub fn grounded_work(&self) -> GroundedWork {
        self.probes.lock().grounded
    }

    fn has_authored_geometry(&self) -> bool {
        self.authored > 0
    }

    /// The solver passes a moving piece takes beyond the lane's one (physics-engine #521):
    /// upright props none; tumbling debris and boulders four passes in all in an authored zone
    /// and the engine's default eight in a primitive one, where four let a panel momentarily
    /// fall below the settle thresholds while balanced on an edge (#643's primitive breakables
    /// fixture).
    fn extra_iterations(&self, upright: bool) -> u8 {
        if upright {
            0
        } else if self.has_authored_geometry() {
            AUTHORED_PASSES - 1
        } else {
            Config::default().velocity_iterations - 1
        }
    }

    /// Builds the response lane if the zone lacks it, holding its static bodies now, so the
    /// first break, shove or roll does not pay for it (#666). Zone construction and recovery
    /// call this once the static world stands.
    pub fn prepare_response_lanes(&mut self) -> Result<(), PhysicsError> {
        self.response_lane().map(|_| ())
    }

    /// Builds the engine's query tree over the fixed bodies now, which the first query builds
    /// otherwise: a ray cast that answers nothing anyone reads.
    pub fn prepare_queries(&self) {
        let ray = RayCast::new(Vector(0.0, 0.0, 0.0), Vector(0.0, -1.0, 0.0));
        let mut hits = Vec::new();
        // A refusal only means the tree is built by the first real query instead.
        let _ = self.engine.cast_ray(ray, QueryFilter::default(), &mut hits);
    }

    /// The response lane, built with every static body when missing. It runs one solver pass;
    /// pieces that need more ask for them ([`Self::extra_iterations`]).
    fn response_lane(&mut self) -> Result<&mut ResponseLane, PhysicsError> {
        if self.response.is_none() {
            let per_second = TICKS_PER_SECOND * TICKS_PER_SECOND / UNITS_PER_METRE;
            let mut engine = physics_engine::approximate::World::new(Config {
                gravity: vector(self.gravity.map(|g| g * per_second)),
                substeps: 2,
                velocity_iterations: 1,
                length_unit: UNITS_PER_METRE,
                ..Config::default()
            })
            .map_err(|failure| engine_error("response world", failure))?;
            for field in self.ground.iter().flat_map(|ground| ground.prepared.iter()) {
                engine
                    .add_prepared_heightfield(field, Material::default(), None)
                    .map_err(|failure| engine_error("response terrain", failure))?;
            }
            let mut fixed = BTreeMap::new();
            for body in self.bodies.values().filter(|body| !body.is_moving()) {
                let handle = insert_lane_body(&mut engine, body)?;
                fixed.insert(body.id, (body.clone(), handle));
            }
            self.response = Some(ResponseLane {
                engine,
                fixed,
                dirty: BTreeSet::new(),
                excluded: Vec::new(),
                resting: BTreeMap::new(),
            });
        }
        Ok(self.response.as_mut().expect("response lane initialized"))
    }

    /// One tick of debris, movable props or boulders in the response lane, with the same
    /// materials as the Rapier backend's rebuilt worlds (see [`PIECE_FRICTION`], density 600,
    /// linear damping 0.2, angular 0.8), engine sleep off and the game's settle rule. Upright
    /// props take two substeps of one solver pass.
    ///
    /// The retained part is static geometry and resting debris. Every tick transfers the moving
    /// canonical pieces in and out; neither characters nor hidden dynamic solver state cross this
    /// boundary. `ids` (debris) are the pieces' game identities, ascending with the slice: they
    /// key the pieces, and a resting keyed piece stays in the lane as a fixed body until it
    /// leaves the slice. Unkeyed pieces (props, boulders) all transfer every tick.
    fn step_pieces(
        &mut self,
        pieces: &mut [DebrisBody],
        ids: Option<&[u32]>,
        settle: &[bool],
        options: &Dynamic<'_>,
    ) -> Result<usize, PhysicsError> {
        let moving = pieces.iter().filter(|piece| !piece.resting).count();
        if moving == 0 {
            return Ok(0);
        }
        let keys: Option<Vec<u64>> = ids.map(|ids| ids.iter().map(|&id| piece_key(id)).collect());
        debug_assert!(keys.as_ref().is_none_or(|keys| {
            keys.len() == pieces.len() && keys.windows(2).all(|pair| pair[0] < pair[1])
        }));
        let extra = self.extra_iterations(options.upright);
        self.response_lane()?;
        let lane = self.response.as_mut().expect("response lane initialized");
        lane.sync(&self.bodies, options.exclude)?;
        if let Some(keys) = &keys {
            lane.retain_resting(pieces, keys)?;
        }
        let baseline = lane.engine.body_count();
        let mut transient = Vec::new();
        if options.units_block {
            for body in nearby(&self.bodies, pieces, options).filter(|body| body.is_moving()) {
                let mut fixed = engine_body(body);
                fixed.mass = 0.;
                fixed.external = false;
                transient.push(
                    lane.engine
                        .add_body(fixed)
                        .map_err(|failure| engine_error("response unit", failure))?,
                );
            }
        }
        let units = transient.len();
        let mut stepped = Vec::with_capacity(moving);
        for (index, piece) in pieces.iter().enumerate() {
            let key = keys.as_ref().map(|keys| keys[index]);
            if piece.resting && key.is_some() {
                continue;
            }
            let mut body = piece_body(piece, key, options.upright, extra);
            let terrain = self.ground.as_ref().map(|ground| &ground.terrain);
            body.layers = piece_layers(over_open_floor(terrain, piece), keys.is_some());
            let handle = lane
                .engine
                .add_body(body)
                .map_err(|failure| engine_error("response piece", failure))?;
            transient.push(handle);
            if !piece.resting
                && let Some(medium) = options.medium(index)
            {
                lane.engine
                    .set_medium(handle, Some(engine_medium(piece, medium)))
                    .map_err(|failure| engine_error("response piece medium", failure))?;
            }
            stepped.push(index);
        }
        let outcome = lane.engine.step(1. / f64::from(TICKS_PER_SECOND));
        // Removal returns ownership of the physical state and clears contacts before recovery.
        let removed = lane
            .engine
            .remove_bodies(&transient)
            .expect("response transients exist");
        for (index, body) in stepped.into_iter().zip(&removed[units..]) {
            let piece = &mut pieces[index];
            if !piece.resting {
                take_piece(piece, body, settle[index], options.medium(index).is_some());
            }
        }
        assert_eq!(
            lane.engine.body_count(),
            baseline,
            "response lane retained a transient body"
        );
        outcome.map_err(|failure| engine_error("response step", failure))?;
        Ok(moving)
    }
}

/// A moving piece's engine medium (#667, physics-engine #525): the water's density is the
/// piece's own (its mass over its volume) times `buoyancy`, the flow per second.
fn engine_medium(piece: &DebrisBody, medium: PieceMedium) -> Medium {
    let (_, mass) = piece_shape(piece);
    let [hx, hy, hz] = exact(piece.half_extents);
    let volume = match piece.shape {
        PieceShape::Cuboid => 8. * hx * hy * hz,
        PieceShape::Sphere => 4. / 3. * std::f32::consts::PI * hx * hx * hx,
    };
    Medium {
        surface_point: Vector(0., medium.surface, 0.),
        surface_normal: Vector(0., 1., 0.),
        density: medium.buoyancy * mass / volume,
        flow: vector(medium.flow.map(|v| v * TICKS_PER_SECOND)),
        linear_drag: WATER_LINEAR_DRAG,
        angular_drag: WATER_ANGULAR_DRAG,
    }
}

/// A piece's response-lane body: fixed while it rests, keyed by `key` when given, with `extra`
/// solver passes while it moves.
fn piece_body(piece: &DebrisBody, key: Option<u64>, upright: bool, extra: u8) -> Body {
    let (shape, mass) = piece_shape(piece);
    let [x, y, z, w] = piece.rotation;
    let mass = if piece.resting { 0. } else { mass };
    let mut body = match key {
        Some(key) => Body::keyed(key, shape, vector(piece.position), mass),
        None => Body::new(shape, vector(piece.position), mass),
    };
    body.orientation = Quaternion(x, y, z, w);
    body.friction = PIECE_FRICTION;
    body.restitution = PIECE_RESTITUTION;
    body.sleep_allowed = false;
    if !piece.resting {
        body.velocity = vector(piece.velocity.map(|v| v * TICKS_PER_SECOND));
        body.angular_velocity = vector(piece.spin.map(|v| v * TICKS_PER_SECOND));
        (body.linear_damping, body.angular_damping) = piece_damping(piece);
        body.rotation_locked = upright;
        body.additional_solver_iterations = extra;
    }
    body
}

/// Takes a stepped piece's state back from its engine body, settling it once it may and has
/// come to rest ([`comes_to_rest`]).
fn take_piece(piece: &mut DebrisBody, body: &Body, settles: bool, in_water: bool) {
    let Quaternion(x, y, z, w) = body.orientation;
    let norm = (x * x + y * y + z * z + w * w).sqrt();
    let before = piece.velocity;
    piece.position = array(body.position);
    piece.rotation = [x / norm, y / norm, z / norm, w / norm];
    piece.velocity = array(body.velocity).map(|v| v / TICKS_PER_SECOND);
    piece.spin = array(body.angular_velocity).map(|v| v / TICKS_PER_SECOND);
    if comes_to_rest(piece, before, settles, in_water) {
        piece.resting = true;
        piece.velocity = [0.; 3];
        piece.spin = [0.; 3];
    }
}

impl ResponseLane {
    /// Brings the lane's static bodies in step with `bodies`, visiting only the bodies changed
    /// since the last sync, and hides `exclude` from this step's pieces. A platform that only
    /// moved moves in place (`set_static_position`); anything else is replaced under its game
    /// key, so the body order stays that of a lane built afresh. An excluded body stays in the
    /// lane on no layer ([`HIDDEN`]) and takes its own layers back once a step includes it.
    fn sync(
        &mut self,
        bodies: &BTreeMap<BodyId, RigidBody>,
        exclude: &[BodyId],
    ) -> Result<(), PhysicsError> {
        let dirty = std::mem::take(&mut self.dirty);
        let mut added = Vec::new();
        for id in dirty {
            let body = bodies.get(&id).filter(|body| !body.is_moving());
            if let (Some((old, handle)), Some(body)) = (self.fixed.get_mut(&id), body) {
                if *old == *body {
                    continue;
                }
                if body.is_platform()
                    && old.kind == body.kind
                    && old.half_extents == body.half_extents
                {
                    self.engine
                        .set_static_position(*handle, vector(body.position))
                        .map_err(|failure| engine_error("response platform", failure))?;
                    *old = body.clone();
                    continue;
                }
            }
            if let Some((_, handle)) = self.fixed.remove(&id) {
                self.engine.remove_body(handle);
            }
            if let Some(body) = body {
                added.push(body);
            }
        }
        for body in added {
            let handle = insert_lane_body(&mut self.engine, body)?;
            self.fixed.insert(body.id, (body.clone(), handle));
        }
        for id in self.excluded.iter().chain(exclude) {
            if let Some((body, handle)) = self.fixed.get(id) {
                let layers = if exclude.contains(id) {
                    HIDDEN
                } else {
                    static_layers(body)
                };
                self.engine
                    .set_layers(*handle, layers)
                    .map_err(|failure| engine_error("response exclusion", failure))?;
            }
        }
        if self.excluded != exclude {
            self.excluded = exclude.to_vec();
        }
        Ok(())
    }

    /// Keeps exactly the resting keyed pieces of `pieces` as fixed bodies: a piece that settled
    /// since joins, one that left the slice (despawned) goes.
    fn retain_resting(&mut self, pieces: &[DebrisBody], keys: &[u64]) -> Result<(), PhysicsError> {
        let resting: BTreeMap<u64, &DebrisBody> = keys
            .iter()
            .zip(pieces)
            .filter(|(_, piece)| piece.resting)
            .map(|(&key, piece)| (key, piece))
            .collect();
        let gone: Vec<_> = self
            .resting
            .iter()
            .filter(|(key, (piece, _))| resting.get(key).is_none_or(|now| **now != *piece))
            .map(|(&key, &(_, handle))| (key, handle))
            .collect();
        if !gone.is_empty() {
            let handles: Vec<_> = gone.iter().map(|&(_, handle)| handle).collect();
            self.engine
                .remove_bodies(&handles)
                .map_err(|failure| engine_error("response resting removal", failure))?;
            for (key, _) in gone {
                self.resting.remove(&key);
            }
        }
        for (key, piece) in resting {
            if !self.resting.contains_key(&key) {
                let mut body = piece_body(piece, Some(key), false, 0);
                body.layers = CollisionLayers3d::new(RESTING_DEBRIS_LAYER, u32::MAX);
                let handle = self
                    .engine
                    .add_body(body)
                    .map_err(|failure| engine_error("response resting piece", failure))?;
                self.resting.insert(key, (*piece, handle));
            }
        }
        Ok(())
    }
}
