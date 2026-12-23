//! The Rapier backend (#271): the comparison oracle, compiled only with the `physics-ab`
//! diagnostic feature. Production has no Rapier fallback (#648).
//!
//! Players and creatures are kinematic position-based bodies with upright capsule colliders,
//! moved by Rapier's `KinematicCharacterController`, which resolves contact, sliding and
//! support. Rapier simulates in metres, the scale its tolerances and parry's epsilons assume.
//! Nothing of Rapier's own state is saved: recovery rebuilds this world from the bodies the
//! game restores, and every step rebuilds it from the bodies first (from a cached copy of the
//! fixed part, #547), so a restored zone continues exactly.
//!
//! The controller's contact queries go through [`super::queries`], exact closed forms for the
//! upright capsules and boxes the zone uses, ahead of parry's general GJK/EPA path.

use std::collections::BTreeMap;
use std::fmt;
#[cfg(feature = "physics-ab")]
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering},
};

use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::parry::query::{
    DefaultQueryDispatcher, QueryDispatcher, QueryDispatcherChain, ShapeCastOptions,
};
use rapier3d::prelude::{
    Capsule, ColliderBuilder, ColliderHandle, Cuboid, Group, InteractionGroups,
    InteractionTestMode, PhysicsWorld, Pose, QueryFilter, Ray as RapierRay, RigidBodyBuilder,
    RigidBodyHandle, Rotation, SharedShape, Vector,
};

use super::queries::UprightShapes;
use super::shared::{
    BOULDER_ANGULAR_DAMPING, BOULDER_DENSITY, BOULDER_LINEAR_DAMPING, Dynamic, TICKS_PER_SECOND,
    comes_to_rest, nearby, over_open_floor,
};
use super::{
    Aabb, BodyId, CONTACT_OFFSET_UNITS, DebrisBody, Kind, PhysicsError, PieceMedium, PieceShape,
    RayHit, RigidBody, StepStats, StepUp, Vec3i, WATER_ANGULAR_DRAG, WATER_LINEAR_DRAG, error,
    exact, from_subunits,
};

/// Centimetre units per metre.
const UNITS_PER_METRE: f32 = 100.0;
/// The floor half-space's collision group in dynamic-piece worlds (#667).
const FLOOR_GROUP: Group = Group::GROUP_2;
/// [`CONTACT_OFFSET_UNITS`] in metres.
const CONTACT_OFFSET: f32 = CONTACT_OFFSET_UNITS / UNITS_PER_METRE;
/// How far (in metres) below a body the controller still finds the ground: its contact
/// offset plus the fixed 5 cm its grounded test predicts. Support queries and snapping use
/// the same reach.
const SUPPORT_REACH: f32 = CONTACT_OFFSET + 0.05;
/// Ray hits this close (units) along the ray tie, broken by body ID (#57).
const TIE_UNITS: f32 = 1.0e-3;
/// A ground gap (units) below this counts as standing on it.
const GAP_TOLERANCE_UNITS: f32 = 1.0e-3;
/// A controller hit whose normal rises at least this steeply is on a level face (within a
/// quarter degree).
const LEVEL_NORMAL_Y: f32 = 1.0 - 1.0e-5;

/// A body's Rapier handles.
#[derive(Clone, Copy)]
struct Handles {
    body: Option<RigidBodyHandle>,
    collider: ColliderHandle,
}

/// The authored ground as Rapier heightfield tiles (#159, #424).
#[derive(Clone)]
struct Ground {
    id: BodyId,
    terrain: crate::Terrain,
    colliders: Vec<ColliderHandle>,
}

/// The fixed part of a step's world (#547): the fixed bodies in ID order and then the ground,
/// built from scratch whenever any of them changes. Each step starts from a copy of it.
struct Fixed {
    /// Refreshed: its broad phase holds every collider.
    world: PhysicsWorld,
    handles: BTreeMap<BodyId, Handles>,
    ground: Vec<ColliderHandle>,
}

pub(super) struct World {
    gravity: [f32; 3],
    ground: Option<Ground>,
    world: PhysicsWorld,
    /// The fixed part of the next step's world, while no fixed body and no ground changed.
    fixed: Option<Fixed>,
    queries: QueryDispatcherChain<UprightShapes, DefaultQueryDispatcher>,
    controller: KinematicCharacterController,
    bodies: BTreeMap<BodyId, RigidBody>,
    handles: BTreeMap<BodyId, Handles>,
    /// The rolling bodies (#1640), as on the Physics Engine arm.
    stepless: BTreeSet<BodyId>,
    #[cfg(feature = "physics-ab")]
    controller_collisions: AtomicU64,
}

impl fmt::Debug for World {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("World")
            .field("bodies", &self.bodies.len())
            .finish_non_exhaustive()
    }
}

impl Clone for World {
    fn clone(&self) -> Self {
        let mut world = Self::new(Vec3i::ZERO);
        world.gravity = self.gravity;
        world.controller = self.controller;
        world.stepless = self.stepless.clone();
        world.bodies = self.bodies.clone();
        world.ground = self.ground.clone();
        world.rebuild();
        #[cfg(feature = "physics-ab")]
        world.controller_collisions.store(
            self.controller_collisions.load(Ordering::Relaxed),
            Ordering::Relaxed,
        );
        world
    }
}

/// Whether `body` belongs to [`Fixed`]: neither a moving unit nor a platform (#56).
const fn in_fixed_world(body: &RigidBody) -> bool {
    !body.is_moving() && !body.is_platform()
}

fn metres(value: [f32; 3]) -> Vector {
    Vector::new(value[0], value[1], value[2]) / UNITS_PER_METRE
}

/// Where a ray or segment from `origin` meets the terrain's heightfields from: a hundredth of a
/// unit aside, as [`World::terrain_height`] probes. parry's heightfield traversal stops after the
/// first cell when a ray starts exactly on a cell corner (both next crossings round to just
/// below zero), so a shot or a line of sight from a whole-metre point over finer ground
/// (#1625, #1598) missed every fine cell beyond the first. physics-engine meets them.
fn aside(origin: [f32; 3]) -> [f32; 3] {
    [origin[0] + 0.01, origin[1], origin[2] + 0.01]
}

/// A moving body's Rapier position: its game centre raised by the contact offset, so a body
/// the controller rests on the ground (one offset above it) has its feet exactly on the
/// ground in game coordinates.
fn lifted(value: [f32; 3]) -> Vector {
    metres(value) + Vector::new(0.0, CONTACT_OFFSET, 0.0)
}

/// Where moving `body`'s trimmed capsule (#1605) or wide body's ball (#1692) sits in Rapier
/// with its centre at `position`.
fn raised(body: &RigidBody, position: [f32; 3]) -> Vector {
    let [x, y, z] = position;
    lifted([x, y + body.rise(), z])
}

/// Moving `body`'s capsule, trimmed as it is (#1605), in metres.
fn body_capsule(body: &RigidBody) -> Capsule {
    let (half_segment, radius) = body.capsule();
    Capsule::new_y(half_segment / UNITS_PER_METRE, radius / UNITS_PER_METRE)
}

fn units(value: Vector) -> [f32; 3] {
    let value = value * UNITS_PER_METRE;
    [value.x, value.y, value.z]
}

fn empty_world() -> PhysicsWorld {
    let mut world = PhysicsWorld::new();
    // Gravity and jumps are movement intent the zone integrates: nothing is dynamic.
    world.gravity = Vector::ZERO;
    world.integration_parameters.dt = 1.0 / TICKS_PER_SECOND;
    world
}

/// A unit's upright capsule inside its box (`super::capsule_dimensions`), in metres.
fn capsule(half_extents: Vec3i) -> Capsule {
    let (half_height, radius) = super::capsule_dimensions(half_extents);
    Capsule::new_y(half_height / UNITS_PER_METRE, radius / UNITS_PER_METRE)
}

fn cuboid(half_extents: Vec3i) -> Cuboid {
    Cuboid::new(metres(exact(half_extents)))
}

/// A ramp's wedge (#59) in metres around its box centre: the box's bottom rectangle and its
/// top edge at the high end, as a convex hull.
fn wedge(half_extents: Vec3i, rises: crate::RampRise) -> SharedShape {
    let [hx, hy, hz] = exact(half_extents).map(|value| value / UNITS_PER_METRE);
    let [dx, dz] = rises.direction();
    let mut points = Vec::with_capacity(6);
    for sx in [-1.0, 1.0] {
        for sz in [-1.0, 1.0] {
            points.push(Vector::new(sx * hx, -hy, sz * hz));
            // The top edge lies over the high end of the bottom.
            #[allow(clippy::cast_precision_loss)]
            let high = (dx != 0 && sx == dx as f32) || (dz != 0 && sz == dz as f32);
            if high {
                points.push(Vector::new(sx * hx, hy, sz * hz));
            }
        }
    }
    SharedShape::convex_hull(&points).expect("a ramp's box spans a solid wedge")
}

fn insert(world: &mut PhysicsWorld, body: &RigidBody) -> Handles {
    let user_data = u128::from(body.id.0);
    if body.is_moving() {
        let handle = world.bodies.insert(
            RigidBodyBuilder::kinematic_position_based()
                .translation(raised(body, body.position))
                .build(),
        );
        let collider = world.colliders.insert_with_parent(
            ColliderBuilder::new(SharedShape::new(body_capsule(body)))
                .user_data(user_data)
                .build(),
            handle,
            &mut world.bodies,
        );
        Handles {
            body: Some(handle),
            collider,
        }
    } else if let Some(mesh) = &body.mesh {
        let vertices = mesh
            .vertices
            .iter()
            .map(|v| metres(super::from_units(*v)))
            .collect();
        let shape = SharedShape::trimesh(vertices, mesh.triangles.clone())
            .expect("validated static triangle mesh");
        let collider = world.colliders.insert(
            ColliderBuilder::new(shape)
                .translation(metres(super::from_units(mesh.position)))
                .user_data(user_data)
                .build(),
        );
        Handles {
            body: None,
            collider,
        }
    } else if let Kind::Ramp(rises) = body.kind {
        let collider = world.colliders.insert(
            ColliderBuilder::new(wedge(body.half_extents, rises))
                .translation(metres(body.position))
                .user_data(user_data)
                .build(),
        );
        Handles {
            body: None,
            collider,
        }
    } else if let Kind::Rock(shape) = body.kind {
        let points: Vec<_> = shape
            .hull(body.half_extents)
            .into_iter()
            .map(|[x, y, z]| Vector::new(x, y, z) / UNITS_PER_METRE)
            .collect();
        let hull = SharedShape::convex_hull(&points)
            .unwrap_or_else(|| SharedShape::new(cuboid(body.half_extents)));
        let collider = world.colliders.insert(
            ColliderBuilder::new(hull)
                .translation(metres(body.position))
                .user_data(user_data)
                .build(),
        );
        Handles {
            body: None,
            collider,
        }
    } else if let Kind::TurnedBox { half, yaw } = body.kind {
        #[allow(clippy::cast_precision_loss)]
        let angle = f32::from(yaw) / 65_536.0 * std::f32::consts::TAU;
        let collider = world.colliders.insert(
            ColliderBuilder::new(SharedShape::new(cuboid(half)))
                .translation(metres(body.position))
                .rotation(Vector::Y * angle)
                .user_data(user_data)
                .build(),
        );
        Handles {
            body: None,
            collider,
        }
    } else if matches!(body.kind, Kind::Sphere) {
        let collider = world.colliders.insert(
            ColliderBuilder::new(SharedShape::ball(
                exact(body.half_extents)[0] / UNITS_PER_METRE,
            ))
            .translation(metres(body.position))
            .user_data(user_data)
            .build(),
        );
        Handles {
            body: None,
            collider,
        }
    } else if matches!(body.kind, Kind::Floor) {
        let collider = world.colliders.insert(
            ColliderBuilder::new(SharedShape::halfspace(Vector::Y))
                .translation(metres(body.position))
                .user_data(user_data)
                .build(),
        );
        Handles {
            body: None,
            collider,
        }
    } else {
        let collider = world.colliders.insert(
            ColliderBuilder::new(SharedShape::new(cuboid(body.half_extents)))
                .translation(metres(body.position))
                .user_data(user_data)
                .build(),
        );
        Handles {
            body: None,
            collider,
        }
    }
}

/// Heightfield tiles span at most this many grid cells along each axis (#424).
const GROUND_TILE_CELLS: usize = 106;

/// Inserts `terrain` as heightfield colliders, tiles of at most [`GROUND_TILE_CELLS`] cells a
/// side that share their edge samples, from the grid's first sample on (#424). A heightfield's
/// vertices are placed relative to its centre, so growing one grid would move every vertex by
/// rounding and every body's motion with it; tiles keep each part's numbers to itself, and a
/// grid that grows beyond its first tile leaves that tile's ground exactly as it was.
fn insert_ground(
    world: &mut PhysicsWorld,
    id: BodyId,
    terrain: &crate::Terrain,
) -> Vec<ColliderHandle> {
    let (columns, rows) = (usize::from(terrain.columns), usize::from(terrain.rows));
    let starts = |count: usize| (0..count - 1).step_by(GROUND_TILE_CELLS);
    let mut handles = Vec::new();
    for row in starts(rows) {
        for column in starts(columns) {
            let tile_rows = GROUND_TILE_CELLS.min(rows - 1 - row) + 1;
            let tile_columns = GROUND_TILE_CELLS.min(columns - 1 - column) + 1;
            #[allow(clippy::cast_precision_loss)]
            let heights: Vec<f32> = (row..row + tile_rows)
                .flat_map(|r| &terrain.heights[r * columns + column..][..tile_columns])
                .map(|&height| height as f32)
                .collect();
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let offset = |index: usize| index as i32 * terrain.step;
            let tile = Field {
                origin: [
                    terrain.origin[0] + offset(column),
                    terrain.origin[1] + offset(row),
                ],
                step: terrain.step,
                columns: tile_columns,
                rows: tile_rows,
                heights: &heights,
            };
            // A cell a fine patch refines is that patch's heightfield's (#1625).
            #[allow(clippy::cast_possible_wrap)]
            let refined = |r: usize, c: usize| {
                terrain
                    .patch_of((column + c) as i64, (row + r) as i64)
                    .is_some()
            };
            handles.push(insert_tile(world, id, &tile, terrain, &refined));
        }
    }
    for patch in &terrain.patches {
        #[allow(clippy::cast_possible_truncation)]
        let heights: Vec<f32> = terrain
            .fine_heights(patch)
            .into_iter()
            .map(|height| height as f32)
            .collect();
        let (origin, step) = terrain.fine_origin(patch);
        let field = Field {
            origin,
            step,
            columns: patch.columns(),
            rows: patch.rows(),
            heights: &heights,
        };
        handles.push(insert_tile(world, id, &field, terrain, &|_, _| false));
    }
    handles
}

/// One heightfield collider's samples: heights in units, row by row along +Z.
struct Field<'a> {
    origin: [i32; 2],
    step: i32,
    columns: usize,
    rows: usize,
    heights: &'a [f32],
}

/// Inserts one tile of `ground` (or one of its fine patches) as a heightfield collider: its rows
/// run along +Z and its columns along +X. Cells `removed` names are left out.
fn insert_tile(
    world: &mut PhysicsWorld,
    id: BodyId,
    terrain: &Field,
    ground: &crate::Terrain,
    removed: &dyn Fn(usize, usize) -> bool,
) -> ColliderHandle {
    let (columns, rows) = (terrain.columns, terrain.rows);
    // Parry's heightfield is column-major with rows along Z: entry (row, column) at row + column × rows.
    let mut data = vec![0.0; columns * rows];
    for row in 0..rows {
        for column in 0..columns {
            data[row + column * rows] = terrain.heights[row * columns + column] / UNITS_PER_METRE;
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let extent = |count: usize| (count - 1) as f32 * terrain.step as f32;
    let (width, depth) = (extent(columns), extent(rows));
    #[allow(clippy::cast_precision_loss)]
    let centre = [
        terrain.origin[0] as f32 + width / 2.0,
        0.0,
        terrain.origin[1] as f32 + depth / 2.0,
    ];
    let mut field = rapier3d::parry::shape::HeightField::new(
        rapier3d::parry::utils::Array2::new(rows, columns, data),
        Vector::new(width / UNITS_PER_METRE, 1.0, depth / UNITS_PER_METRE),
    );
    // Flat cells are left to the floor half-space, whose exact queries keep resting bodies
    // still; parry's heightfield contacts let them sink by fractions of a unit (#159). Flat cells
    // next to a basin stay: a body straddling its edge has the floor opened under it (#274).
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let cell_centre =
        |index: usize, origin: i32| origin + index as i32 * terrain.step + terrain.step / 2;
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let flat = [
                (row, column),
                (row + 1, column),
                (row, column + 1),
                (row + 1, column + 1),
            ]
            .iter()
            .all(|&(r, c)| terrain.heights[r * columns + c] == 0.0);
            let by_basin = || {
                let (x, z) = (
                    cell_centre(column, terrain.origin[0]),
                    cell_centre(row, terrain.origin[1]),
                );
                ground.low_within(x, z, terrain.step) < 0
            };
            if removed(row, column) || flat && !by_basin() {
                field.set_cell_status(
                    row,
                    column,
                    rapier3d::parry::shape::HeightFieldCellStatus::CELL_REMOVED,
                );
            }
        }
    }
    world.colliders.insert(
        ColliderBuilder::new(SharedShape::new(field))
            .translation(metres(centre))
            .user_data(u128::from(id.0))
            .build(),
    )
}

impl World {
    /// An empty world; `gravity` is in subunits per tick squared.
    #[must_use]
    pub fn new(gravity: Vec3i) -> Self {
        Self {
            gravity: from_subunits(gravity),
            ground: None,
            world: empty_world(),
            fixed: None,
            queries: UprightShapes.chain(DefaultQueryDispatcher),
            controller: KinematicCharacterController {
                up: Vector::Y,
                offset: CharacterLength::Absolute(CONTACT_OFFSET),
                slide: true,
                // Off unless the consumer opts in (`set_step_up`, #750).
                autostep: None,
                max_slope_climb_angle: std::f32::consts::FRAC_PI_4,
                min_slope_slide_angle: std::f32::consts::FRAC_PI_4,
                snap_to_ground: Some(CharacterLength::Absolute(SUPPORT_REACH)),
                normal_nudge_factor: KinematicCharacterController::default().normal_nudge_factor,
            },
            bodies: BTreeMap::new(),
            handles: BTreeMap::new(),
            stepless: BTreeSet::new(),
            #[cfg(feature = "physics-ab")]
            controller_collisions: AtomicU64::new(0),
        }
    }

    /// Diagnostic narrow-phase pairs after the latest authoritative tick. The game also
    /// uses controller sweeps, which need not create a persistent Rapier contact pair.
    #[cfg(feature = "physics-ab")]
    pub fn contact_profile(&self) -> super::RapierContactProfile {
        let mut candidates = BTreeSet::new();
        let mut active = BTreeSet::new();
        for contact in self.world.contact_pairs() {
            let body_id = |handle| {
                self.world
                    .colliders
                    .get(handle)
                    .and_then(|collider| u64::try_from(collider.user_data).ok())
                    .map(BodyId)
            };
            let (Some(a), Some(b)) = (body_id(contact.collider1), body_id(contact.collider2))
            else {
                continue;
            };
            if a == b {
                continue;
            }
            let pair = (a.min(b), a.max(b));
            candidates.insert(pair);
            if contact.has_any_active_contact() {
                active.insert(pair);
            }
        }
        let mut degrees = BTreeMap::<BodyId, usize>::new();
        let mut active_degrees = BTreeMap::<BodyId, usize>::new();
        for &(a, b) in &candidates {
            *degrees.entry(a).or_default() += 1;
            *degrees.entry(b).or_default() += 1;
        }
        for &(a, b) in &active {
            *active_degrees.entry(a).or_default() += 1;
            *active_degrees.entry(b).or_default() += 1;
        }
        super::RapierContactProfile {
            pair_candidates: candidates.len(),
            active_pairs: active.len(),
            incident_bodies: degrees.len(),
            max_body_degree: degrees.values().copied().max().unwrap_or(0),
            max_active_degree: active_degrees.values().copied().max().unwrap_or(0),
            controller_collisions: self.controller_collisions.load(Ordering::Relaxed),
        }
    }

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
        if in_fixed_world(&body) {
            self.fixed = None;
        }
        let handles = insert(&mut self.world, &body);
        self.handles.insert(body.id, handles);
        self.bodies.insert(body.id, body);
        self.refresh();
        Ok(())
    }

    /// Replaces an existing body, for example a door leaf moving to its other box.
    pub fn replace_body(&mut self, body: RigidBody) -> Result<(), PhysicsError> {
        if self.remove_body(body.id).is_none() {
            return Err(error(format!("physics body {} is missing", body.id.0)));
        }
        self.add_body(body)
    }

    /// Trims a moving body's capsule and raises its centre `rise` units (#1605): the body
    /// leaves and joins again.
    pub fn retrim(&mut self, id: BodyId, trim: super::Trim, rise: u16) -> Result<(), PhysicsError> {
        let mut body = self
            .bodies
            .get(&id)
            .cloned()
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        body.trim = trim;
        body.position[1] += f32::from(rise);
        self.replace_body(body)
    }

    pub fn remove_body(&mut self, id: BodyId) -> Option<RigidBody> {
        let body = self.bodies.remove(&id)?;
        if in_fixed_world(&body) {
            self.fixed = None;
        }
        if let Some(handles) = self.handles.remove(&id) {
            match handles.body {
                Some(handle) => {
                    self.world.remove_body(handle);
                }
                None => {
                    self.world.remove_collider(handles.collider);
                }
            }
        }
        self.refresh();
        Some(body)
    }

    #[must_use]
    pub fn body(&self, id: BodyId) -> Option<&RigidBody> {
        self.bodies.get(&id)
    }

    /// Places a moving body at `position` without resolving contact: placement by the zone
    /// (respawns, evade resets, recovery), never movement.
    pub fn set_position(&mut self, id: BodyId, position: Vec3i) -> Result<(), PhysicsError> {
        self.place(id, exact(position))
    }

    fn place(&mut self, id: BodyId, position: [f32; 3]) -> Result<(), PhysicsError> {
        let body = self
            .bodies
            .get_mut(&id)
            .filter(|body| body.is_moving())
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        if body.position == position {
            return Ok(());
        }
        body.position = position;
        let centre = raised(body, position);
        let handle = self.handles.get(&id).and_then(|handles| handles.body);
        if let Some(rapier) = handle.and_then(|handle| self.world.bodies.get_mut(handle)) {
            rapier.set_translation(centre, false);
        }
        self.refresh();
        Ok(())
    }

    /// The platform `id` (#56), mutably.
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
        platform.velocity = [0.0; 3];
        let by = [0, 1, 2].map(|axis| exact(to)[axis] - platform.position[axis]);
        self.shift_platform(id, by)
    }

    pub fn move_fixed(&mut self, id: BodyId, to: Vec3i) -> Result<(), PhysicsError> {
        let half_extents = self
            .bodies
            .get(&id)
            .filter(|body| matches!(body.kind, Kind::Fixed) && body.mesh.is_none())
            .map(|body| body.half_extents)
            .ok_or_else(|| error(format!("fixed physics body {} is missing", id.0)))?;
        self.replace_body(RigidBody::fixed(id, to, half_extents))
    }

    /// Moves platform `id`'s box by `by` (units) and its collider with it.
    fn shift_platform(&mut self, id: BodyId, by: [f32; 3]) -> Result<(), PhysicsError> {
        if by == [0.0; 3] {
            return Ok(());
        }
        let platform = self.platform_mut(id)?;
        for (axis, delta) in platform.position.iter_mut().zip(by) {
            *axis += delta;
        }
        let position = platform.position;
        if let Some(collider) = self
            .handles
            .get(&id)
            .and_then(|handles| self.world.colliders.get_mut(handles.collider))
        {
            collider.set_translation(metres(position));
        }
        self.refresh();
        Ok(())
    }

    /// Whether `body` stands on platform `platform`: its walkable top within the support
    /// reach below.
    fn stands_on(&self, body: &RigidBody, platform: BodyId) -> bool {
        let Some(collider) = self.handles.get(&platform).map(|handles| handles.collider) else {
            return false;
        };
        let predicate =
            |handle: ColliderHandle, _: &rapier3d::prelude::Collider| handle == collider;
        self.support_gap(
            body,
            body.position,
            QueryFilter::default().predicate(&predicate),
            SUPPORT_REACH,
        )
        .is_some()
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

    /// Step-up for walking moves, which also snap down as far as they climb (#1640), as the
    /// Physics Engine arm.
    #[allow(clippy::cast_precision_loss, clippy::unnecessary_wraps)]
    pub fn set_step_up(&mut self, step_up: Option<StepUp>) -> Result<(), PhysicsError> {
        let metres = |units: i32| units as f32 / UNITS_PER_METRE;
        self.controller.autostep = step_up.map(|step| CharacterAutostep {
            max_height: CharacterLength::Absolute(metres(step.max_height)),
            min_width: CharacterLength::Absolute(metres(step.min_width)),
            include_dynamic_bodies: false,
        });
        Ok(())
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

    /// The floor half-space's collider, when `body` at `position` stands over terrain that dips
    /// below it (a lake basin, #274): there only the heightfield is ground. Every grid cell
    /// under the body's footprint counts, since the triangulated heightfield may dip below zero
    /// anywhere in a cell with a sample below it; elsewhere it never dips under the floor.
    fn open_floor(&self, body: &RigidBody, position: [f32; 3]) -> Option<ColliderHandle> {
        let ground = self.ground.as_ref()?;
        #[allow(clippy::cast_possible_truncation)]
        let (x, z) = (position[0].round() as i32, position[2].round() as i32);
        let reach = body.half_extents.x.max(body.half_extents.z) + 1;
        if ground.terrain.low_within(x, z, reach) >= 0 {
            return None;
        }
        self.handles.get(&ground.id).map(|handles| handles.collider)
    }

    fn without_open_floor(
        filter: QueryFilter<'_>,
        floor: Option<ColliderHandle>,
    ) -> QueryFilter<'_> {
        match floor {
            Some(floor) => filter.exclude_collider(floor),
            None => filter,
        }
    }

    /// Rebuilds the Rapier world from the bodies. Rapier's broad phase depends on the history
    /// of insertions, removals and moves, and the controller breaks exact ties between equally
    /// near contacts by its traversal order; rebuilding first makes each step a function of
    /// zone state alone.
    ///
    /// The fixed bodies (in ID order) and then the ground are built from scratch only when one
    /// of them changed; otherwise the step starts from a copy of that fixed world (#547). The
    /// moving bodies and the platforms, which move every tick they run, then go into the copy
    /// in ID order. The world stays the same function of the bodies without re-inserting
    /// thousands of fixed colliders and the heightfield tiles every tick.
    fn rebuild(&mut self) {
        let fixed = self.fixed.get_or_insert_with(|| {
            let mut world = empty_world();
            let handles = self
                .bodies
                .values()
                .filter(|body| in_fixed_world(body))
                .map(|body| (body.id, insert(&mut world, body)))
                .collect();
            let ground = self.ground.as_ref().map_or_else(Vec::new, |ground| {
                insert_ground(&mut world, ground.id, &ground.terrain)
            });
            world.detect_collisions(&(), &());
            Fixed {
                world,
                handles,
                ground,
            }
        });
        let mut world = empty_world();
        world.bodies = fixed.world.bodies.clone();
        world.colliders = fixed.world.colliders.clone();
        world.broad_phase = fixed.world.broad_phase.clone();
        world.narrow_phase = fixed.world.narrow_phase.clone();
        world.islands = fixed.world.islands.clone();
        let mut handles = fixed.handles.clone();
        for body in self.bodies.values().filter(|body| !in_fixed_world(body)) {
            handles.insert(body.id, insert(&mut world, body));
        }
        if let Some(ground) = self.ground.as_mut() {
            ground.colliders.clone_from(&fixed.ground);
        }
        self.handles = handles;
        self.world = world;
        self.refresh();
    }

    /// Lays the authored ground as heightfield colliders identified as `id` (#159).
    pub fn set_terrain(&mut self, id: BodyId, terrain: crate::Terrain) {
        for handle in self
            .ground
            .take()
            .into_iter()
            .flat_map(|ground| ground.colliders)
        {
            self.world.remove_collider(handle);
        }
        self.fixed = None;
        let colliders = insert_ground(&mut self.world, id, &terrain);
        self.ground = Some(Ground {
            id,
            terrain,
            colliders,
        });
        self.refresh();
    }

    /// The height (units) of the authored ground straight below or above `(x, z)`, if any.
    #[must_use]
    pub fn terrain_height(&self, x: i32, z: i32) -> Option<f32> {
        let ground = self.ground.as_ref()?;
        let handles = &ground.colliders;
        let predicate =
            |collider: ColliderHandle, _: &rapier3d::prelude::Collider| handles.contains(&collider);
        let queries = self.world.broad_phase.as_query_pipeline(
            &self.queries,
            &self.world.bodies,
            &self.world.colliders,
            QueryFilter::default().predicate(&predicate),
        );
        let (top, distance) = super::terrain_probe_span(&ground.terrain, x, z);
        // A ray straight down a heightfield's grid line can slip between its cells' triangles;
        // a hundredth of a unit aside it always meets one.
        let ray = RapierRay::new(metres([x as f32 + 0.01, top, z as f32 + 0.01]), -Vector::Y);
        let (_, time_of_impact) = queries.cast_ray(&ray, distance / UNITS_PER_METRE, true)?;
        Some(top - time_of_impact * UNITS_PER_METRE)
    }

    /// Advances one tick: each moving body, in ID order, gains gravity and asks the character
    /// controller where its velocity leads. Landing on ground or meeting a ceiling ends its
    /// vertical velocity.
    ///
    /// Moving platforms (#56) carry the units standing on them that are not rising: a
    /// platform's displacement is added to each rider's move. A platform that does not rise
    /// moves before the units and a rising one after them, so neither runs into its riders.
    pub fn step(&mut self) -> Result<StepStats, PhysicsError> {
        self.rebuild();
        let platforms: Vec<_> = self
            .bodies
            .values()
            .filter(|body| body.is_platform() && body.velocity != [0.0; 3])
            .map(|body| (body.id, body.velocity))
            .collect();
        let mut carried = BTreeMap::new();
        // This diagnostic arm still asks every body that is not rising (#1869).
        let mut platform_casts = 0;
        for &(platform, displacement) in &platforms {
            for body in self.bodies.values().filter(|body| body.is_moving()) {
                if body.velocity[1] > 0.0 || carried.contains_key(&body.id) {
                    continue;
                }
                platform_casts += 1;
                if self.stands_on(body, platform) {
                    carried.insert(body.id, displacement);
                }
            }
        }
        for &(platform, displacement) in &platforms {
            if displacement[1] <= 0.0 {
                self.shift_platform(platform, displacement)?;
            }
        }
        // Asleep bodies (#814) sit the step out; the others still meet them.
        let ids: Vec<_> = self
            .bodies
            .values()
            .filter(|body| body.is_moving() && !body.asleep)
            .map(|body| body.id)
            .collect();
        let mut moved_bodies = 0;
        let mut mover_pairs = 0;
        let moving_count = ids.len();
        for id in ids {
            let body = self
                .bodies
                .get(&id)
                .ok_or_else(|| error("moving body vanished"))?;
            let mut velocity = body.velocity;
            // A body on the ground stays on it unless it jumps: gravity would only press it
            // into the ground, which the controller answers with a nudge back up. A body just
            // above the ground settles onto it.
            let mut settle = 0.0;
            // Only a walk steps up (#1640), and one walking off a nosing does not fall, as on
            // the Physics Engine arm.
            let mut walking = false;
            // Standing: neither rolling nor with tucked legs (#1605).
            let standing = body.trim.bottom == 0 && !self.stepless.contains(&body.id);
            let gap = (!body.weightless).then(|| self.ground_gap(body, body.position));
            let walks_off = match (self.controller.autostep, gap) {
                (
                    Some(CharacterAutostep {
                        max_height: CharacterLength::Absolute(height),
                        ..
                    }),
                    Some(gap),
                ) if standing && super::shared::walks_off(velocity, gap) => self
                    .ground_gap_within(body, body.position, CONTACT_OFFSET + height)
                    .is_some(),
                _ => false,
            };
            match gap {
                // A swimmer (#274) keeps the vertical velocity the zone gave it.
                None => {}
                // Off a nosing (`shared::walks_off`): no fall.
                Some(_) if walks_off => walking = true,
                Some(Some(gap)) if velocity[1] <= 0.0 => {
                    velocity[1] = 0.0;
                    walking = standing;
                    if gap > GAP_TOLERANCE_UNITS {
                        settle = -gap;
                    }
                }
                _ => {
                    for (axis, gravity) in velocity.iter_mut().zip(self.gravity) {
                        *axis += gravity;
                    }
                }
            }
            // A rider follows its platform instead of settling onto it: the platform that
            // sank before the units already opened the gap the carry closes.
            let carry = carried.get(&id).copied().unwrap_or([0.0; 3]);
            if carried.contains_key(&id) {
                settle = 0.0;
            }
            let desired = [
                velocity[0] + carry[0],
                velocity[1] + settle + carry[1],
                velocity[2] + carry[2],
            ];
            // A slow walk into a riser reaches far enough to step it (#1640).
            let desired = if walking
                && self.controller.autostep.is_some()
                && velocity[0].hypot(velocity[2]) < super::shared::STEP_REACH_UNITS
            {
                super::shared::reach_step(desired, self.riser_ahead(body))
            } else {
                desired
            };
            // A body with nowhere to go stays exactly where it is: asked to move nowhere, the
            // controller still snaps and nudges it by fractions of a unit.
            if desired == [0.0; 3] {
                self.bodies
                    .get_mut(&id)
                    .ok_or_else(|| error("moving body vanished"))?
                    .velocity = velocity;
                continue;
            }
            let desired =
                super::shared::slide_around(self.bodies.values(), body, desired, &mut mover_pairs);
            let mut from = body.position;
            let (mut moved, mut grounded, mut vertical_contact, level) =
                self.move_shape(body, from, desired, walking)?;
            // Rapier's slope handling finds no horizontal tangent on a level face (normal
            // straight up), so a settle's slight descent onto one counts as slipping and drops
            // the whole horizontal move for the tick (a knocked-back player in
            // `vale-fights-32`, #861). A level face never blocks a horizontal move: settle
            // straight onto the ground the support cast found clear, then move level from there.
            if level
                && settle != 0.0
                && (desired[0] - moved[0]).hypot(desired[2] - moved[2]) > GAP_TOLERANCE_UNITS
            {
                from[1] += settle;
                (moved, grounded, vertical_contact, _) = self.move_shape(
                    body,
                    from,
                    [desired[0], desired[1] - settle, desired[2]],
                    walking,
                )?;
            }
            let to = [from[0] + moved[0], from[1] + moved[1], from[2] + moved[2]];
            let supported = grounded && self.ground_below(body, to);
            // A fall that realized no movement at all is held where it is and ends (#1893).
            if (supported && velocity[1] <= 0.0)
                || (velocity[1] > 0.0 && vertical_contact && moved[1] < velocity[1] - 1.0e-3)
                || (velocity[1] < 0.0 && moved == [0.0; 3])
            {
                velocity[1] = 0.0;
            }
            if moved != [0.0; 3] {
                moved_bodies += 1;
            }
            // The horizontal velocity is what contact let the body realize this tick, less
            // what its platform carried.
            velocity[0] = moved[0] - carry[0];
            velocity[2] = moved[2] - carry[2];
            self.place(id, to)?;
            self.bodies
                .get_mut(&id)
                .ok_or_else(|| error("moving body vanished"))?
                .velocity = velocity;
        }
        for &(platform, displacement) in &platforms {
            if displacement[1] > 0.0 {
                self.shift_platform(platform, displacement)?;
            }
            self.platform_mut(platform)?.velocity = [0.0; 3];
        }
        Ok(StepStats {
            moving: moving_count,
            moved_bodies,
            bodies: self.bodies.len(),
            // The engine arm's count, for A/B comparison: this diagnostic arm still scans
            // every body and copies its fixed world into each step (`rebuild`).
            visited: self
                .bodies
                .values()
                .filter(|body| body.is_moving() || body.is_platform())
                .count(),
            mover_pairs,
            platform_casts,
        })
    }

    /// The translation (units) the controller applies to `body` at `from` for `desired`,
    /// whether it ends grounded or contacts a ceiling, and whether it met only level faces
    /// (at least one). Only a `walking` move steps up (#1640).
    fn move_shape(
        &self,
        body: &RigidBody,
        from: [f32; 3],
        desired: [f32; 3],
        walking: bool,
    ) -> Result<([f32; 3], bool, bool, bool), PhysicsError> {
        let controller = KinematicCharacterController {
            autostep: self.controller.autostep.filter(|_| walking),
            // A walk follows ground down as far as it steps up; nothing else snaps further, and
            // with step-up on a weightless swimmer or climber never snaps.
            snap_to_ground: match self.controller.autostep {
                Some(step) if walking => Some(step.max_height),
                Some(_) if body.weightless => None,
                _ => self.controller.snap_to_ground,
            },
            ..self.controller
        };
        let handle = self
            .handles
            .get(&body.id)
            .and_then(|handles| handles.body)
            .ok_or_else(|| error("moving body has no Rapier body"))?;
        let queries = self.world.broad_phase.as_query_pipeline(
            &self.queries,
            &self.world.bodies,
            &self.world.colliders,
            Self::without_open_floor(
                QueryFilter::default().exclude_rigid_body(handle),
                self.open_floor(body, from),
            ),
        );
        #[cfg(feature = "physics-ab")]
        let mut collisions = 0_u64;
        let mut vertical_contact = false;
        let (mut hits, mut level_hits) = (0_u32, 0_u32);
        let movement = controller.move_shape(
            self.world.integration_parameters.dt,
            &queries,
            &body_capsule(body),
            &Pose::from_translation(raised(body, from)),
            metres(desired),
            |collision| {
                // A cast against a vertical mesh face can return a slightly tilted GJK normal,
                // shaving ascent without a ceiling. Check its actual triangle; keep the
                // original response for slopes and real rounded-edge/ceiling contacts.
                let vertical_face = self
                    .world
                    .colliders
                    .get(collision.handle)
                    .and_then(|collider| collider.shape().as_trimesh().map(|mesh| (collider, mesh)))
                    .and_then(|(collider, mesh)| {
                        mesh.triangle(collision.hit.subshape1)
                            .normal()
                            .map(|normal| (collider.rotation() * normal).y == 0.0)
                    })
                    .unwrap_or(false);
                vertical_contact |= !vertical_face
                    || collision.hit.normal1.y.abs() >= self.controller.max_slope_climb_angle.cos();
                hits += 1;
                level_hits += u32::from(collision.hit.normal1.y >= LEVEL_NORMAL_Y);
                #[cfg(feature = "physics-ab")]
                {
                    collisions += 1;
                }
            },
        );
        #[cfg(feature = "physics-ab")]
        self.controller_collisions
            .fetch_add(collisions, Ordering::Relaxed);
        Ok((
            units(movement.translation),
            movement.grounded,
            vertical_contact,
            hits > 0 && level_hits == hits,
        ))
    }

    /// Whether static ground lies within the support reach below `body` placed at `position`;
    /// another unit's body is no ground.
    fn ground_below(&self, body: &RigidBody, position: [f32; 3]) -> bool {
        self.ground_gap(body, position).is_some()
    }

    /// How far (units) static ground within the support reach lies below `body` at
    /// `position`, beyond the controller's contact offset.
    fn ground_gap(&self, body: &RigidBody, position: [f32; 3]) -> Option<f32> {
        self.ground_gap_within(body, position, SUPPORT_REACH)
    }

    /// [`Self::ground_gap`] within `reach` metres.
    fn ground_gap_within(&self, body: &RigidBody, position: [f32; 3], reach: f32) -> Option<f32> {
        self.support_gap(
            body,
            position,
            Self::without_open_floor(QueryFilter::only_fixed(), self.open_floor(body, position)),
            reach,
        )
    }

    /// Whether a fixed face too steep to stand on lies just ahead of `body` along its horizontal
    /// velocity and facing it within 45° (#1640), as on the Physics Engine arm: a riser a walk
    /// heads into.
    fn riser_ahead(&self, body: &RigidBody) -> bool {
        let [x, _, z] = body.velocity;
        let length = x.hypot(z);
        if length == 0.0 {
            return false;
        }
        // The sphere at the foot of its capsule, whatever its top and bottom trim and as narrow as
        // its side trim (#1692), as on the Physics Engine arm.
        let radius = body.capsule().1;
        #[allow(clippy::cast_precision_loss)]
        let feet = body.position[1] - body.half_extents.y as f32 + radius;
        let queries = self.world.broad_phase.as_query_pipeline(
            &self.queries,
            &self.world.bodies,
            &self.world.colliders,
            Self::without_open_floor(
                QueryFilter::only_fixed(),
                self.open_floor(body, body.position),
            ),
        );
        queries
            .cast_shape(
                &Pose::from_translation(lifted([body.position[0], feet, body.position[2]])),
                Vector::new(x / length, 0.0, z / length),
                &rapier3d::prelude::Ball::new(radius / UNITS_PER_METRE),
                ShapeCastOptions {
                    target_distance: CONTACT_OFFSET,
                    stop_at_penetration: false,
                    max_time_of_impact: CONTACT_OFFSET
                        + super::shared::RISER_REACH_UNITS / UNITS_PER_METRE,
                    compute_impact_geometry_on_penetration: true,
                },
            )
            .is_some_and(|(_, hit)| {
                let normal = hit.normal1;
                let facing = -(normal.x * x + normal.z * z) / length;
                normal.dot(Vector::Y) < self.controller.max_slope_climb_angle.cos()
                    && facing > 0.0
                    && facing >= std::f32::consts::FRAC_1_SQRT_2 * normal.x.hypot(normal.z)
            })
    }

    /// [`Self::ground_gap`] against the colliders `filter` admits, within `reach` metres.
    fn support_gap(
        &self,
        body: &RigidBody,
        position: [f32; 3],
        filter: QueryFilter<'_>,
        reach: f32,
    ) -> Option<f32> {
        // Rapier reports only the first hit. A capsule leaning on a face too steep to stand on
        // (a ramp's chute end, #59) can still stand on the terrain beside it (#423), so a
        // steep hit is set aside and the cast repeated, a few times at most.
        let mut steep: Vec<ColliderHandle> = Vec::new();
        for _ in 0..4 {
            let previous = filter.predicate;
            let admit = |handle: ColliderHandle, collider: &rapier3d::prelude::Collider| {
                !steep.contains(&handle) && previous.is_none_or(|admits| admits(handle, collider))
            };
            let queries = self.world.broad_phase.as_query_pipeline(
                &self.queries,
                &self.world.bodies,
                &self.world.colliders,
                QueryFilter {
                    predicate: Some(&admit),
                    ..filter
                },
            );
            let (handle, hit) = queries.cast_shape(
                &Pose::from_translation(raised(body, position)),
                -Vector::Y,
                &body_capsule(body),
                ShapeCastOptions {
                    target_distance: CONTACT_OFFSET,
                    stop_at_penetration: false,
                    max_time_of_impact: reach,
                    compute_impact_geometry_on_penetration: true,
                },
            )?;
            if hit.normal1.dot(Vector::Y) >= self.controller.max_slope_climb_angle.cos() {
                return Some(hit.time_of_impact * UNITS_PER_METRE);
            }
            steep.push(handle);
        }
        None
    }

    /// Whether a moving body stands on static ground.
    #[must_use]
    pub fn grounded(&self, id: BodyId) -> bool {
        self.bodies
            .get(&id)
            .filter(|body| body.is_moving())
            .is_some_and(|body| self.ground_below(body, body.position))
    }

    /// Every body whose shape intersects the box, in ID order.
    ///
    /// Rapier's `intersect_shape` silently skips cuboid–heightfield pairs (parry reports them
    /// unsupported), so the terrain never shows up here. Door probes (`door::leaf_blocked`)
    /// only look for units, so that is harmless for now.
    pub fn overlap_query(&self, aabb: Aabb) -> Result<Vec<BodyId>, PhysicsError> {
        self.overlap_box(exact(aabb.center), exact(aabb.half_extents))
    }

    pub fn overlap_box(
        &self,
        centre: [f32; 3],
        half_extents: [f32; 3],
    ) -> Result<Vec<BodyId>, PhysicsError> {
        let queries = self.world.broad_phase.as_query_pipeline(
            &self.queries,
            &self.world.bodies,
            &self.world.colliders,
            QueryFilter::default(),
        );
        let shape = Cuboid::new(metres(half_extents));
        let mut hits: Vec<_> = queries
            .intersect_shape(Pose::from_translation(metres(centre)), &shape)
            .map(|(_, collider)| BodyId(u64::try_from(collider.user_data).unwrap_or(u64::MAX)))
            .collect();
        hits.sort_unstable();
        hits.dedup();
        Ok(hits)
    }

    pub fn overlap_capsule(
        &self,
        centre: [f32; 3],
        half_extents: [f32; 3],
    ) -> Result<Vec<BodyId>, PhysicsError> {
        let queries = self.world.broad_phase.as_query_pipeline(
            &self.queries,
            &self.world.bodies,
            &self.world.colliders,
            QueryFilter::default(),
        );
        // As `capsule_dimensions` and `capsule_lift`: a wide body is a ball on its feet (#1692).
        let radius = half_extents[0].max(half_extents[2]);
        let shape = Capsule::new_y(
            (half_extents[1] - radius).max(0.0) / UNITS_PER_METRE,
            radius / UNITS_PER_METRE,
        );
        let lift = (radius - half_extents[1]).max(0.0);
        let [x, y, z] = centre;
        let mut hits: Vec<_> = queries
            .intersect_shape(Pose::from_translation(metres([x, y + lift, z])), &shape)
            .map(|(_, collider)| BodyId(u64::try_from(collider.user_data).unwrap_or(u64::MAX)))
            .collect();
        hits.sort_unstable();
        hits.dedup();
        Ok(hits)
    }

    /// Whether a body accepted by `blocks` lies on the segment from `origin` along
    /// `translation` (units), strictly before its end.
    pub fn segment_blocked(
        &self,
        origin: Vec3i,
        translation: Vec3i,
        blocks: impl Fn(BodyId) -> bool,
    ) -> bool {
        if translation == Vec3i::ZERO {
            return false;
        }
        let (origin, translation) = (exact(origin), exact(translation));
        let terrain = self.terrain_colliders();
        // The terrain sees the segment a hundredth of a unit aside ([`Self::cast_ray`]).
        [false, true].into_iter().any(|on_terrain| {
            let predicate = |handle, collider: &rapier3d::prelude::Collider| {
                terrain.contains(&handle) == on_terrain
                    && blocks(BodyId(
                        u64::try_from(collider.user_data).unwrap_or(u64::MAX),
                    ))
            };
            let queries = self.world.broad_phase.as_query_pipeline(
                &self.queries,
                &self.world.bodies,
                &self.world.colliders,
                QueryFilter::default().predicate(&predicate),
            );
            let start = if on_terrain { aside(origin) } else { origin };
            queries
                .cast_ray(
                    &RapierRay::new(metres(start), metres(translation)),
                    1.0,
                    true,
                )
                .is_some_and(|(_, time_of_impact)| time_of_impact < 1.0)
        })
    }

    /// The terrain's heightfield colliders: the grid's tiles and its fine patches.
    fn terrain_colliders(&self) -> &[ColliderHandle] {
        self.ground
            .as_ref()
            .map_or(&[], |ground| ground.colliders.as_slice())
    }

    /// The first body accepted by `hits` on the segment from `origin` along `translation`
    /// (units), with the hit's fraction of the segment and its surface normal (#286). Rapier
    /// rays see every collider kind, terrain heightfield included.
    pub fn cast_ray(
        &self,
        origin: [f32; 3],
        translation: [f32; 3],
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        if translation == [0.0; 3] {
            return None;
        }
        let body = |collider: &rapier3d::prelude::Collider| {
            BodyId(u64::try_from(collider.user_data).unwrap_or(u64::MAX))
        };
        let ray = RapierRay::new(metres(origin), metres(translation));
        // The terrain's heightfields see the ray a hundredth of a unit aside ([`aside`]); every
        // other collider sees the ray itself.
        let aside = RapierRay::new(metres(aside(origin)), metres(translation));
        let terrain = self.terrain_colliders();
        // The first accepted hit below `below` (an ID), within `reach` of the ray.
        let first = |below: Option<BodyId>, reach: f32| {
            let cast = |on_terrain: bool| {
                let predicate = |handle, collider: &rapier3d::prelude::Collider| {
                    let id = body(collider);
                    terrain.contains(&handle) == on_terrain
                        && below.is_none_or(|below| id < below)
                        && hits(id)
                };
                let queries = self.world.broad_phase.as_query_pipeline(
                    &self.queries,
                    &self.world.bodies,
                    &self.world.colliders,
                    QueryFilter::default().predicate(&predicate),
                );
                queries.cast_ray_and_get_normal(if on_terrain { &aside } else { &ray }, reach, true)
            };
            let (handle, hit) = match (cast(false), cast(true)) {
                (Some(other), Some(ground)) => {
                    if ground.1.time_of_impact < other.1.time_of_impact {
                        ground
                    } else {
                        other
                    }
                }
                (other, ground) => other.or(ground)?,
            };
            Some((body(self.world.colliders.get(handle)?), hit))
        };
        // Rapier breaks equally near hits by its tree order; the game breaks them by body ID
        // (#57), like physics-engine: look for a lower ID at the same distance (within a
        // thousandth of a unit) until none.
        let length = translation
            .iter()
            .map(|axis| axis * axis)
            .sum::<f32>()
            .sqrt();
        let tie = TIE_UNITS / length;
        let (mut id, mut hit) = first(None, 1.0)?;
        while let Some((lower, tied)) = first(Some(id), hit.time_of_impact + tie) {
            (id, hit) = (lower, tied);
        }
        Some(RayHit {
            body: id,
            fraction: hit.time_of_impact,
            normal: [hit.normal.x, hit.normal.y, hit.normal.z],
        })
    }

    pub fn cast_shape(
        &self,
        origin: [f32; 3],
        half_extents: Vec3i,
        translation: [f32; 3],
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        if translation == [0.0; 3] {
            return None;
        }
        let [x, y, z] = origin;
        let lift = super::capsule_lift(half_extents);
        let pose = Pose::from_translation(metres([x, y + lift, z]));
        self.cast_capsule(&capsule(half_extents), &pose, translation, None, hits)
    }

    /// Moving body `id`'s own trimmed capsule where Rapier holds it, swept along
    /// `translation` (#1605); `hits` leaves the body itself out.
    pub fn cast_body(
        &self,
        id: BodyId,
        translation: [f32; 3],
        inset: f32,
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        let body = self.bodies.get(&id).filter(|body| body.is_moving())?;
        if translation == [0.0; 3] {
            return None;
        }
        let pose = Pose::from_translation(raised(body, body.position));
        let (half_segment, radius) = body.capsule();
        let inset = inset.clamp(0.0, radius - 1.0);
        let shape = Capsule::new_y(
            (half_segment + inset) / UNITS_PER_METRE,
            (radius - inset) / UNITS_PER_METRE,
        );
        // The body's own capsule passes the floor where its move does.
        let open = self.open_floor(body, body.position);
        self.cast_capsule(&shape, &pose, translation, open, hits)
    }

    fn cast_capsule(
        &self,
        shape: &Capsule,
        pose: &Pose,
        translation: [f32; 3],
        open: Option<ColliderHandle>,
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        let body = |collider: &rapier3d::prelude::Collider| {
            BodyId(u64::try_from(collider.user_data).unwrap_or(u64::MAX))
        };
        let velocity = metres(translation);
        // The first accepted hit below `below` (an ID), within `reach` of the sweep.
        let first = |below: Option<BodyId>, reach: f32| {
            let predicate = |_, collider: &rapier3d::prelude::Collider| {
                let id = body(collider);
                below.is_none_or(|below| id < below) && hits(id)
            };
            let queries = self.world.broad_phase.as_query_pipeline(
                &self.queries,
                &self.world.bodies,
                &self.world.colliders,
                Self::without_open_floor(QueryFilter::default().predicate(&predicate), open),
            );
            let (handle, hit) = queries.cast_shape(
                pose,
                velocity,
                shape,
                ShapeCastOptions {
                    target_distance: 0.0,
                    stop_at_penetration: true,
                    max_time_of_impact: reach,
                    compute_impact_geometry_on_penetration: true,
                },
            )?;
            Some((body(self.world.colliders.get(handle)?), hit))
        };
        // Ties within a thousandth of a unit go to the lower body ID, as for rays.
        let length = translation
            .iter()
            .map(|axis| axis * axis)
            .sum::<f32>()
            .sqrt();
        let tie = TIE_UNITS / length;
        let (mut id, mut hit) = first(None, 1.0)?;
        while let Some((lower, tied)) = first(Some(id), hit.time_of_impact + tie) {
            (id, hit) = (lower, tied);
        }
        // `normal2` is the target's outward normal at the contact, in world space.
        Some(RayHit {
            body: id,
            fraction: hit.time_of_impact,
            normal: [hit.normal2.x, hit.normal2.y, hit.normal2.z],
        })
    }

    /// Rapier keeps no response worlds: every dynamic step rebuilds its own.
    #[allow(clippy::unnecessary_wraps, clippy::unused_self)]
    pub fn prepare_response_lanes(&mut self) -> Result<(), PhysicsError> {
        Ok(())
    }

    /// Rapier builds its query pipeline with each step; nothing to prepare.
    pub fn prepare_queries(&self) {}

    /// Advances `debris` (#288) one tick: Rapier steps a world of the pieces still moving as
    /// dynamic bodies, the settled ones and the fixed geometry around them, rebuilt from the
    /// game's state in slice order like every step here. A piece that slows below the rest
    /// thresholds settles once `settle` allows it. Returns how many pieces moved.
    ///
    /// Rapier gap (#288): rebuilding each tick drops the solver's warm-start contact impulses,
    /// so a resting stack jitters; pieces settle into fixed obstacles instead of sleeping.
    pub fn step_debris(
        &self,
        debris: &mut [DebrisBody],
        _ids: &[u32],
        settle: &[bool],
        media: &[Option<PieceMedium>],
    ) -> usize {
        self.step_pieces(
            debris,
            settle,
            &Dynamic {
                media,
                ..Dynamic::default()
            },
        )
    }

    /// Movable props (#58) slide upright under gravity and impulses, stopped by the fixed world
    /// and by units.
    pub fn step_props(
        &self,
        props: &mut [DebrisBody],
        exclude: &[BodyId],
        media: &[Option<PieceMedium>],
    ) -> usize {
        let settle = vec![true; props.len()];
        self.step_pieces(
            props,
            &settle,
            &Dynamic {
                upright: true,
                units_block: true,
                exclude,
                media,
            },
        )
    }

    /// Rolling boulders (#299): free spheres, stopped by units only when slow.
    pub fn step_boulders(
        &self,
        boulders: &mut [DebrisBody],
        exclude: &[BodyId],
        units_block: bool,
        media: &[Option<PieceMedium>],
    ) -> usize {
        let settle = vec![true; boulders.len()];
        self.step_pieces(
            boulders,
            &settle,
            &Dynamic {
                upright: false,
                units_block,
                exclude,
                media,
            },
        )
    }

    fn step_pieces(
        &self,
        pieces: &mut [DebrisBody],
        settle: &[bool],
        options: &Dynamic<'_>,
    ) -> usize {
        let ground = self
            .ground
            .as_ref()
            .map(|ground| (ground.id, &ground.terrain));
        step_dynamic(self.gravity, &self.bodies, ground, pieces, settle, options)
    }

    /// Brings Rapier's broad phase (the query structure) up to date.
    fn refresh(&mut self) {
        self.world.detect_collisions(&(), &());
    }
}

/// The oracle's water (#667) on a Rapier piece of `mass` (kg) with velocity `velocity`
/// (m/s): the share of its vertical extent under the surface stands in for the submerged
/// volume share (Physics Engine clips the exact shape), the buoyancy acts at its centre, and the
/// same implicit drag toward the flow is applied once per tick before the step. Returns the
/// buoyant force (N) and the dragged linear and angular velocities.
fn oracle_medium(
    piece: &DebrisBody,
    medium: PieceMedium,
    mass: f32,
    gravity: Vector,
    velocity: Vector,
    spin: Vector,
) -> (Vector, Vector, Vector) {
    let [hx, hy, hz] = exact(piece.half_extents);
    let [x, y, z, w] = piece.rotation;
    // The rotated box's vertical half extent: the world-y row of its rotation matrix.
    let reach = match piece.shape {
        PieceShape::Sphere => hx,
        PieceShape::Cuboid => {
            (2. * (x * y + w * z)).abs() * hx
                + (1. - 2. * (x * x + z * z)).abs() * hy
                + (2. * (y * z - w * x)).abs() * hz
        }
    };
    let share = ((medium.surface - (piece.position[1] - reach)) / (2. * reach)).clamp(0., 1.);
    let buoyancy = -gravity * (medium.buoyancy * mass * share);
    let step = 1. / TICKS_PER_SECOND;
    let flow = metres(medium.flow) * TICKS_PER_SECOND;
    let velocity = flow + (velocity - flow) / (1. + step * WATER_LINEAR_DRAG * share);
    let spin = spin / (1. + step * WATER_ANGULAR_DRAG * share);
    (buoyancy, velocity, spin)
}

fn step_dynamic(
    gravity: [f32; 3],
    bodies: &BTreeMap<BodyId, RigidBody>,
    ground: Option<(BodyId, &crate::Terrain)>,
    debris: &mut [DebrisBody],
    settle: &[bool],
    options: &Dynamic<'_>,
) -> usize {
    let moving = debris.iter().filter(|piece| !piece.resting).count();
    if moving == 0 {
        return 0;
    }
    let mut world = empty_world();
    let per_second = TICKS_PER_SECOND * TICKS_PER_SECOND;
    world.gravity = metres(gravity) * per_second;
    for body in nearby(bodies, debris, options) {
        if body.is_moving() {
            // A unit stands in the props' way as a fixed capsule (#58).
            world.colliders.insert(
                ColliderBuilder::new(SharedShape::new(body_capsule(body)))
                    .translation(raised(body, body.position))
                    .build(),
            );
        } else {
            let handles = insert(&mut world, body);
            if matches!(body.kind, Kind::Floor)
                && let Some(floor) = world.colliders.get_mut(handles.collider)
            {
                // Pieces over ground that dips below the floor pass through it (#667).
                floor.set_collision_groups(InteractionGroups::new(
                    FLOOR_GROUP,
                    Group::ALL,
                    InteractionTestMode::And,
                ));
            }
        }
    }
    if let Some((id, terrain)) = ground {
        insert_ground(&mut world, id, terrain);
    }
    let pose = |piece: &DebrisBody| {
        let [x, y, z, w] = piece.rotation;
        Pose::from_parts(metres(piece.position), Rotation::from_xyzw(x, y, z, w))
    };
    let mut handles = Vec::with_capacity(debris.len());
    for (index, piece) in debris.iter().enumerate() {
        let (shape, density, damping) = match piece.shape {
            PieceShape::Cuboid => (
                SharedShape::new(cuboid(piece.half_extents)),
                600.0,
                (0.2, 0.8),
            ),
            PieceShape::Sphere => (
                SharedShape::ball(exact(piece.half_extents)[0] / UNITS_PER_METRE),
                BOULDER_DENSITY,
                (BOULDER_LINEAR_DAMPING, BOULDER_ANGULAR_DAMPING),
            ),
        };
        let filter = if over_open_floor(ground.map(|(_, terrain)| terrain), piece) {
            Group::ALL.difference(FLOOR_GROUP)
        } else {
            Group::ALL
        };
        let collider = ColliderBuilder::new(shape.clone())
            .friction(0.8)
            .restitution(0.15)
            .density(density)
            .collision_groups(InteractionGroups::new(
                Group::ALL,
                filter,
                InteractionTestMode::And,
            ));
        if piece.resting {
            world
                .colliders
                .insert(collider.position(pose(piece)).build());
            handles.push(None);
            continue;
        }
        let mut velocity = metres(piece.velocity) * TICKS_PER_SECOND;
        let mut spin = Vector::from(piece.spin) * TICKS_PER_SECOND;
        let mut buoyancy = None;
        if let Some(medium) = options.medium(index) {
            let mass = density * shape.mass_properties(1.).mass();
            let force;
            (force, velocity, spin) =
                oracle_medium(piece, medium, mass, world.gravity, velocity, spin);
            buoyancy = Some(force);
        }
        let mut builder = RigidBodyBuilder::dynamic()
            .pose(pose(piece))
            .linvel(velocity)
            .angvel(spin)
            .linear_damping(damping.0)
            .angular_damping(damping.1);
        if options.upright {
            builder = builder.lock_rotations();
        }
        let mut body = builder.build();
        if let Some(force) = buoyancy {
            body.add_force(force, true);
        }
        let handle = world.bodies.insert(body);
        world
            .colliders
            .insert_with_parent(collider.build(), handle, &mut world.bodies);
        handles.push(Some(handle));
    }
    world.step();
    for (index, ((piece, handle), &settles)) in
        debris.iter_mut().zip(handles).zip(settle).enumerate()
    {
        let Some(body) = handle.and_then(|handle| world.bodies.get(handle)) else {
            continue;
        };
        let before = piece.velocity;
        piece.position = units(body.translation());
        piece.rotation = body.rotation().normalize().to_array();
        piece.velocity = units(body.linvel() / TICKS_PER_SECOND);
        piece.spin = (body.angvel() / TICKS_PER_SECOND).to_array();
        if comes_to_rest(piece, before, settles, options.medium(index).is_some()) {
            piece.resting = true;
            piece.velocity = [0.0; 3];
            piece.spin = [0.0; 3];
        }
    }
    moving
}
