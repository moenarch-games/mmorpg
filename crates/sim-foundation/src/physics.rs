//! The zone's authoritative physical world (#271, Atlas 2.1.4 and 2.1.6).
//!
//! `mmorpg-core` decides movement intent, jumps, gravity and every gameplay outcome; this
//! module asks the physics backend where that intent physically leads. Static content
//! meshes and boxes, world limits, door leaves and NPCs are fixed; the flat ground is a floor
//! half-space and the authored hills a heightfield. Players and creatures are upright capsules
//! moved by a kinematic character controller, which resolves contact, sliding and support.
//!
//! The game speaks centimetre units in `f32`: a moving body's position and velocity (units
//! per tick) are authoritative here and go into canonical snapshots exactly; gameplay rules
//! and projections read a rounded whole-unit view ([`RigidBody::position`]). Velocities and
//! gravity cross this boundary in fixed-point subunits ([`SUBUNITS_PER_UNIT`] per unit, #379
//! PR 2), which `f32` holds exactly, so faster ticks keep fractional per-tick speeds and gravity.
//! The wire and canonical snapshots keep units.
//!
//! Physics Engine (`physics/engine.rs`) is the default in production and WASM builds. Rapier
//! (`physics/rapier.rs`) is the independent oracle behind the non-default `physics-ab`
//! diagnostic feature; production compiles only Physics Engine.

use std::fmt;

mod engine;
mod mover_grid;
#[cfg(feature = "physics-ab")]
mod queries;
#[cfg(feature = "physics-ab")]
// The independent A/B oracle keeps its own float calls (#1109).
#[allow(clippy::disallowed_methods)]
mod rapier;
mod shared;

/// Prepares `terrain` as the production backend's heightfield ahead of the first world laid on it
/// ([`World::set_terrain`]), so that world reuses it instead of preparing it then: the browser
/// does this in an idle moment before entering the world (#855). A shared, immutable cache fill
/// only; no world or result changes.
pub fn prepare_terrain(terrain: &crate::Terrain) {
    engine::prepare_terrain(terrain);
}

/// [`prepare_terrain`] a part at a time (#1919): the grid's description, the grid, then each
/// fine patch, so a page that must not block prepares it over several tasks. Returns whether
/// `terrain` is prepared; the result is the one [`prepare_terrain`] makes.
pub fn prepare_terrain_part(terrain: &crate::Terrain) -> bool {
    engine::prepare_terrain_part(terrain)
}

/// Prepares `body`'s authored geometry (a static mesh's BVH or a rock's hull) for the production
/// backend ahead of the first world admitting it (#1919), as [`prepare_terrain`] does the
/// terrain. Every world admits the shared preparation of the same geometry, which the engine
/// admits exactly as it would the geometry itself. Returns the work it took: the mesh's
/// triangles, a rock's fixed share, 0 when prepared already or without authored geometry.
///
/// # Errors
///
/// When the backend refuses the geometry, as it would on admission.
pub fn prepare_shape(body: &RigidBody) -> Result<usize, PhysicsError> {
    engine::prepare_shape(body)
}

/// How many authored shapes this process prepared so far ([`prepare_shape`] and admissions):
/// work evidence (#1919). Each distinct shape is prepared once, however many worlds admit it.
#[must_use]
pub fn shape_preparations() -> u64 {
    engine::shape_preparations()
}

/// The gap (in units) the character controller keeps between a body and what it touches:
/// well above `f32` resolution across the zone and below the half unit projections round
/// away. A moving body's backend position is its game centre raised by this offset, so a body
/// resting on the ground (one offset above it) has its feet exactly on the ground in game
/// coordinates.
const CONTACT_OFFSET_UNITS: f32 = 0.25;

/// A unit's upright capsule as `(half segment, radius)` in units: as wide as its `half_extents`
/// box and as tall. A body wider than it is tall (#1692: the spider, lurker, adder,
/// crayfish, badger and toad) is a ball as wide as its box, standing on the box's bottom and
/// reaching above its top ([`capsule_lift`]), so its feet are the box's bottom like every other
/// unit's and it is never authored into the floor (#534).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn capsule_dimensions(half_extents: Vec3i) -> (f32, f32) {
    let half_height = half_extents.y as f32;
    let radius = half_extents.x.max(half_extents.z) as f32;
    ((half_height - radius).max(0.0), radius)
}

/// How far a unit's capsule sits above its box's centre, in units: a ball wider than its box
/// is tall ([`capsule_dimensions`]) stands on the box's bottom; any other capsule is centred.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn capsule_lift(half_extents: Vec3i) -> f32 {
    (half_extents.x.max(half_extents.z) - half_extents.y).max(0) as f32
}

/// How much of a moving unit's box its capsule leaves out, in whole units (#1605): `bottom`
/// below it (legs tucked in a jump), `top` above it (a body kept low) and `side` all round (a
/// narrower body in the same box, #1692: a Druid in wolf form keeps the player's box and
/// collides as the wolf). The body's centre and box stay its full-height ones, so its feet,
/// projections and every gameplay rule read the same body; only collision meets the smaller
/// capsule, which keeps a segment and a radius.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Trim {
    pub bottom: u16,
    pub top: u16,
    pub side: u16,
}

impl Trim {
    /// The whole box.
    pub const NONE: Self = Self {
        bottom: 0,
        top: 0,
        side: 0,
    };

    /// How far the capsule's centre sits above the box's, in units.
    #[must_use]
    pub fn rise(self) -> f32 {
        (f32::from(self.bottom) - f32::from(self.top)) / 2.0
    }

    /// Whether a capsule trimmed so keeps a segment and a radius inside a box of `half_extents`.
    #[must_use]
    pub fn fits(self, half_extents: Vec3i) -> bool {
        let radius = half_extents.x.max(half_extents.z);
        let side = i32::from(self.side);
        side < radius
            && i32::from(self.bottom) + i32::from(self.top)
                <= 2 * (half_extents.y - radius + side).max(0)
    }

    /// The capsule a box of `half_extents` trimmed so meets as `(half segment, radius)` in
    /// units: [`capsule_dimensions`] shortened by the bottom and top, and narrowed by the side
    /// with its segment as much longer, so it stays as tall.
    #[must_use]
    pub fn capsule(self, half_extents: Vec3i) -> (f32, f32) {
        let (half_segment, radius) = capsule_dimensions(half_extents);
        let side = f32::from(self.side);
        let cut = (f32::from(self.bottom) + f32::from(self.top)) / 2.0;
        ((half_segment - cut + side).max(0.0), radius - side)
    }
}

/// A short vertical ray spanning the queried terrain cell (the fine one where a patch refines
/// it, #1625). Bounding it by its four samples avoids subtracting a world-height ray's nearly
/// equal distances at half-unit rounding ties.
#[allow(clippy::cast_possible_truncation)]
fn terrain_probe_span(terrain: &crate::Terrain, x: i32, z: i32) -> (f32, f32) {
    let samples = terrain.cell_corners(x, z).map(|height| height as f32);
    let top = samples.into_iter().fold(f32::NEG_INFINITY, f32::max) + 1.0;
    let bottom = samples.into_iter().fold(f32::INFINITY, f32::min) - 1.0;
    (top, top - bottom)
}

/// Automatic step-up (#750) for every moving body of a [`World`], in units: a grounded body
/// walking into a ledge at most `max_height` above its feet, with at least `min_width` of free
/// depth on top, climbs onto it instead of stopping, and walking off one at most as deep
/// follows it down (#1640). Off unless set ([`World::set_step_up`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StepUp {
    pub max_height: i32,
    pub min_width: i32,
}

/// An integer vector in units: the rounded view gameplay rules read, and static geometry.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Vec3i {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Vec3i {
    pub const ZERO: Self = Self::new(0, 0, 0);

    #[must_use]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
}

/// A whole-unit vector as exact `f32` units (canonical snapshot state).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn from_units(value: [i32; 3]) -> [f32; 3] {
    value.map(|axis| axis as f32)
}

/// Exact `f32` units rounded to whole units, as gameplay rules see them.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn to_units(value: [f32; 3]) -> [i32; 3] {
    value.map(|axis| axis.round() as i32)
}

/// The first body a ray met: its identity, the fraction of the ray travelled and the
/// surface normal there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub body: BodyId,
    pub fraction: f32,
    pub normal: [f32; 3],
}

/// A game-chosen body identity (content colliders, players, creatures and NPCs each take
/// their own range, see `entity.rs`).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BodyId(pub u64);

/// An axis-aligned query box: centre and half extents in units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Aabb {
    pub center: Vec3i,
    pub half_extents: Vec3i,
}

impl Aabb {
    #[must_use]
    pub const fn new(center: Vec3i, half_extents: Vec3i) -> Self {
        Self {
            center,
            half_extents,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhysicsError(String);

impl fmt::Display for PhysicsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for PhysicsError {}

fn error(message: impl Into<String>) -> PhysicsError {
    PhysicsError(message.into())
}

/// Whether a body is fixed geometry, a flat floor or a moving unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Fixed,
    /// An upward half-space whose surface is at the body's `y`.
    Floor,
    Moving,
    /// A fixed box the zone moves on a schedule (#56); its velocity is the displacement the
    /// next step applies.
    Platform,
    /// A fixed wedge (#59) filling the lower half of its box, its top rising toward the
    /// direction.
    Ramp(crate::RampRise),
    /// A fixed rock (#49): its authored convex proxy fitted into its box.
    Rock(crate::RockShape),
    /// A fixed box (#293) of these half extents turned by `yaw` about +Y; the body's own
    /// `half_extents` hold its world-aligned bound for broad-phase selection.
    TurnedBox {
        half: Vec3i,
        yaw: u16,
    },
    /// A fixed sphere (#299): a boulder as units meet it. Its `half_extents` hold the radius on
    /// every axis.
    Sphere,
}

/// One body: fixed geometry, or a moving unit's capsule with authoritative `f32` state.
#[derive(Clone, Debug, PartialEq)]
pub struct RigidBody {
    id: BodyId,
    kind: Kind,
    /// Centre, in units.
    position: [f32; 3],
    /// Units per tick; zero for fixed bodies.
    velocity: [f32; 3],
    half_extents: Vec3i,
    /// A weightless unit: a swimmer (#274) or a climbing or mantling player (#490). No gravity
    /// or ground settling; its vertical velocity is the zone's. Set by the zone every tick,
    /// never canonical.
    weightless: bool,
    /// An asleep unit (#814): the step leaves it where it is, though it still blocks others.
    /// Set by the zone every tick, never canonical.
    asleep: bool,
    /// How much of a moving unit's box its capsule leaves out (#1605): set by the zone from
    /// authoritative state and deterministic clearance casts, never canonical.
    trim: Trim,
    mesh: Option<std::sync::Arc<crate::StaticMesh>>,
}

/// An exact body position rounded to whole units, as [`RigidBody::position`] gives it: for a
/// position read from a canonical record instead of a live body (#1449).
#[must_use]
pub fn round_units(position: [f32; 3]) -> Vec3i {
    round(position)
}

fn round(value: [f32; 3]) -> Vec3i {
    // Positions stay within the content range, far inside `i32`.
    #[allow(clippy::cast_possible_truncation)]
    let round = |value: f32| value.round() as i32;
    Vec3i::new(round(value[0]), round(value[1]), round(value[2]))
}

#[allow(clippy::cast_precision_loss)]
const fn exact(value: Vec3i) -> [f32; 3] {
    [value.x as f32, value.y as f32, value.z as f32]
}

/// Subunits per unit: velocities (per tick) and gravity (per tick²) cross the physics boundary
/// in this fixed point (#379 PR 2), so 60 Hz half-speeds and gravity are exact. A power of two:
/// subunit values convert to `f32` units exactly. Positions stay `f32` units inside physics and
/// whole units in gameplay rules and on the wire.
pub const SUBUNITS_PER_UNIT: i32 = 256;

/// Subunits as exact `f32` units.
#[allow(clippy::cast_precision_loss)]
const fn from_subunits(value: Vec3i) -> [f32; 3] {
    let scale = SUBUNITS_PER_UNIT as f32;
    [
        value.x as f32 / scale,
        value.y as f32 / scale,
        value.z as f32 / scale,
    ]
}

/// `f32` units rounded to whole subunits.
fn to_subunits(value: [f32; 3]) -> Vec3i {
    #[allow(clippy::cast_precision_loss)]
    round(value.map(|axis| axis * SUBUNITS_PER_UNIT as f32))
}

/// The quaternion (x, y, z, w) of a turn by `yaw` about +Y, from the integer trig table.
pub fn yaw_quaternion(yaw: u16) -> [f32; 4] {
    #[allow(clippy::cast_precision_loss)]
    let (sin, cos) = {
        let (sin, cos) = crate::trig::direction(yaw / 2);
        let one = crate::trig::TRIG_ONE as f32;
        (sin as f32 / one, cos as f32 / one)
    };
    let norm = (sin * sin + cos * cos).sqrt();
    [0.0, sin / norm, 0.0, cos / norm]
}

impl RigidBody {
    /// A fixed box centred on `position`.
    #[must_use]
    pub const fn fixed(id: BodyId, position: Vec3i, half_extents: Vec3i) -> Self {
        Self {
            id,
            kind: Kind::Fixed,
            position: exact(position),
            velocity: [0.0; 3],
            half_extents,
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// A validated content mesh, retaining its conservative bounds for nearby queries.
    pub fn static_mesh(mesh: &crate::StaticMesh) -> Result<Self, PhysicsError> {
        let bounds = mesh.bounds().map_err(|e| error(e.to_string()))?;
        let mut body = Self::fixed(
            BodyId(u64::from(mesh.id)),
            round(from_units(bounds.position)),
            round(from_units(bounds.half_extents)),
        );
        // Bounds used by nearby queries must be centred on the actual bounds. The backend's
        // mesh stays relative to the authored origin instead (see insert).
        body.mesh = Some(std::sync::Arc::new(mesh.clone()));
        Ok(body)
    }

    /// A flat floor: everything below height `y` (units) is solid. Floors meet capsules
    /// through exact queries, where a large box's top face would go through parry's GJK.
    #[must_use]
    pub const fn floor(id: BodyId, y: i32) -> Self {
        Self {
            id,
            kind: Kind::Floor,
            position: exact(Vec3i::new(0, y, 0)),
            velocity: [0.0; 3],
            half_extents: Vec3i::ZERO,
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// A fixed ramp (#59): a wedge in the box centred on `position`, its top rising toward
    /// `rises`.
    #[must_use]
    pub const fn ramp(
        id: BodyId,
        position: Vec3i,
        half_extents: Vec3i,
        rises: crate::RampRise,
    ) -> Self {
        Self {
            id,
            kind: Kind::Ramp(rises),
            position: exact(position),
            velocity: [0.0; 3],
            half_extents,
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// A fixed rock (#49): `shape`'s convex proxy fitted into the box centred on `position`.
    #[must_use]
    pub const fn rock(
        id: BodyId,
        position: Vec3i,
        half_extents: Vec3i,
        shape: crate::RockShape,
    ) -> Self {
        Self {
            id,
            kind: Kind::Rock(shape),
            position: exact(position),
            velocity: [0.0; 3],
            half_extents,
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// A fixed box (#293) centred on `position` with its own `half_extents`, turned by `yaw`
    /// about +Y (0 faces +Z, a quarter turn toward +X, as facings are): the exact oriented
    /// collider of a summoned wall. Its `half_extents` field keeps the world-aligned bound.
    #[must_use]
    pub fn turned_box(id: BodyId, position: Vec3i, half_extents: Vec3i, yaw: u16) -> Self {
        let (sin, cos) = crate::trig::direction(yaw);
        let bound = |along_cos: i32, along_sin: i32| {
            let q16 = i64::from(along_cos) * i64::from(cos).abs()
                + i64::from(along_sin) * i64::from(sin).abs();
            let one = i64::from(crate::trig::TRIG_ONE);
            i32::try_from((q16 + one - 1) / one).unwrap_or(i32::MAX)
        };
        let (hx, hy, hz) = (half_extents.x, half_extents.y, half_extents.z);
        Self {
            id,
            kind: Kind::TurnedBox {
                half: half_extents,
                yaw,
            },
            position: exact(position),
            velocity: [0.0; 3],
            half_extents: Vec3i::new(bound(hx, hz), hy, bound(hz, hx)),
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// A fixed sphere (#299) of `radius` centred on `position`: a boulder where it stands.
    #[must_use]
    pub const fn sphere(id: BodyId, position: Vec3i, radius: i32) -> Self {
        Self {
            id,
            kind: Kind::Sphere,
            position: exact(position),
            velocity: [0.0; 3],
            half_extents: Vec3i::new(radius, radius, radius),
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// A moving platform's box (#56) centred on `position`, at rest.
    #[must_use]
    pub const fn platform(id: BodyId, position: Vec3i, half_extents: Vec3i) -> Self {
        Self {
            id,
            kind: Kind::Platform,
            position: exact(position),
            velocity: [0.0; 3],
            half_extents,
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// A moving unit at a whole-unit position and a velocity in subunits per tick.
    #[must_use]
    pub const fn dynamic(
        id: BodyId,
        position: Vec3i,
        velocity: Vec3i,
        half_extents: Vec3i,
    ) -> Self {
        Self::moving(id, exact(position), from_subunits(velocity), half_extents)
    }

    /// A moving unit at an exact position and velocity (recovery).
    #[must_use]
    pub const fn moving(
        id: BodyId,
        position: [f32; 3],
        velocity: [f32; 3],
        half_extents: Vec3i,
    ) -> Self {
        Self {
            id,
            kind: Kind::Moving,
            position,
            velocity,
            half_extents,
            weightless: false,
            trim: Trim::NONE,
            asleep: false,
            mesh: None,
        }
    }

    /// Whether the zone set this unit weightless for the next step (#274, #490).
    #[must_use]
    pub const fn weightless(&self) -> bool {
        self.weightless
    }

    /// Whether the zone put this unit to sleep for the next step (#814).
    #[must_use]
    pub const fn asleep(&self) -> bool {
        self.asleep
    }

    #[must_use]
    pub const fn id(&self) -> BodyId {
        self.id
    }

    /// The centre rounded to whole units, as gameplay rules and projections see it.
    #[must_use]
    pub fn position(&self) -> Vec3i {
        round(self.position)
    }

    /// The velocity in subunits per tick ([`SUBUNITS_PER_UNIT`]).
    #[must_use]
    pub fn velocity(&self) -> Vec3i {
        to_subunits(self.velocity)
    }

    /// The velocity rounded to whole units per tick, as projections and whole-unit rules see it.
    #[must_use]
    pub fn velocity_units(&self) -> Vec3i {
        round(self.velocity)
    }

    /// The authoritative centre, in units.
    #[must_use]
    pub const fn exact_position(&self) -> [f32; 3] {
        self.position
    }

    /// The authoritative velocity, in units per tick.
    #[must_use]
    pub const fn exact_velocity(&self) -> [f32; 3] {
        self.velocity
    }

    #[must_use]
    pub const fn half_extents(&self) -> Vec3i {
        self.half_extents
    }

    /// How much of its box a moving unit's capsule leaves out now (#1605).
    #[must_use]
    pub const fn trim(&self) -> Trim {
        self.trim
    }

    /// How far the capsule collision meets sits above the body's centre, in units: its
    /// trim's [`Trim::rise`], and for a ball wider than its box is tall its [`capsule_lift`].
    #[must_use]
    pub fn rise(&self) -> f32 {
        self.trim.rise() + capsule_lift(self.half_extents)
    }

    /// The centre of the capsule collision meets, in units: the body's centre raised by its
    /// [`RigidBody::rise`].
    #[must_use]
    pub fn collider_centre(&self) -> [f32; 3] {
        let [x, y, z] = self.position;
        [x, y + self.rise(), z]
    }

    /// The capsule collision meets as `(half segment, radius)` in units: [`capsule_dimensions`]
    /// of its box, shortened and narrowed by its trim (#1605, #1692).
    #[must_use]
    pub fn capsule(&self) -> (f32, f32) {
        self.trim.capsule(self.half_extents)
    }

    pub const fn is_moving(&self) -> bool {
        matches!(self.kind, Kind::Moving)
    }

    /// Whether it is a fixed sphere (#299), whose `half_extents` only bound it.
    #[must_use]
    pub const fn is_sphere(&self) -> bool {
        matches!(self.kind, Kind::Sphere)
    }

    /// Whether it is a moving platform's box (#56).
    #[must_use]
    pub const fn is_platform(&self) -> bool {
        matches!(self.kind, Kind::Platform)
    }
}

/// The shape of a dynamic piece: a box filling its `half_extents`, or a sphere (#299) whose
/// `half_extents` hold the radius on every axis. Never approximated by its bound.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PieceShape {
    #[default]
    Cuboid,
    Sphere,
}

/// A short-lived dynamic rigid body (#288): one piece of a broken prop. The backend integrates it
/// under gravity against the fixed world (content, terrain, doors, NPCs and standing props);
/// units neither push it nor feel it. Like every body here its state is the game's, so a
/// restored zone continues it exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebrisBody {
    /// Centre, in units.
    pub position: [f32; 3],
    /// Unit quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Units per tick.
    pub velocity: [f32; 3],
    /// Radians per tick.
    pub spin: [f32; 3],
    pub half_extents: Vec3i,
    pub shape: PieceShape,
    /// Settled: no longer simulated, and a fixed obstacle for pieces still moving.
    pub resting: bool,
}

impl DebrisBody {
    /// Whether the state is finite and the rotation a unit quaternion.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let finite = self
            .position
            .iter()
            .chain(&self.rotation)
            .chain(&self.velocity)
            .chain(&self.spin)
            .all(|value| value.is_finite());
        let norm: f32 = self.rotation.iter().map(|value| value * value).sum();
        finite
            && (norm - 1.0).abs() < 1.0e-3
            && [
                self.half_extents.x,
                self.half_extents.y,
                self.half_extents.z,
            ]
            .iter()
            .all(|&extent| extent > 0)
            && (self.shape == PieceShape::Cuboid
                || (self.half_extents.x == self.half_extents.y
                    && self.half_extents.y == self.half_extents.z))
    }
}

/// The water a dynamic piece is in for one step (#667): a flat surface, how buoyant the piece
/// is there and the current. The game derives it from its water content each tick and never
/// stores it, so canonical pieces stay exactly what they were.
///
/// Each substep the piece is lifted by the weight of the water its submerged part displaces
/// and dragged toward `flow` in proportion to how much of it is under the surface
/// ([`WATER_LINEAR_DRAG`], [`WATER_ANGULAR_DRAG`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieceMedium {
    /// Surface height, in units.
    pub surface: f32,
    /// The water's density over the piece's own: above one it floats with `1 / buoyancy` of
    /// its volume under the surface, below one it sinks.
    pub buoyancy: f32,
    /// The current, in units per tick.
    pub flow: [f32; 3],
}

/// How fast (per second, fully submerged) water drags a piece's velocity toward the current
/// and its spin toward rest (#667): a floating piece settles at its depth without lasting
/// bobbing and takes on the current within about a second.
pub const WATER_LINEAR_DRAG: f32 = 8.0;
pub const WATER_ANGULAR_DRAG: f32 = 3.0;

/// What one step did.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StepStats {
    /// Moving bodies (players and living creatures) the step visited.
    pub moving: usize,
    /// Moving bodies the character controller moved.
    pub moved_bodies: usize,
    /// Game bodies admitted to the world, static ones included.
    pub bodies: usize,
    /// Game bodies the step itself visited: every moving body (asleep ones are passed over) and
    /// every platform (#895). Static colliders are reached only through the backend's query tree
    /// when a move sweeps past them, so this does not grow with a zone's scenery.
    pub visited: usize,
    /// Bodies the slide-around intent examined for the moving bodies that stepped with horizontal
    /// motion (#1149, the `mover-pairs` operation in `.performance/contract.json`): each candidate
    /// neighbour counts once per mover, the mover itself included. Asleep and still bodies examine
    /// none.
    pub mover_pairs: usize,
    /// Support casts that asked whether a moving body stands on a moving platform (#1869, the
    /// `grounded-reads` operation in `.performance/contract.json`): one per body beside a
    /// platform that moves this step and not rising, none for the zone's other bodies and none
    /// while every platform rests.
    pub platform_casts: usize,
}

/// How [`World::grounded`] answered its reads since the world was built (#1148, the
/// `grounded-reads` operation in `.performance/contract.json`). Counters only: they never feed
/// back into the simulation, and the Rapier diagnostic backend counts nothing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GroundedWork {
    /// Reads of a moving body answered by its last move's or an earlier read's support test,
    /// still current for its position, open floor and the static geometry.
    pub cached: u64,
    /// Reads of a moving body answered by a fresh support cast from its pose: it was placed,
    /// added or restored since its last move, or the static geometry changed.
    pub casts: u64,
}

/// One explicitly timed world operation in the test/bench-only physics A/B seam.
#[cfg(feature = "physics-ab")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TimedCalls {
    /// Successful calls (not internal operations performed by `step`).
    pub calls: u64,
    /// Inclusive elapsed nanoseconds of those calls; diagnostic, not deterministic work.
    pub nanos: u64,
}

#[cfg(feature = "physics-ab")]
impl TimedCalls {
    fn record(&mut self, start: web_time::Instant) {
        self.calls += 1;
        self.nanos = self
            .nanos
            .saturating_add(u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
}

/// Noncanonical instrumentation of the consumer's operations, not a physics-engine cache.
#[cfg(feature = "physics-ab")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorldOperationProfile {
    pub steps: TimedCalls,
    pub removals: TimedCalls,
    pub replacements: TimedCalls,
    pub platform_moves: TimedCalls,
    /// Successful scheduled platform moves whose target differs from the current position.
    pub platform_changes: u64,
    pub platform_places: TimedCalls,
    pub position_sets: TimedCalls,
}

/// Rapier narrow-phase topology observed after a tick. The character controller uses
/// swept queries, so these pairs are not physics-engine's persistent contact cache.
#[cfg(feature = "physics-ab")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RapierContactProfile {
    /// Distinct body pairs retained by Rapier's narrow phase, including non-touching pairs.
    pub pair_candidates: usize,
    /// Those pairs with an active contact at the observation point.
    pub active_pairs: usize,
    /// Bodies incident to at least one retained pair.
    pub incident_bodies: usize,
    /// Greatest number of retained neighboring bodies for one body.
    pub max_body_degree: usize,
    /// Greatest number of active contact neighbors for one body.
    pub max_active_degree: usize,
    /// Collision callbacks delivered by Rapier's kinematic controller since world creation.
    pub controller_collisions: u64,
}

/// Which physics backend a [`World`] runs on.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum Backend {
    /// The independent diagnostic behaviour oracle.
    #[cfg(feature = "physics-ab")]
    Rapier,
    /// Physics Engine's `approximate::World`.
    Engine,
}

impl Backend {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            #[cfg(feature = "physics-ab")]
            Self::Rapier => "rapier",
            Self::Engine => "physics-engine",
        }
    }
}

#[cfg(feature = "physics-ab")]
thread_local! {
    static BACKEND_OVERRIDE: std::cell::Cell<Option<Backend>> = const { std::cell::Cell::new(None) };
}

/// Runs the A/B oracle on a chosen backend for the full construction and recovery scope.
#[cfg(feature = "physics-ab")]
pub fn using_backend<R>(backend: Backend, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<Backend>);
    impl Drop for Restore {
        fn drop(&mut self) {
            BACKEND_OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(BACKEND_OVERRIDE.with(|cell| cell.replace(Some(backend))));
    run()
}

// Rapier stays inline and Physics Engine is boxed, to keep the enum small.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
enum Worlds {
    #[cfg(feature = "physics-ab")]
    Rapier(rapier::World),
    Engine(Box<engine::World>),
}

/// The zone's physical world; production compiles only Physics Engine.
pub struct World {
    worlds: Worlds,
    /// Asleep bodies (#814) something changed since the zone last took them (#1086): a zone
    /// that skips its resting units reads them back to look at those again.
    disturbed: Vec<BodyId>,
    /// [`World::revision`].
    stamp: u64,
    /// Nanoseconds spent in this world's calls (`physics-ab` timing).
    #[cfg(feature = "physics-ab")]
    spent: std::sync::atomic::AtomicU64,
    #[cfg(feature = "physics-ab")]
    operations: WorldOperationProfile,
}

impl fmt::Debug for World {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.worlds {
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier(world) => world.fmt(formatter),
            Worlds::Engine(world) => world.fmt(formatter),
        }
    }
}

impl Clone for World {
    fn clone(&self) -> Self {
        Self {
            worlds: self.worlds.clone(),
            disturbed: self.disturbed.clone(),
            stamp: self.stamp,
            #[cfg(feature = "physics-ab")]
            spent: std::sync::atomic::AtomicU64::new(
                self.spent.load(std::sync::atomic::Ordering::Relaxed),
            ),
            #[cfg(feature = "physics-ab")]
            operations: self.operations,
        }
    }
}

/// The next unused world stamp ([`World::revision`]).
static NEXT_STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A stamp no world held before.
fn fresh_stamp() -> u64 {
    NEXT_STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Calls the same method on whichever backend `$worlds` holds; with `physics-ab`, the call's
/// wall-clock time is added to the world's [`World::spent_nanos`]. A call on `&mut` worlds
/// takes a fresh stamp first ([`World::revision`], #1877), whatever it then does: every call
/// that can move, add or remove a body is one of them.
macro_rules! dispatch {
    ($self:ident, &mut $worlds:expr, $world:ident => $call:expr) => {{
        $self.stamp = fresh_stamp();
        dispatch!(@call $self, &mut $worlds, $world => $call)
    }};
    ($self:ident, $worlds:expr, $world:ident => $call:expr) => {
        dispatch!(@call $self, $worlds, $world => $call)
    };
    (@call $self:ident, $worlds:expr, $world:ident => $call:expr) => {{
        #[cfg(feature = "physics-ab")]
        let started = web_time::Instant::now();
        let result = match $worlds {
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier($world) => $call,
            Worlds::Engine($world) => $call,
        };
        #[cfg(feature = "physics-ab")]
        $self.spent.fetch_add(
            u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX),
            std::sync::atomic::Ordering::Relaxed,
        );
        result
    }};
}

impl World {
    /// An empty world; `gravity` is in subunits per tick squared ([`SUBUNITS_PER_UNIT`]).
    #[must_use]
    pub fn new(gravity: Vec3i) -> Self {
        #[cfg(feature = "physics-ab")]
        if let Some(backend) = BACKEND_OVERRIDE.with(std::cell::Cell::get) {
            return Self::with_backend(gravity, backend);
        }
        Self::from_worlds(Worlds::Engine(Box::new(engine::World::new(gravity))))
    }

    /// An empty diagnostic world on the selected independent backend.
    #[cfg(feature = "physics-ab")]
    #[must_use]
    pub fn with_backend(gravity: Vec3i, backend: Backend) -> Self {
        let worlds = match backend {
            Backend::Rapier => Worlds::Rapier(rapier::World::new(gravity)),
            Backend::Engine => Worlds::Engine(Box::new(engine::World::new(gravity))),
        };
        Self::from_worlds(worlds)
    }

    fn from_worlds(worlds: Worlds) -> Self {
        Self {
            worlds,
            disturbed: Vec::new(),
            stamp: fresh_stamp(),
            #[cfg(feature = "physics-ab")]
            spent: std::sync::atomic::AtomicU64::new(0),
            #[cfg(feature = "physics-ab")]
            operations: WorldOperationProfile::default(),
        }
    }

    /// A stamp that every call able to change a body replaces with a fresh one from a
    /// process-wide counter, before it runs: adding, replacing, removing, placing, stepping
    /// and the per-tick settings alike. Two equal stamps therefore mean the same bodies with
    /// no such call in between, in this world or a clone of it (a clone keeps the stamp, since
    /// it holds the same bodies), so what a caller read from the bodies stands while the stamp
    /// is unchanged (#1877, the projection's kept positions). Never canonical state: it never
    /// travels and never feeds back into the simulation.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.stamp
    }

    #[must_use]
    pub const fn backend(&self) -> Backend {
        match self.worlds {
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier(_) => Backend::Rapier,
            Worlds::Engine(_) => Backend::Engine,
        }
    }

    /// Wall-clock nanoseconds spent in this world's calls since it was created: the whole
    /// physics path of the zone (steps, queries and body updates), debris and props included.
    #[cfg(feature = "physics-ab")]
    #[must_use]
    pub fn spent_nanos(&self) -> u64 {
        self.spent.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Diagnostic operation counters; callers take a before/after difference per tick.
    #[cfg(feature = "physics-ab")]
    #[must_use]
    pub const fn operation_profile(&self) -> WorldOperationProfile {
        self.operations
    }

    /// Rapier contact topology; unavailable for Engine's character-query world and its
    /// separate transient rigid response lanes.
    #[cfg(feature = "physics-ab")]
    #[must_use]
    pub fn rapier_contacts(&self) -> Option<RapierContactProfile> {
        match &self.worlds {
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier(world) => Some(world.contact_profile()),
            Worlds::Engine(_) => None,
        }
    }

    pub fn add_body(&mut self, body: RigidBody) -> Result<(), PhysicsError> {
        dispatch!(self, &mut self.worlds, world => world.add_body(body))
    }

    /// Replaces an existing body, for example a door leaf moving to its other box.
    pub fn replace_body(&mut self, body: RigidBody) -> Result<(), PhysicsError> {
        #[cfg(feature = "physics-ab")]
        let start = web_time::Instant::now();
        self.disturb(body.id, |_| true);
        let outcome = dispatch!(self, &mut self.worlds, world => world.replace_body(body));
        #[cfg(feature = "physics-ab")]
        if outcome.is_ok() {
            self.operations.replacements.record(start);
        }
        outcome
    }

    pub fn remove_body(&mut self, id: BodyId) -> Option<RigidBody> {
        #[cfg(feature = "physics-ab")]
        let start = web_time::Instant::now();
        self.disturb(id, |_| true);
        let outcome = dispatch!(self, &mut self.worlds, world => world.remove_body(id));
        #[cfg(feature = "physics-ab")]
        if outcome.is_some() {
            self.operations.removals.record(start);
        }
        outcome
    }

    #[must_use]
    pub fn body(&self, id: BodyId) -> Option<&RigidBody> {
        match &self.worlds {
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier(world) => world.body(id),
            Worlds::Engine(world) => world.body(id),
        }
    }

    /// Places a moving body at `position` without resolving contact: placement by the zone
    /// (respawns, evade resets, recovery), never movement. A placed body stands on its feet:
    /// tucked legs (#1605) come down to them, and a lowered top stays.
    pub fn set_position(&mut self, id: BodyId, position: Vec3i) -> Result<(), PhysicsError> {
        if let Some(trim) = self
            .body(id)
            .map(|body| body.trim)
            .filter(|trim| trim.bottom > 0)
        {
            self.set_trim(id, Trim { bottom: 0, ..trim })?;
        }
        #[cfg(feature = "physics-ab")]
        let start = web_time::Instant::now();
        self.disturb(id, |_| true);
        let outcome = dispatch!(self, &mut self.worlds, world => world.set_position(id, position));
        #[cfg(feature = "physics-ab")]
        if outcome.is_ok() {
            self.operations.position_sets.record(start);
        }
        outcome
    }

    /// Sets a moving body's velocity, in subunits per tick ([`SUBUNITS_PER_UNIT`]).
    pub fn set_velocity(&mut self, id: BodyId, velocity: Vec3i) -> Result<(), PhysicsError> {
        self.disturb(id, |body| body.velocity != from_subunits(velocity));
        dispatch!(self, &mut self.worlds, world => world.set_velocity(id, velocity))
    }

    /// Marks moving body `id` weightless (a swimmer #274, a climber #490) for the next step: no
    /// gravity or ground
    /// settling, its vertical velocity as set.
    pub fn set_weightless(&mut self, id: BodyId, weightless: bool) -> Result<(), PhysicsError> {
        self.disturb(id, |body| body.weightless != weightless);
        dispatch!(self, &mut self.worlds, world => world.set_weightless(id, weightless))
    }

    /// Marks moving body `id` rolling, or not, for the next step (#1640): a rolling body never
    /// steps up a ledge or follows a step down. Its capsule's trim cannot tell, for a restored
    /// world grows every capsule from low; the zone sets this every tick from its canonical
    /// roll, so a restored world steps exactly as the unbroken one.
    pub fn set_stepless(&mut self, id: BodyId, stepless: bool) {
        dispatch!(self, &mut self.worlds, world => world.set_stepless(id, stepless));
    }

    /// Puts moving body `id` to sleep for the next step (#814): it neither moves nor falls,
    /// and other bodies still meet it. Waking it lets it step again.
    pub fn set_asleep(&mut self, id: BodyId, asleep: bool) -> Result<(), PhysicsError> {
        self.disturb(id, |_| !asleep);
        dispatch!(self, &mut self.worlds, world => world.set_asleep(id, asleep))
    }

    /// Trims moving body `id`'s capsule (#1605) from the next step on: its centre, box and
    /// velocity stay, only the capsule collision meets changes. The physics world never checks
    /// the space a longer capsule takes: a caller grows one only into room it cast for
    /// ([`World::cast_body`]). Fails for a trim that leaves no segment ([`Trim::fits`]).
    pub fn set_trim(&mut self, id: BodyId, trim: Trim) -> Result<(), PhysicsError> {
        self.retrim(id, trim, 0)
    }

    /// [`World::set_trim`] with the body's centre raised `rise` whole units first: with a trim
    /// moved from its bottom to its top by as much, the capsule stays exactly where it was and
    /// only the body's feet come up to its bottom (tucked legs set down on what they met, #1605).
    pub fn retrim(&mut self, id: BodyId, trim: Trim, rise: u16) -> Result<(), PhysicsError> {
        let body = self
            .body(id)
            .filter(|body| body.is_moving())
            .ok_or_else(|| error(format!("moving physics body {} is missing", id.0)))?;
        if body.trim == trim && rise == 0 {
            return Ok(());
        }
        if !trim.fits(body.half_extents) {
            return Err(error(format!(
                "trim {trim:?} leaves body {} no capsule",
                id.0
            )));
        }
        self.disturb(id, |_| true);
        dispatch!(self, &mut self.worlds, world => world.retrim(id, trim, rise))
    }

    /// The first body accepted by `hits` that moving body `id`'s own capsule, trimmed as it is
    /// now, meets when swept along `translation` (units) from where it stands, with the fraction
    /// of the sweep and the contact normal (#1605). The body itself is never met; a body the
    /// capsule starts overlapping is met at fraction 0. `inset` (units) narrows the capsule as
    /// tall as it is, so what it already leans against beside it is not met. Where the terrain
    /// under the body dips below the floor, the floor is not met, as in the body's move. `None`
    /// for a body that is not moving.
    pub fn cast_body(
        &self,
        id: BodyId,
        translation: [f32; 3],
        inset: f32,
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        dispatch!(self, &self.worlds, world => world.cast_body(
            id,
            translation,
            inset,
            |other| other != id && hits(other),
        ))
    }

    /// Records `id` as disturbed when it is asleep and `changes` says the call changes it.
    fn disturb(&mut self, id: BodyId, changes: impl FnOnce(&RigidBody) -> bool) {
        if self
            .body(id)
            .is_some_and(|body| body.asleep && changes(body))
        {
            self.disturbed.push(id);
        }
    }

    /// Moves every asleep body (#814) that a placement, velocity, weight, wake, replacement or
    /// removal changed since the last call into `into`, in call order (#1086). Putting a body to
    /// sleep and setting an asleep body's velocity or weight to what it already is change
    /// nothing, so a zone that skips its resting units looks again at exactly those that changed.
    pub fn take_disturbed_sleepers(&mut self, into: &mut Vec<BodyId>) {
        into.append(&mut self.disturbed);
    }

    /// Lets every walking body step up small ledges from the next [`World::step`] on (#750), and
    /// follow ground as far below as it climbs (#1640), or with `None` (the default) stops it at
    /// their faces. Only a walk steps: a body standing (no [`Trim`]: not rolling, its legs
    /// untucked), not rising, not weightless and on support at the start of its move, or just
    /// off a nosing it walked over. A slow walk headed into a riser reaches far enough to step
    /// it in one move. Both rules read only the body's pose and velocity, so a restored world
    /// steps as the unbroken one. A jump, fall or roll never steps.
    pub fn set_step_up(&mut self, step_up: Option<StepUp>) -> Result<(), PhysicsError> {
        dispatch!(self, &mut self.worlds, world => world.set_step_up(step_up))
    }

    /// Moves platform `id`'s box (#56) to centre `to` during the next [`World::step`], before
    /// or after the units (so it never runs into the ones it carries), carrying every unit
    /// that stands on it and is not rising: the displacement is added to that unit's move.
    pub fn move_platform(&mut self, id: BodyId, to: Vec3i) -> Result<(), PhysicsError> {
        #[cfg(feature = "physics-ab")]
        let start = web_time::Instant::now();
        #[cfg(feature = "physics-ab")]
        let changes_position = self.body(id).is_some_and(|body| body.position != exact(to));
        let outcome = dispatch!(self, &mut self.worlds, world => world.move_platform(id, to));
        #[cfg(feature = "physics-ab")]
        if outcome.is_ok() {
            self.operations.platform_moves.record(start);
            if changes_position {
                self.operations.platform_changes += 1;
            }
        }
        outcome
    }

    /// Places platform `id`'s box at centre `to` at once, carrying nothing: building or
    /// restoring a zone.
    pub fn place_platform(&mut self, id: BodyId, to: Vec3i) -> Result<(), PhysicsError> {
        #[cfg(feature = "physics-ab")]
        let start = web_time::Instant::now();
        let outcome = dispatch!(self, &mut self.worlds, world => world.place_platform(id, to));
        #[cfg(feature = "physics-ab")]
        if outcome.is_ok() {
            self.operations.platform_places.record(start);
        }
        outcome
    }

    /// Moves fixed box `id` to centre `to` in place (an NPC on its walk), carrying nothing. It
    /// ends as [`World::replace_body`] with the box there does, but only the units within its
    /// reach lose what the engine and the ground probes keep of standing still.
    pub fn move_fixed(&mut self, id: BodyId, to: Vec3i) -> Result<(), PhysicsError> {
        dispatch!(self, &mut self.worlds, world => world.move_fixed(id, to))
    }

    /// Lays the authored ground as a heightfield identified as `id` (#159).
    pub fn set_terrain(&mut self, id: BodyId, terrain: crate::Terrain) {
        dispatch!(self, &mut self.worlds, world => world.set_terrain(id, terrain));
    }

    /// One short-lived query window of authored terrain. Its preparation never evicts
    /// the shared zone heightfield from the backend's retained terrain cache.
    pub fn set_query_terrain(&mut self, id: BodyId, terrain: crate::Terrain) {
        self.stamp = fresh_stamp();
        match &mut self.worlds {
            Worlds::Engine(world) => world.set_query_terrain(id, terrain),
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier(world) => world.set_terrain(id, terrain),
        }
    }

    /// The height (units) of the authored ground straight below or above `(x, z)`, if any.
    #[must_use]
    pub fn terrain_height(&self, x: i32, z: i32) -> Option<f32> {
        dispatch!(self, &self.worlds, world => world.terrain_height(x, z))
    }

    /// Advances one tick: each moving body, in ID order, gains gravity and asks the character
    /// controller where its velocity leads. Landing on ground or meeting a ceiling ends its
    /// vertical velocity.
    pub fn step(&mut self) -> Result<StepStats, PhysicsError> {
        #[cfg(feature = "physics-ab")]
        let start = web_time::Instant::now();
        let outcome = dispatch!(self, &mut self.worlds, world => world.step());
        #[cfg(feature = "physics-ab")]
        if outcome.is_ok() {
            self.operations.steps.record(start);
        }
        outcome
    }

    /// The first failed backend query or piece step since the last call, cleared (#1151).
    /// Queries reached through `&self` (grounded, rays, casts, terrain height) and the piece
    /// steps answer as if they met nothing when the engine refuses them; the zone takes the
    /// failure once per tick and fails the tick with it, so the host never panics on one.
    ///
    /// # Errors
    ///
    /// The first failure the backend kept.
    pub fn take_query_failure(&mut self) -> Result<(), PhysicsError> {
        match &mut self.worlds {
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier(_) => Ok(()),
            Worlds::Engine(world) => world.take_query_failure(),
        }
    }

    /// Whether a moving body stands on static ground.
    #[must_use]
    pub fn grounded(&self, id: BodyId) -> bool {
        dispatch!(self, &self.worlds, world => world.grounded(id))
    }

    /// How [`World::grounded`] answered its reads since the world was built (#1148).
    #[must_use]
    pub fn grounded_work(&self) -> GroundedWork {
        match &self.worlds {
            #[cfg(feature = "physics-ab")]
            Worlds::Rapier(_) => GroundedWork::default(),
            Worlds::Engine(world) => world.grounded_work(),
        }
    }

    /// Every body whose shape intersects the box, in ID order.
    ///
    /// Rapier's `intersect_shape` silently skips cuboid–heightfield pairs (parry reports them
    /// unsupported), so on Rapier the terrain never shows up here. Door probes
    /// (`door::leaf_blocked`) only look for units, so that is harmless for now.
    pub fn overlap_query(&self, aabb: Aabb) -> Result<Vec<BodyId>, PhysicsError> {
        dispatch!(self, &self.worlds, world => world.overlap_query(aabb))
    }

    /// Every body whose shape intersects the box centred on `centre` (units) with
    /// `half_extents`, in ID order: [`World::overlap_query`] off the whole-unit grid.
    pub fn overlap_box(
        &self,
        centre: [f32; 3],
        half_extents: [f32; 3],
    ) -> Result<Vec<BodyId>, PhysicsError> {
        dispatch!(self, &self.worlds, world => world.overlap_box(centre, half_extents))
    }

    /// Every body intersecting an upright unit capsule, in ID order. Navigation and
    /// summon placement use the actual character shape, including against authored geometry;
    /// a box wider than tall is a ball standing on its bottom ([`capsule_lift`], #1692).
    pub fn overlap_capsule(
        &self,
        centre: [f32; 3],
        half_extents: [f32; 3],
    ) -> Result<Vec<BodyId>, PhysicsError> {
        dispatch!(self, &self.worlds, world => world.overlap_capsule(centre, half_extents))
    }

    /// Whether a body accepted by `blocks` lies on the segment from `origin` along
    /// `translation` (units), strictly before its end.
    pub fn segment_blocked(
        &self,
        origin: Vec3i,
        translation: Vec3i,
        blocks: impl Fn(BodyId) -> bool,
    ) -> bool {
        dispatch!(self, &self.worlds, world => world.segment_blocked(origin, translation, &blocks))
    }

    /// The first body accepted by `hits` on the segment from `origin` along `translation`
    /// (units), with the hit's fraction of the segment and its surface normal (#286). Rays
    /// see every collider kind, terrain heightfield included.
    pub fn cast_ray(
        &self,
        origin: [f32; 3],
        translation: [f32; 3],
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        dispatch!(self, &self.worlds, world => world.cast_ray(origin, translation, &hits))
    }

    /// The first body accepted by `hits` that an upright capsule as wide and tall as
    /// `half_extents` (a box wider than tall a ball on its bottom, #1692), centred on `origin`,
    /// meets when swept along `translation` (units), with
    /// the fraction of the sweep and the contact normal (#57). A body it starts overlapping is
    /// met at fraction 0. Equally near bodies are ordered by ID.
    pub fn cast_shape(
        &self,
        origin: [f32; 3],
        half_extents: Vec3i,
        translation: [f32; 3],
        hits: impl Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        dispatch!(self, &self.worlds, world => world.cast_shape(origin, half_extents, translation, &hits))
    }

    /// Advances `debris` (#288) one tick: the backend steps a world of the pieces still moving as
    /// dynamic bodies, the settled ones and the fixed geometry around them, rebuilt from the
    /// game's state in slice order like every step here. A piece that slows below the rest
    /// thresholds settles once `settle` allows it. Returns how many pieces moved.
    ///
    /// Rapier gap (#288): rebuilding each tick drops the solver's warm-start contact impulses,
    /// so a resting stack jitters; pieces settle into fixed obstacles instead of sleeping.
    ///
    /// `ids` are the pieces' game identities, ascending with the slice. Physics Engine keys the
    /// pieces by them and keeps a resting piece as a fixed body until it leaves the slice
    /// (#666); the body order, and so the step, is the one a world rebuilt from the same
    /// canonical pieces takes.
    ///
    /// `media` holds each piece's water (#667), parallel to `debris`; empty puts none in water.
    pub fn step_debris(
        &mut self,
        debris: &mut [DebrisBody],
        ids: &[u32],
        settle: &[bool],
        media: &[Option<PieceMedium>],
    ) -> usize {
        dispatch!(self, &mut self.worlds, world => world.step_debris(debris, ids, settle, media))
    }

    /// Builds the backend's retained dynamic-response worlds from the static bodies now in
    /// place (#666): zone construction and recovery call it once the static world stands, so a
    /// zone's first break, shove or roll does not build them. A no-op where nothing is retained.
    ///
    /// # Errors
    ///
    /// When the backend refuses a static body.
    pub fn prepare_response_lanes(&mut self) -> Result<(), PhysicsError> {
        dispatch!(self, &mut self.worlds, world => world.prepare_response_lanes())
    }

    /// Builds the backend's query structures over the bodies now in place, as the first query
    /// would (#1919): a zone built in steps takes this as a step of its own rather than in its
    /// first spawn. Answers nothing and changes no answer.
    pub fn prepare_queries(&self) {
        dispatch!(self, &self.worlds, world => world.prepare_queries());
    }

    /// Advances movable props (#58) one tick: like debris, but upright (they slide, never
    /// turn), stopped by units, and leaving out the props' own fixed boxes `exclude`.
    pub fn step_props(
        &mut self,
        props: &mut [DebrisBody],
        exclude: &[BodyId],
        media: &[Option<PieceMedium>],
    ) -> usize {
        dispatch!(self, &mut self.worlds, world => world.step_props(props, exclude, media))
    }

    /// Advances rolling boulders (#299) one tick: free spheres under gravity against the fixed
    /// world, leaving out their own fixed spheres `exclude`. `units_block` makes units' capsules
    /// stop them (a slow boulder); a fast one rolls through and the zone resolves the impact.
    pub fn step_boulders(
        &mut self,
        boulders: &mut [DebrisBody],
        exclude: &[BodyId],
        units_block: bool,
        media: &[Option<PieceMedium>],
    ) -> usize {
        dispatch!(self, &mut self.worlds, world => world.step_boulders(boulders, exclude, units_block, media))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Authored geometry is prepared once per process (#1919): the same mesh anywhere else, or a
    /// rock of the same shape and size, is prepared already, and a world admits it as before.
    #[test]
    fn authored_shapes_are_prepared_once_and_shared() {
        let mesh = crate::StaticMesh {
            id: 9_101,
            position: [0, 0, 0],
            vertices: vec![[0, 0, 0], [413, 0, 0], [0, 0, 397], [0, 311, 0]],
            triangles: vec![[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]],
        };
        let body = RigidBody::static_mesh(&mesh).unwrap();
        assert_eq!(prepare_shape(&body).unwrap(), 4);
        assert_eq!(prepare_shape(&body).unwrap(), 0);
        let elsewhere = crate::StaticMesh {
            id: 9_102,
            position: [1_000, 0, 0],
            ..mesh.clone()
        };
        assert_eq!(
            prepare_shape(&RigidBody::static_mesh(&elsewhere).unwrap()).unwrap(),
            0
        );
        let shape = crate::RockShape {
            proxy: 2,
            quarters: 3,
        };
        let rock = |at: i32| {
            RigidBody::rock(
                BodyId(9_103),
                Vec3i::new(at, 50, 0),
                Vec3i::new(71, 53, 47),
                shape,
            )
        };
        assert!(prepare_shape(&rock(0)).unwrap() > 0);
        assert_eq!(prepare_shape(&rock(500)).unwrap(), 0);
        let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT, 0));
        world.add_body(body).unwrap();
        world.add_body(rock(500)).unwrap();
        world.prepare_response_lanes().unwrap();
        let hit = world.cast_ray([100.0, 500.0, 100.0], [0.0, -1_000.0, 0.0], |_| true);
        assert_eq!(hit.map(|hit| hit.body), Some(BodyId(9_101)));
    }

    #[test]
    fn a_refused_query_answers_nothing_and_is_kept_until_taken() {
        let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT, 0));
        world.take_query_failure().unwrap();
        // The engine refuses a non-finite ray (#1151): no hit, no panic, and the failure is
        // kept for the zone's tick.
        assert_eq!(
            world.cast_ray([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], |_| true),
            None
        );
        let failure = world.take_query_failure().unwrap_err();
        assert!(failure.to_string().contains("ray query"), "{failure}");
        world.take_query_failure().unwrap();
    }

    /// A body wider than it is tall (#1692, a spider's box 92 cm across and 46 cm tall) collides
    /// as a ball as wide as it, standing on the box's bottom and reaching above its top.
    #[test]
    fn a_wide_body_is_a_ball_on_its_feet() {
        let half = Vec3i::new(46, 23, 46);
        assert_eq!(capsule_dimensions(half), (0.0, 46.0));
        assert_eq!(capsule_lift(half), 23.0);
        let mut world = World::new(Vec3i::new(0, -64, 0));
        world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
        let id = BodyId(40);
        world
            .add_body(RigidBody::dynamic(
                id,
                Vec3i::new(0, 23, 0),
                Vec3i::ZERO,
                half,
            ))
            .unwrap();
        for _ in 0..30 {
            world.step().unwrap();
        }
        let body = world.body(id).unwrap();
        let [_, y, _] = body.exact_position();
        assert!((y - 23.0).abs() < 1.0, "the box stands on the floor: {y}");
        assert_eq!(body.collider_centre()[1], y + 23.0);
        let top = |x: f32| {
            world
                .cast_ray([x, 300.0, 0.0], [0.0, -300.0, 0.0], |other| other == id)
                .map(|hit| 300.0 - hit.fraction * 300.0)
        };
        let crown = top(0.0).unwrap();
        assert!(
            (crown - (y + 69.0)).abs() < 1.0,
            "its crown 92 cm up: {crown}"
        );
        assert!(
            top(40.0).is_some(),
            "as wide as the body, past half its height"
        );
        assert_eq!(top(50.0), None);
    }

    #[test]
    fn a_turned_box_collides_as_the_oriented_box_not_its_bound() {
        let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT, 0));
        let id = BodyId(40);
        // 45°: a 4 m wall through the origin, its bound roughly a square ±1.55 m.
        world
            .add_body(RigidBody::turned_box(
                id,
                Vec3i::ZERO,
                Vec3i::new(200, 100, 20),
                8_192,
            ))
            .unwrap();
        let ray = |x: f32, z: f32| {
            world
                .cast_ray([x, -200.0, z], [0.0, 400.0, 0.0], |_| true)
                .map(|hit| hit.body)
        };
        assert_eq!(ray(0.0, 0.0), Some(id), "through the middle of the wall");
        assert_eq!(ray(141.0, -141.0), Some(id), "along the wall, near one end");
        assert_eq!(ray(140.0, 140.0), None, "the bound's corner is empty");
        assert_eq!(ray(-140.0, -140.0), None, "the bound's other corner too");
    }

    #[cfg(feature = "physics-ab")]
    #[test]
    fn ab_diagnostics_count_successful_consumer_mutations() {
        for backend in [Backend::Rapier, Backend::Engine] {
            let mut world = World::with_backend(Vec3i::new(0, -SUBUNITS_PER_UNIT, 0), backend);
            world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
            let fixed = BodyId(2);
            world
                .add_body(RigidBody::fixed(
                    fixed,
                    Vec3i::new(200, 100, 0),
                    Vec3i::new(20, 100, 20),
                ))
                .unwrap();
            world
                .replace_body(RigidBody::fixed(
                    fixed,
                    Vec3i::new(300, 100, 0),
                    Vec3i::new(20, 100, 20),
                ))
                .unwrap();
            assert!(world.remove_body(fixed).is_some());
            assert!(world.remove_body(fixed).is_none());
            let platform = BodyId(3);
            world
                .add_body(RigidBody::platform(
                    platform,
                    Vec3i::new(0, -100, 0),
                    Vec3i::new(100, 20, 100),
                ))
                .unwrap();
            world
                .move_platform(platform, Vec3i::new(0, -80, 0))
                .unwrap();
            world
                .place_platform(platform, Vec3i::new(0, -80, 0))
                .unwrap();
            let unit = BodyId(4);
            world
                .add_body(RigidBody::dynamic(
                    unit,
                    Vec3i::new(0, 100, 0),
                    Vec3i::ZERO,
                    Vec3i::new(30, 90, 30),
                ))
                .unwrap();
            world.set_position(unit, Vec3i::new(50, 100, 0)).unwrap();
            world.step().unwrap();
            let profile = world.operation_profile();
            assert_eq!(profile.steps.calls, 1);
            assert_eq!(profile.removals.calls, 1);
            assert_eq!(profile.replacements.calls, 1);
            assert_eq!(profile.platform_moves.calls, 1);
            assert_eq!(profile.platform_changes, 1);
            assert_eq!(profile.platform_places.calls, 1);
            assert_eq!(profile.position_sets.calls, 1);
            assert_eq!(
                world.rapier_contacts().is_some(),
                backend == Backend::Rapier
            );
        }
    }

    /// Whole units per tick (squared) as the subunits velocities and gravity take.
    const S: i32 = SUBUNITS_PER_UNIT;

    const BODY: Vec3i = Vec3i::new(30, 90, 30);

    /// Runs the default engine, and both explicit backends with A/B diagnostics enabled.
    fn on_each_backend(test: fn()) {
        #[cfg(not(feature = "physics-ab"))]
        test();
        #[cfg(feature = "physics-ab")]
        {
            using_backend(Backend::Rapier, test);
            using_backend(Backend::Engine, test);
        }
    }

    fn world() -> World {
        let mut world = World::new(Vec3i::new(0, -S, 0));
        world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
        world
    }

    /// An NPC's box walking up to a unit and through it leaves everyone as replacing it does.
    #[test]
    fn a_fixed_box_moved_in_place_acts_as_a_replaced_one() {
        on_each_backend(|| {
            let (walker, near, far) = (BodyId(2), BodyId(10), BodyId(11));
            let mut moved = world();
            moved
                .add_body(RigidBody::fixed(walker, Vec3i::new(-400, 90, 5), BODY))
                .unwrap();
            for (unit, x) in [(near, 0), (far, 2_000)] {
                moved
                    .add_body(RigidBody::dynamic(
                        unit,
                        Vec3i::new(x, 90, 0),
                        Vec3i::ZERO,
                        BODY,
                    ))
                    .unwrap();
            }
            moved.step().unwrap();
            let mut replaced = moved.clone();
            for x in -400..100 {
                let to = Vec3i::new(x, 90, 5);
                moved.move_fixed(walker, to).unwrap();
                replaced
                    .replace_body(RigidBody::fixed(walker, to, BODY))
                    .unwrap();
                for step in [false, true] {
                    if step {
                        moved.step().unwrap();
                        replaced.step().unwrap();
                    }
                    for unit in [near, far] {
                        let seen = |world: &World| {
                            let at = world.body(unit).unwrap().exact_position();
                            (at, world.grounded(unit))
                        };
                        assert_eq!(seen(&moved), seen(&replaced), "{unit:?} at {x}");
                    }
                }
            }
            if moved.backend() == Backend::Engine {
                // The box pushed the unit it walked into.
                assert_ne!(moved.body(near).unwrap().position(), Vec3i::new(0, 90, 0));
            }
        });
    }

    #[test]
    fn static_colliders_stay_out_of_the_step() {
        on_each_backend(static_colliders_stay_out_of_the_step_on);
    }

    /// Scenery costs a step nothing until a move sweeps past it (#895): the step visits only
    /// the moving bodies and platforms, however many fixed boxes stand around them.
    fn static_colliders_stay_out_of_the_step_on() {
        let run = |scenery: u16| {
            let mut world = world();
            lift(&mut world);
            for unit in 0..3 {
                world
                    .add_body(RigidBody::dynamic(
                        BodyId(10 + unit),
                        Vec3i::new(400 * i32::try_from(unit).unwrap(), 90, 400),
                        Vec3i::new(S, 0, 0),
                        BODY,
                    ))
                    .unwrap();
            }
            for prop in 0..scenery {
                world
                    .add_body(RigidBody::fixed(
                        BodyId(100 + u64::from(prop)),
                        Vec3i::new(
                            5_000 + 300 * i32::from(prop % 20),
                            50,
                            300 * i32::from(prop / 20),
                        ),
                        Vec3i::new(50, 50, 50),
                    ))
                    .unwrap();
            }
            let stats: Vec<_> = (0..10).map(|_| world.step().unwrap()).collect();
            let positions: Vec<_> = (10..13)
                .map(|unit| world.body(BodyId(unit)).unwrap().exact_position())
                .collect();
            (stats, positions)
        };
        let (bare, bare_positions) = run(0);
        let (dressed, dressed_positions) = run(200);
        assert_eq!(bare_positions, dressed_positions);
        for (bare, dressed) in bare.iter().zip(&dressed) {
            assert_eq!(bare.visited, 4, "three units and the lift");
            assert_eq!(dressed.visited, bare.visited);
            assert_eq!(dressed.bodies, bare.bodies + 200);
        }
    }

    #[test]
    fn a_unit_falls_lands_and_walks_into_a_wall() {
        on_each_backend(a_unit_falls_lands_and_walks_into_a_wall_on);
    }

    #[test]
    fn a_unit_falls_through_the_open_floor_into_a_basin() {
        on_each_backend(a_unit_falls_through_the_open_floor_into_a_basin_on);
    }

    #[test]
    fn a_fall_held_by_another_unit_gathers_no_speed() {
        on_each_backend(a_fall_held_by_another_unit_gathers_no_speed_on);
    }

    /// A unit that comes down on another unit's head and is held there stands on no ground, so
    /// it stays airborne; its fall moves nowhere and ends each tick (#1893). It gathered speed
    /// on the spot without limit before.
    fn a_fall_held_by_another_unit_gathers_no_speed_on() {
        let mut world = world();
        let (below, above) = (BodyId(10), BodyId(11));
        for (unit, y) in [(below, 90), (above, 300)] {
            world
                .add_body(RigidBody::dynamic(
                    unit,
                    Vec3i::new(0, y, 0),
                    Vec3i::ZERO,
                    BODY,
                ))
                .unwrap();
        }
        for _ in 0..300 {
            world.step().unwrap();
        }
        let held = world.body(above).unwrap().clone();
        assert!(
            held.exact_position()[1] > 260.0 && !world.grounded(above),
            "held on the other unit's head: {:?}",
            held.exact_position()
        );
        let gravity = S as f32 / SUBUNITS_PER_UNIT as f32;
        assert!(
            held.exact_velocity()[1] >= -gravity,
            "falls at {:?}",
            held.exact_velocity()
        );
    }

    /// Over terrain that dips below the floor (a lake basin, #274) both backends open the floor
    /// half-space (physics-engine through `CharacterMove::exclude`, #537): the unit lands on
    /// the basin's bottom, grounded.
    fn a_unit_falls_through_the_open_floor_into_a_basin_on() {
        let mut world = world();
        let mut heights = vec![0; 25];
        heights[12] = -200;
        world.set_terrain(
            BodyId(1),
            crate::Terrain {
                origin: [-800, -800],
                step: 400,
                columns: 5,
                rows: 5,
                heights,
                patches: Vec::new(),
            },
        );
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(0, 100, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        for _ in 0..120 {
            world.step().unwrap();
        }
        let feet = world.body(unit).unwrap().exact_position()[1] - 90.0;
        assert!((-200.5..-150.0).contains(&feet), "feet at {feet}");
        assert!(world.grounded(unit));
    }

    #[test]
    fn a_ray_meets_the_fine_ground() {
        on_each_backend(a_ray_meets_the_fine_ground_on);
    }

    /// A shot or a line of sight over finer ground (#1625, #1598) meets the fine cells where
    /// they lie, not the coarse ground they refine: straight down onto the channel's sloping
    /// bank and bed, and slantwise along it.
    fn a_ray_meets_the_fine_ground_on() {
        let sub = 4;
        let (columns, rows) = (3 * sub + 1, sub + 1);
        let offsets = (0..rows)
            .flat_map(|j| {
                (0..columns).map(move |i| match (j, i) {
                    (1..=3, 5..=7) => -60,
                    (1..=3, 4 | 8) => -30,
                    _ => 0,
                })
            })
            .collect();
        let terrain = crate::Terrain {
            origin: [-800, -400],
            step: 400,
            columns: 5,
            rows: 4,
            heights: vec![100; 20],
            patches: vec![crate::TerrainPatch {
                cell: [1, 1],
                cells: [3, 1],
                subdivision: 4,
                offsets,
            }],
        };
        let mut world = world();
        world.set_terrain(BodyId(1), terrain.clone());
        for x in [-300, 0, 50, 200, 350] {
            let ground = terrain.height_at(x, 200) as f32;
            let hit = world
                .cast_ray([x as f32, 300.0, 200.0], [0.0, -400.0, 0.0], |_| true)
                .unwrap_or_else(|| panic!("no ground under {x}"));
            let y = 300.0 - 400.0 * hit.fraction;
            assert!(
                (y - ground).abs() < 1.0,
                "down at {x}: {y}, ground {ground}"
            );
        }
        // Slantwise down over the channel's bed: it meets the far bank's slope.
        let hit = world
            .cast_ray([100.0, 150.0, 200.0], [400.0, -100.0, 0.0], |_| true)
            .expect("the ray meets the far bank");
        let x = 100.0 + 400.0 * hit.fraction;
        assert!((x - 409.0).abs() < 20.0, "slant met the ground at x {x}");
        // From exactly a fine cell's corner, back across the bed: it meets the near bank's slope,
        // cells away (a shot launched from a whole-metre point, #1598).
        let hit = world
            .cast_ray([300.0, 80.0, 300.0], [-500.0, 0.0, -100.0], |_| true)
            .expect("the ray from a corner meets the near bank");
        let x = 300.0 - 500.0 * hit.fraction;
        assert!(
            (x + 33.0).abs() < 15.0,
            "from a corner met the ground at x {x}"
        );
    }

    #[test]
    fn a_unit_walks_down_into_a_fine_channel_and_out_again() {
        on_each_backend(a_unit_walks_down_into_a_fine_channel_and_out_again_on);
    }

    /// Finer ground near water (#1625): a 4 m grid, flat a metre up, with three cells refined
    /// to 1 m and a channel cut 60 cm deep across them, its bed 2 m wide. The collider is the
    /// fine ground: a unit walking across steps down onto the bed and climbs out the far bank,
    /// with no step where it enters and leaves the fine cells.
    fn a_unit_walks_down_into_a_fine_channel_and_out_again_on() {
        let sub = 4;
        let (columns, rows) = (3 * sub + 1, sub + 1);
        let offsets = (0..rows)
            .flat_map(|j| {
                (0..columns).map(move |i| match (j, i) {
                    (1..=3, 5..=7) => -60,
                    (1..=3, 4 | 8) => -30,
                    _ => 0,
                })
            })
            .collect();
        let terrain = crate::Terrain {
            origin: [-800, -400],
            step: 400,
            columns: 5,
            rows: 4,
            heights: vec![100; 20],
            patches: vec![crate::TerrainPatch {
                cell: [1, 1],
                cells: [3, 1],
                subdivision: 4,
                offsets,
            }],
        };
        terrain.validate().unwrap();
        let mut world = world();
        world.set_terrain(BodyId(1), terrain.clone());
        for (x, ground) in [
            (-600, 100.0),
            (-300, 100.0),
            (50, 55.0),
            (200, 40.0),
            (700, 100.0),
        ] {
            assert_eq!(terrain.height_at(x, 200) as f32, ground);
            let probed = world.terrain_height(x, 200).unwrap();
            assert!((probed - ground).abs() < 0.5, "ground at {x}: {probed}");
        }
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(-650, 191, 200),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        for _ in 0..30 {
            world.step().unwrap();
        }
        world.set_velocity(unit, Vec3i::new(3 * S, 0, 0)).unwrap();
        let mut lowest = f32::INFINITY;
        let mut track = Vec::new();
        for _ in 0..500 {
            // Walking: the zone sets the intended pace every tick and keeps the fall.
            #[allow(clippy::cast_possible_truncation)]
            let fall = (world.body(unit).unwrap().exact_velocity()[1] * S as f32) as i32;
            world
                .set_velocity(unit, Vec3i::new(3 * S, fall, 0))
                .unwrap();
            world.step().unwrap();
            let [x, y, _] = world.body(unit).unwrap().exact_position();
            let feet = y - 90.0;
            lowest = lowest.min(feet);
            track.push((x, feet));
            if x > 650.0 {
                break;
            }
        }
        let (x, feet) = *track.last().unwrap();
        assert!(x > 650.0, "the unit crossed the channel: {track:?}");
        assert!(
            (99.0..102.0).contains(&feet),
            "back on the far bank: {feet}"
        );
        assert!((39.0..45.0).contains(&lowest), "down on the bed: {lowest}");
        // No step where the walk enters the fine cells (x = -400); the bank slopes from x = -100.
        for &(x, feet) in track.iter().filter(|(x, _)| (-450.0..-140.0).contains(x)) {
            assert!((feet - 100.0).abs() < 1.5, "flat bank at {x}: {feet}");
        }
    }

    /// A rock (#49) collides as its convex proxy inside its box: a unit walking into it stops
    /// at the rock, never past its centre, and no earlier than the box face.
    #[test]
    fn a_unit_walks_into_a_rock_hull() {
        let mut world = world();
        let rock = crate::RockShape {
            proxy: 1,
            quarters: 1,
        };
        world
            .add_body(RigidBody::rock(
                BodyId(2),
                Vec3i::new(300, 60, 0),
                Vec3i::new(80, 60, 70),
                rock,
            ))
            .unwrap();
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(0, 90, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        world.set_velocity(unit, Vec3i::new(10 * S, 0, 0)).unwrap();
        for _ in 0..90 {
            world.step().unwrap();
        }
        let x = world.body(unit).unwrap().exact_position()[0];
        let box_stop = 300.0 - 80.0 - BODY.x as f32;
        assert!(x >= box_stop - 1.0 && x < 300.0, "stopped at the rock: {x}");
    }

    /// A grounded unit walking at 10 units per tick into a 20-unit ledge: where it ends after a
    /// second, with or without step-up (#750).
    fn walk_into_a_ledge(world: &mut World, step_up: Option<StepUp>) -> [f32; 3] {
        world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
        world
            .add_body(RigidBody::fixed(
                BodyId(2),
                Vec3i::new(750, 10, 0),
                Vec3i::new(500, 10, 500),
            ))
            .unwrap();
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(0, 90, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        world.set_step_up(step_up).unwrap();
        world.step().unwrap();
        // The zone's run intent every tick, keeping physics' vertical velocity.
        for _ in 0..60 {
            let fall = world.body(unit).unwrap().velocity().y;
            world
                .set_velocity(unit, Vec3i::new(10 * S, fall, 0))
                .unwrap();
            world.step().unwrap();
        }
        world.body(unit).unwrap().exact_position()
    }

    const STEP_UP: StepUp = StepUp {
        max_height: 30,
        min_width: 10,
    };

    /// A body added at the position another run left it steps on as that run does, though a
    /// rolling body's capsule sits below its centre and the way there rounds (#1951). Every tick
    /// the exact position and velocity alone are carried to a new world.
    #[test]
    fn a_body_added_again_moves_as_the_unbroken_run() {
        on_each_backend(|| {
            let unit = BodyId(10);
            let low = Trim {
                bottom: 0,
                top: 60,
                side: 0,
            };
            let place = |body: RigidBody| {
                let mut world = world();
                world.add_body(body).unwrap();
                world.set_trim(unit, low).unwrap();
                world.set_weightless(unit, true).unwrap();
                world
            };
            // Up past 128 units, where the centre's float is coarser than the capsule's.
            let drift = [0.0, 0.0131, 0.0];
            let mut unbroken = place(RigidBody::moving(unit, [0.0, 127.0, 0.0], drift, BODY));
            for tick in 0..200 {
                let body = unbroken.body(unit).unwrap();
                let mut again = place(RigidBody::moving(
                    unit,
                    body.exact_position(),
                    body.exact_velocity(),
                    BODY,
                ));
                unbroken.step().unwrap();
                again.step().unwrap();
                assert_eq!(
                    unbroken.body(unit).unwrap().exact_position(),
                    again.body(unit).unwrap().exact_position(),
                    "tick {tick}"
                );
            }
            assert!(unbroken.body(unit).unwrap().exact_position()[1] > 129.0);
        });
    }

    #[test]
    fn step_up_climbs_a_ledge_only_when_enabled() {
        on_each_backend(|| {
            let mut world = World::new(Vec3i::new(0, -S, 0));
            let [x, y, _] = walk_into_a_ledge(&mut world, None);
            assert!((219.0..=222.0).contains(&x), "stopped at the ledge: {x}");
            assert!((y - 90.0).abs() < 0.5, "still on the floor: {y}");
            let mut world = World::new(Vec3i::new(0, -S, 0));
            let [x, y, _] = walk_into_a_ledge(&mut world, Some(STEP_UP));
            assert!(x > 500.0, "ran on over the ledge: {x}");
            assert!((y - 110.0).abs() < 0.5, "feet on the ledge's top: {y}");
        });
    }

    /// Physics Engine and the Rapier oracle agree on a step-up (#750).
    #[cfg(feature = "physics-ab")]
    #[test]
    fn step_up_agrees_with_the_rapier_oracle() {
        let [rapier, engine] = [Backend::Rapier, Backend::Engine].map(|backend| {
            walk_into_a_ledge(
                &mut World::with_backend(Vec3i::new(0, -S, 0), backend),
                Some(STEP_UP),
            )
        });
        for axis in 0..3 {
            assert!(
                (rapier[axis] - engine[axis]).abs() < 1.0,
                "rapier {rapier:?} vs physics-engine {engine:?}"
            );
        }
    }

    /// The masonry kit's flight (asset-tooling greyhaven-masonry, #1640): seven 25-unit risers
    /// and 32-unit treads up along +X from x = 200, then a landing at 175. Each tread is a box
    /// down to the floor, as the kit's `tread…` proxies are.
    fn kit_flight(world: &mut World) {
        world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
        for step in 1..=7 {
            let top = 25 * step;
            world
                .add_body(RigidBody::fixed(
                    BodyId(1 + step as u64),
                    Vec3i::new(200 + 32 * step - 16, top / 2, 0),
                    Vec3i::new(16, top / 2, 100),
                ))
                .unwrap();
        }
        world
            .add_body(RigidBody::fixed(
                BodyId(9),
                Vec3i::new(424 + 300, 175 / 2, 0),
                Vec3i::new(300, 175 / 2, 100),
            ))
            .unwrap();
    }

    /// Feet (units) of body 10 each tick, walking at `speed` units per tick along X for
    /// `ticks`, and whether the zone would find it grounded each tick.
    fn walk(world: &mut World, speed: i32, ticks: usize) -> Vec<(f32, bool)> {
        let unit = BodyId(10);
        (0..ticks)
            .map(|_| {
                let fall = world.body(unit).unwrap().velocity().y;
                world
                    .set_velocity(unit, Vec3i::new(speed * S, fall, 0))
                    .unwrap();
                world.step().unwrap();
                let body = world.body(unit).unwrap();
                (body.exact_position()[1] - 90.0, world.grounded(unit))
            })
            .collect()
    }

    const KIT_STEP_UP: StepUp = StepUp {
        max_height: 28,
        min_width: 20,
    };

    fn walks_up_and_down_the_kit_flight(speed: i32) {
        let mut world = World::new(Vec3i::new(0, -S, 0));
        kit_flight(&mut world);
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(0, 90, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        world.set_step_up(Some(KIT_STEP_UP)).unwrap();
        world.step().unwrap();
        let up = walk(&mut world, speed, 700 / speed as usize);
        let [x, y, _] = world.body(unit).unwrap().exact_position();
        assert!(x > 500.0, "walked up the flight at {speed}: x {x}");
        // Rapier rests up to 1 unit low after a slow climb.
        assert!(
            (y - 265.0).abs() < 1.5,
            "feet on the landing at {speed}: {y}"
        );
        // Climbing never slides back: at most it settles onto the tread it reached.
        assert!(
            up.windows(2).all(|pair| pair[1].0 >= pair[0].0 - 1.5),
            "{speed}: {up:?}"
        );
        // Back down: it follows every tread, never airborne, never rising.
        let engine = format!("{world:?}").contains("physics-engine");
        let down = walk(&mut world, -speed, 700 / speed as usize);
        let [x, y, _] = world.body(unit).unwrap().exact_position();
        assert!(x < 150.0, "walked down at {speed}: x {x}");
        assert!((y - 90.0).abs() < 0.5, "feet on the floor at {speed}: {y}");
        for (tick, pair) in down.windows(2).enumerate() {
            // Never off the ground two ticks running: a slow walk rests a tick on a nosing's
            // rounded edge, past where it is walkable, before the step down sets it on the next
            // tread; a run stays grounded throughout on Physics Engine. The Rapier oracle loses
            // ground a tick at slow and fast paces alike.
            assert!(
                pair[0].1 || pair[1].1 || !engine,
                "airborne two ticks running on the way down at {speed}, tick {tick}: {down:?}"
            );
            assert!(
                pair[1].1 || !engine || speed < 6,
                "a run airborne on the way down at {speed}, tick {tick}: {down:?}"
            );
            assert!(
                pair[1].0 <= pair[0].0 + 1.5,
                "rose on the way down at {tick}"
            );
        }
    }

    #[test]
    fn a_walk_and_a_run_climb_and_descend_the_kit_flight() {
        on_each_backend(|| {
            walks_up_and_down_the_kit_flight(3);
            walks_up_and_down_the_kit_flight(6);
            walks_up_and_down_the_kit_flight(10);
        });
    }

    /// A 32-unit ledge, above the step-up's reach, stops a walk (#1640).
    #[test]
    fn a_ledge_over_the_limit_still_blocks() {
        on_each_backend(|| {
            let mut world = World::new(Vec3i::new(0, -S, 0));
            world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
            world
                .add_body(RigidBody::fixed(
                    BodyId(2),
                    Vec3i::new(750, 16, 0),
                    Vec3i::new(500, 16, 500),
                ))
                .unwrap();
            world
                .add_body(RigidBody::dynamic(
                    BodyId(10),
                    Vec3i::new(0, 90, 0),
                    Vec3i::ZERO,
                    BODY,
                ))
                .unwrap();
            world.set_step_up(Some(KIT_STEP_UP)).unwrap();
            world.step().unwrap();
            walk(&mut world, 10, 60);
            let [x, y, _] = world.body(BodyId(10)).unwrap().exact_position();
            assert!(
                (219.0..=222.0).contains(&x),
                "stopped at the 32-unit ledge: {x}"
            );
            assert!((y - 90.0).abs() < 0.5, "still on the floor: {y}");
        });
    }

    /// A body in the air never steps (#1640): one at the top of a jump, its feet 20 units below
    /// a wall's top, runs into the wall and falls down its face instead of being lifted over.
    #[test]
    fn a_body_in_the_air_never_steps_onto_a_wall() {
        on_each_backend(|| {
            let mut world = World::new(Vec3i::new(0, -S, 0));
            world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
            world
                .add_body(RigidBody::fixed(
                    BodyId(2),
                    Vec3i::new(750, 30, 0),
                    Vec3i::new(500, 30, 500),
                ))
                .unwrap();
            world
                .add_body(RigidBody::dynamic(
                    BodyId(10),
                    Vec3i::new(200, 90 + 40, 0),
                    Vec3i::ZERO,
                    BODY,
                ))
                .unwrap();
            world.set_step_up(Some(KIT_STEP_UP)).unwrap();
            walk(&mut world, 10, 60);
            let [x, y, _] = world.body(BodyId(10)).unwrap().exact_position();
            assert!(x < 222.0, "kept off the wall: {x}");
            assert!((y - 90.0).abs() < 0.5, "fell to the floor: {y}");
        });
    }

    fn a_unit_falls_lands_and_walks_into_a_wall_on() {
        let mut world = world();
        world
            .add_body(RigidBody::fixed(
                BodyId(2),
                Vec3i::new(300, 100, 0),
                Vec3i::new(50, 100, 500),
            ))
            .unwrap();
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(0, 200, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        for _ in 0..60 {
            world.step().unwrap();
        }
        let body = world.body(unit).unwrap().clone();
        assert_eq!(
            body.position(),
            Vec3i::new(0, 90, 0),
            "landed with feet on y = 0"
        );
        assert!(
            (body.exact_position()[1] - 90.0).abs() < 1.0e-3,
            "{:?}",
            body.exact_position()
        );
        world.step().unwrap();
        assert_eq!(
            world.body(unit).unwrap().exact_position(),
            body.exact_position(),
            "rests exactly"
        );
        assert_eq!(body.exact_velocity()[1], 0.0);
        assert!(world.grounded(unit));
        world.set_velocity(unit, Vec3i::new(10 * S, 0, 0)).unwrap();
        for _ in 0..60 {
            world.step().unwrap();
        }
        let x = world.body(unit).unwrap().exact_position()[0];
        assert!((219.0..=220.0).contains(&x), "stopped at the wall: {x}");
        assert_eq!(world.body(unit).unwrap().position().y, 90);
    }

    #[test]
    fn characters_meeting_head_on_slide_around_each_other() {
        on_each_backend(characters_meeting_head_on_slide_around_each_other_on);
    }

    fn characters_meeting_head_on_slide_around_each_other_on() {
        let mut world = world();
        world
            .add_body(RigidBody::dynamic(
                BodyId(10),
                Vec3i::new(-200, 90, 0),
                Vec3i::new(10 * S, 0, 0),
                BODY,
            ))
            .unwrap();
        world
            .add_body(RigidBody::dynamic(
                BodyId(11),
                Vec3i::new(200, 90, 0),
                Vec3i::new(-10 * S, 0, 0),
                BODY,
            ))
            .unwrap();
        for _ in 0..60 {
            for (id, vx) in [(10, 10), (11, -10)] {
                world
                    .set_velocity(BodyId(id), Vec3i::new(vx * S, 0, 0))
                    .unwrap();
            }
            world.step().unwrap();
        }
        let (a, b) = (
            world.body(BodyId(10)).unwrap().position(),
            world.body(BodyId(11)).unwrap().position(),
        );
        assert!(
            a.x > 200 && b.x < -200,
            "they passed each other: {a:?} {b:?}"
        );
    }

    #[test]
    fn characters_meeting_off_axis_slide_around_each_other() {
        on_each_backend(characters_meeting_off_axis_slide_around_each_other_on);
    }

    fn characters_meeting_off_axis_slide_around_each_other_on() {
        // Head-on and slightly off-axis pairs, at walking and running speeds, both ways round.
        let mut stuck = Vec::new();
        for offset in [0, 1, 3, 5, 8, 12, 20, 30, 45] {
            for speed in [8, 21] {
                for flip in [false, true] {
                    let mut world = world();
                    let (a, b) = if flip {
                        (BodyId(11), BodyId(10))
                    } else {
                        (BodyId(10), BodyId(11))
                    };
                    world
                        .add_body(RigidBody::dynamic(
                            a,
                            Vec3i::new(-300, 90, 0),
                            Vec3i::ZERO,
                            BODY,
                        ))
                        .unwrap();
                    world
                        .add_body(RigidBody::dynamic(
                            b,
                            Vec3i::new(300, 90, offset),
                            Vec3i::ZERO,
                            BODY,
                        ))
                        .unwrap();
                    for _ in 0..120 {
                        world.set_velocity(a, Vec3i::new(speed * S, 0, 0)).unwrap();
                        world.set_velocity(b, Vec3i::new(-speed * S, 0, 0)).unwrap();
                        world.step().unwrap();
                    }
                    let (pa, pb) = (
                        world.body(a).unwrap().position(),
                        world.body(b).unwrap().position(),
                    );
                    if !(pa.x > 300 && pb.x < -300) {
                        stuck.push((offset, speed, flip, pa, pb));
                    }
                }
            }
        }
        assert!(stuck.is_empty(), "pairs deadlocked: {stuck:?}");
    }

    /// A ramp rising toward +X from the floor at x = -300 to `height` at x = 300, a dock box
    /// behind its high end at the same height, and a unit at x = -600 walking +X for 200
    /// ticks. Returns where the unit ends and its lowest grounded height while on the ramp.
    fn walk_up_ramp(height: i32, run: i32) -> ([f32; 3], bool) {
        let mut world = world();
        world
            .add_body(RigidBody::ramp(
                BodyId(2),
                Vec3i::new(0, height / 2, 0),
                Vec3i::new(run / 2, height / 2, 200),
                crate::RampRise::PosX,
            ))
            .unwrap();
        world
            .add_body(RigidBody::fixed(
                BodyId(3),
                Vec3i::new(run / 2 + 1_000, height / 2, 0),
                Vec3i::new(1_000, height / 2, 200),
            ))
            .unwrap();
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(-run / 2 - 300, 90, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        let mut grounded = true;
        for _ in 0..200 {
            world
                .set_velocity(
                    unit,
                    Vec3i::new(8 * S, world.body(unit).unwrap().velocity().y, 0),
                )
                .unwrap();
            world.step().unwrap();
            let x = world.body(unit).unwrap().exact_position()[0];
            #[allow(clippy::cast_precision_loss)]
            if x.abs() < run as f32 / 2.0 - 40.0 {
                grounded &= world.grounded(unit);
            }
        }
        (world.body(unit).unwrap().exact_position(), grounded)
    }

    #[test]
    fn a_unit_walks_up_a_shallow_ramp_onto_the_dock_but_not_up_a_steep_one() {
        on_each_backend(a_unit_walks_up_a_shallow_ramp_onto_the_dock_but_not_up_a_steep_one_on);
    }

    fn a_unit_walks_up_a_shallow_ramp_onto_the_dock_but_not_up_a_steep_one_on() {
        // 20°: 220 units over a 600-unit run. Grounded all the way up, then on the dock.
        let (end, grounded) = walk_up_ramp(220, 600);
        assert!(grounded, "grounded on the ramp");
        assert!(
            end[0] > 350.0 && (end[1] - 310.0).abs() < 0.5,
            "on the dock: {end:?}"
        );
        // 60°: 208 units over 120. The unit cannot climb it and stays on the floor before it.
        let (end, _) = walk_up_ramp(208, 120);
        assert!(
            end[0] < 0.0 && end[1] < 150.0,
            "stopped by the steep ramp: {end:?}"
        );
    }

    #[test]
    fn a_unit_walks_down_and_across_a_ramp_on_its_surface() {
        on_each_backend(a_unit_walks_down_and_across_a_ramp_on_its_surface_on);
    }

    fn a_unit_walks_down_and_across_a_ramp_on_its_surface_on() {
        let mut world = world();
        let ramp = crate::Ramp {
            body: 2,
            position: [0, 110, 0],
            half_extents: [300, 110, 300],
            rises: crate::RampRise::NegZ,
        };
        world
            .add_body(RigidBody::ramp(
                BodyId(2),
                Vec3i::new(0, 110, 0),
                Vec3i::new(300, 110, 300),
                ramp.rises,
            ))
            .unwrap();
        // Dropped onto the high end, then walking across (+X) and down (+Z).
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(-200, 400, -200),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        for velocity in [
            Vec3i::ZERO,
            Vec3i::new(6 * S, 0, 0),
            Vec3i::new(0, 0, 6 * S),
        ] {
            for _ in 0..60 {
                let vertical = world.body(unit).unwrap().velocity().y;
                world
                    .set_velocity(unit, Vec3i::new(velocity.x, vertical, velocity.z))
                    .unwrap();
                world.step().unwrap();
            }
            let [x, y, z] = world.body(unit).unwrap().exact_position();
            #[allow(clippy::cast_possible_truncation)]
            let top = ramp.top_at(x.round() as i32, z.round() as i32).unwrap();
            // The capsule's lowest point rests on the slope where it touches, a little uphill
            // of its centre: within the capsule's radius times the slope.
            #[allow(clippy::cast_possible_truncation)]
            let feet = f64::from(y) - 90.0;
            assert!(
                feet >= top - 0.5 && feet <= top + 30.0 * (110.0 / 300.0) + 1.0,
                "on the surface at {x} {z}: feet {feet}, top {top}"
            );
            assert!(world.grounded(unit), "grounded on the ramp at {x} {z}");
        }
    }

    /// A 2 m stake on a 40 cm square foot, as a closed, outward-wound mesh: pointed (a palisade
    /// stake's tip), or cut flat 20 cm across at the same height.
    fn stake(id: u32, pointed: bool) -> crate::StaticMesh {
        let mut vertices = vec![[-20, 0, -20], [20, 0, -20], [20, 0, 20], [-20, 0, 20]];
        let mut triangles = vec![[0, 1, 2], [0, 2, 3]];
        if pointed {
            vertices.push([0, 200, 0]);
            triangles.extend((0..4).map(|i| [i, 4, (i + 1) % 4]));
        } else {
            vertices.extend([
                [-10, 200, -10],
                [10, 200, -10],
                [10, 200, 10],
                [-10, 200, 10],
            ]);
            for i in 0..4 {
                let next = (i + 1) % 4;
                triangles.extend([[i, i + 4, next + 4], [i, next + 4, next]]);
            }
            triangles.extend([[4, 6, 5], [4, 7, 6]]);
        }
        crate::StaticMesh {
            id,
            position: [0, 0, 0],
            vertices,
            triangles,
        }
    }

    /// A body placed or restored with its capsule resting on a stake's point is not grounded:
    /// the contact normal there is straight up, but no face at the point is walkable, so the
    /// zone's support cast (`World::walkable_support`, physics-engine #604) finds no ground and
    /// the body slides off (#683). The same body on a flat-topped post stands.
    #[test]
    fn a_body_placed_on_a_stake_tip_is_not_grounded() {
        for pointed in [false, true] {
            let mut world = World::new(Vec3i::new(0, -S, 0));
            world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
            world
                .add_body(RigidBody::static_mesh(&stake(2, pointed)).unwrap())
                .unwrap();
            // First standing on the floor beside the stake, then put on its top (a restore).
            let unit = BodyId(10);
            world
                .add_body(RigidBody::dynamic(
                    unit,
                    Vec3i::new(300, 90, 0),
                    Vec3i::ZERO,
                    BODY,
                ))
                .unwrap();
            world.step().unwrap();
            assert!(world.grounded(unit), "on the floor");
            world.set_position(unit, Vec3i::new(0, 291, 0)).unwrap();
            assert_eq!(world.grounded(unit), !pointed, "pointed: {pointed}");
            for _ in 0..60 {
                let fall = world.body(unit).unwrap().velocity().y;
                world.set_velocity(unit, Vec3i::new(0, fall, 0)).unwrap();
                world.step().unwrap();
            }
            let feet = world.body(unit).unwrap().exact_position()[1] - 90.0;
            if pointed {
                assert!(feet < 150.0, "slid off the point: feet at {feet}");
            } else {
                assert!((feet - 200.0).abs() < 2.0, "stands on the post: {feet}");
            }
        }
    }

    #[test]
    fn a_body_wide_sweep_needs_a_gap_the_body_fits_through() {
        on_each_backend(a_body_wide_sweep_needs_a_gap_the_body_fits_through_on);
    }

    /// Shape casts (#57): a capsule swept through gaps of different widths.
    fn a_body_wide_sweep_needs_a_gap_the_body_fits_through_on() {
        let statics = |id: BodyId| id.0 < 10;
        let sweep = |gap: i32| {
            let mut world = world();
            // Two posts at x = 500 leaving `gap` units between them around z = 0.
            for (id, side) in [(2, -1), (3, 1)] {
                world
                    .add_body(RigidBody::fixed(
                        BodyId(id),
                        Vec3i::new(500, 100, side * (gap / 2 + 50)),
                        Vec3i::new(20, 100, 50),
                    ))
                    .unwrap();
            }
            let ray = world.cast_ray([0.0, 100.0, 0.0], [1_000.0, 0.0, 0.0], statics);
            // A 30-unit-radius body, its bottom 30 units up, so the floor is never met.
            let body = world.cast_shape(
                [0.0, 150.0, 0.0],
                Vec3i::new(30, 60, 30),
                [1_000.0, 0.0, 0.0],
                statics,
            );
            (ray, body)
        };
        let (ray, body) = sweep(40);
        assert!(ray.is_none(), "a ray threads a 40-unit gap");
        let body = body.expect("a 60-unit-wide body does not");
        assert!((body.fraction - 0.45).abs() < 0.01, "{body:?}");
        assert_eq!(body.body, BodyId(2), "equally near posts: the lower ID");
        let (_, body) = sweep(80);
        assert!(body.is_none(), "an 80-unit gap lets it through");
        // Starting inside a post meets it at once.
        let world = {
            let mut world = world();
            world
                .add_body(RigidBody::fixed(
                    BodyId(2),
                    Vec3i::new(0, 100, 0),
                    Vec3i::new(20, 100, 20),
                ))
                .unwrap();
            world
        };
        let inside = world
            .cast_shape(
                [0.0, 150.0, 0.0],
                Vec3i::new(30, 60, 30),
                [500.0, 0.0, 0.0],
                statics,
            )
            .unwrap();
        assert_eq!(inside.fraction, 0.0);
    }

    #[test]
    fn line_queries_cover_thin_touching_inside_tied_filtered_and_removed_bodies() {
        on_each_backend(
            line_queries_cover_thin_touching_inside_tied_filtered_and_removed_bodies_on,
        );
    }

    /// Line-of-sight edge cases (#57) on the world's ray and segment queries.
    fn line_queries_cover_thin_touching_inside_tied_filtered_and_removed_bodies_on() {
        let mut world = world();
        let all = |_: BodyId| true;
        // A 2-unit-thin wall across x = 500, from z = -200 to 200.
        let wall = RigidBody::fixed(BodyId(2), Vec3i::new(500, 100, 0), Vec3i::new(1, 100, 200));
        world.add_body(wall).unwrap();
        let along = Vec3i::new(1_000, 0, 0);
        assert!(
            world.segment_blocked(Vec3i::new(0, 100, 0), along, all),
            "thin wall blocks"
        );
        assert!(
            !world.segment_blocked(Vec3i::new(0, 100, 202), along, all),
            "a line two units past its edge is clear"
        );
        assert!(
            !world.segment_blocked(Vec3i::new(0, 100, 0), Vec3i::new(498, 0, 0), all),
            "a line ending a unit short of it is clear"
        );
        // Touching: from a unit off either face, away is clear and into it is blocked; from
        // inside, blocked at once.
        assert!(!world.segment_blocked(Vec3i::new(502, 100, 0), along, all));
        assert!(world.segment_blocked(Vec3i::new(498, 100, 0), along, all));
        let inside = world
            .cast_ray([500.0, 100.0, 0.0], [300.0, 0.0, 0.0], all)
            .expect("a ray from inside hits");
        assert_eq!((inside.body, inside.fraction), (BodyId(2), 0.0));
        // Ties: a second box sharing the wall's near face; the lower ID wins on both backends.
        world
            .add_body(RigidBody::fixed(
                BodyId(3),
                Vec3i::new(510, 100, 0),
                Vec3i::new(11, 50, 50),
            ))
            .unwrap();
        let tie = world
            .cast_ray([0.0, 100.0, 0.0], [1_000.0, 0.0, 0.0], all)
            .unwrap();
        assert_eq!(tie.body, BodyId(2));
        assert!((tie.fraction - 0.499).abs() < 1.0e-4, "{tie:?}");
        // Filters: skipping the wall finds the box behind it; units are skipped when excluded.
        let behind = world
            .cast_ray([0.0, 100.0, 0.0], [1_000.0, 0.0, 0.0], |id| id != BodyId(2))
            .unwrap();
        assert_eq!(behind.body, BodyId(3));
        let unit = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                unit,
                Vec3i::new(250, 90, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        assert_eq!(
            world
                .cast_ray([0.0, 100.0, 0.0], [1_000.0, 0.0, 0.0], all)
                .unwrap()
                .body,
            unit
        );
        assert_eq!(
            world
                .cast_ray([0.0, 100.0, 0.0], [1_000.0, 0.0, 0.0], |id| id.0 < 10)
                .unwrap()
                .body,
            BodyId(2)
        );
        // Removal and ID reuse: the wall's ID now names a box elsewhere.
        assert!(world.remove_body(BodyId(2)).is_some());
        assert!(world.remove_body(BodyId(3)).is_some());
        assert!(!world.segment_blocked(Vec3i::new(0, 100, 0), along, |id| id.0 < 10));
        world
            .add_body(RigidBody::fixed(
                BodyId(2),
                Vec3i::new(500, 100, 600),
                Vec3i::new(1, 100, 200),
            ))
            .unwrap();
        assert!(!world.segment_blocked(Vec3i::new(0, 100, 0), along, |id| id.0 < 10));
        assert!(world.segment_blocked(Vec3i::new(0, 100, 600), along, |id| id.0 < 10));
    }

    /// A lift pillar (#56) whose top rises from the floor to 300 units at 5 units a tick.
    fn lift(world: &mut World) -> BodyId {
        let lift = BodyId(5);
        world
            .add_body(RigidBody::platform(
                lift,
                Vec3i::new(0, -150, 0),
                Vec3i::new(100, 150, 100),
            ))
            .unwrap();
        lift
    }

    #[test]
    fn a_platform_carries_its_rider_up_and_down_and_lets_it_walk_off() {
        on_each_backend(a_platform_carries_its_rider_up_and_down_and_lets_it_walk_off_on);
    }

    fn a_platform_carries_its_rider_up_and_down_and_lets_it_walk_off_on() {
        let mut world = world();
        let lift = lift(&mut world);
        let rider = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                rider,
                Vec3i::new(0, 90, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        world.step().unwrap();
        for tick in 1..=60 {
            world
                .move_platform(lift, Vec3i::new(0, -150 + 5 * tick, 0))
                .unwrap();
            world.step().unwrap();
            let body = world.body(rider).unwrap();
            assert!(
                (body.exact_position()[1] - (90.0 + 5.0 * tick as f32)).abs() < 0.05,
                "carried up at tick {tick}: {:?}",
                body.exact_position()
            );
            assert!(world.grounded(rider));
        }
        for tick in (0..60).rev() {
            world
                .move_platform(lift, Vec3i::new(0, -150 + 5 * tick, 0))
                .unwrap();
            world.step().unwrap();
            let y = world.body(rider).unwrap().exact_position()[1];
            assert!(
                (y - (90.0 + 5.0 * tick as f32)).abs() < 0.05,
                "carried down at tick {tick}: {y}"
            );
        }
        // Up again, then step off the top onto nothing: the rider falls to the floor.
        for tick in 1..=60 {
            world
                .move_platform(lift, Vec3i::new(0, -150 + 5 * tick, 0))
                .unwrap();
            world.step().unwrap();
        }
        world.set_velocity(rider, Vec3i::new(10 * S, 0, 0)).unwrap();
        for _ in 0..90 {
            world.step().unwrap();
        }
        let body = world.body(rider).unwrap();
        assert!(body.position().x > 150, "walked off: {:?}", body.position());
        assert_eq!(body.position().y, 90, "and fell to the floor");
    }

    #[test]
    fn a_rider_falls_when_its_platform_is_removed_and_a_jump_leaves_it() {
        on_each_backend(a_rider_falls_when_its_platform_is_removed_and_a_jump_leaves_it_on);
    }

    fn a_rider_falls_when_its_platform_is_removed_and_a_jump_leaves_it_on() {
        let mut world = world();
        let lift = lift(&mut world);
        world.place_platform(lift, Vec3i::new(0, 150, 0)).unwrap();
        let rider = BodyId(10);
        world
            .add_body(RigidBody::dynamic(
                rider,
                Vec3i::new(0, 390, 0),
                Vec3i::ZERO,
                BODY,
            ))
            .unwrap();
        world.step().unwrap();
        assert!(world.grounded(rider));
        // A jump while the platform sinks: the rider rises on its own, not carried down.
        world.set_velocity(rider, Vec3i::new(0, 12 * S, 0)).unwrap();
        world.move_platform(lift, Vec3i::new(0, 145, 0)).unwrap();
        world.step().unwrap();
        assert!(world.body(rider).unwrap().exact_position()[1] > 390.0);
        for _ in 0..40 {
            world.step().unwrap();
        }
        assert!(world.grounded(rider));
        assert!(world.remove_body(lift).is_some());
        for _ in 0..60 {
            world.step().unwrap();
        }
        assert_eq!(
            world.body(rider).unwrap().position().y,
            90,
            "fell to the floor"
        );
    }

    #[test]
    fn queries_see_bodies_and_rebuilt_worlds_continue_exactly() {
        on_each_backend(queries_see_bodies_and_rebuilt_worlds_continue_exactly_on);
    }

    fn queries_see_bodies_and_rebuilt_worlds_continue_exactly_on() {
        let mut world = world();
        world
            .add_body(RigidBody::dynamic(
                BodyId(10),
                Vec3i::new(0, 90, 0),
                Vec3i::new(3 * S, 0, S),
                BODY,
            ))
            .unwrap();
        world
            .add_body(RigidBody::dynamic(
                BodyId(11),
                Vec3i::new(100, 90, 0),
                Vec3i::new(-3 * S, 0, 0),
                BODY,
            ))
            .unwrap();
        assert_eq!(
            world
                .overlap_query(Aabb::new(Vec3i::new(100, 90, 0), Vec3i::new(5, 5, 5)))
                .unwrap(),
            [BodyId(11)]
        );
        assert!(
            world.segment_blocked(Vec3i::new(-100, 90, 0), Vec3i::new(300, 0, 0), |id| id.0
                >= 10)
        );
        assert!(
            !world.segment_blocked(Vec3i::new(-100, 90, 0), Vec3i::new(300, 0, 0), |id| id.0
                < 10)
        );
        for _ in 0..10 {
            world.step().unwrap();
        }
        let mut copy = world.clone();
        for _ in 0..30 {
            world.step().unwrap();
            copy.step().unwrap();
        }
        assert_eq!(world.body(BodyId(10)), copy.body(BodyId(10)));
        assert_eq!(world.body(BodyId(11)), copy.body(BodyId(11)));
    }

    #[test]
    fn a_rebuilt_world_answers_grounded_as_the_unbroken_run() {
        on_each_backend(a_rebuilt_world_answers_grounded_as_the_unbroken_run_on);
    }

    /// A recovered zone rebuilds its units from canonical state, without their last move's
    /// grounded result (#1148). A unit risen to just past the ground prediction (5.25–5.5 units
    /// over the floor, where a straight-down cast beyond the contact offset still finds it), or
    /// risen off a slope where the gap along the contact normal and straight down disagree, is
    /// grounded in the rebuilt world exactly when the unbroken run's last move said so, and
    /// both continue alike, jumping whenever grounded as the zone's walk does.
    fn a_rebuilt_world_answers_grounded_as_the_unbroken_run_on() {
        let unit = BodyId(10);
        let build = |slope: bool| {
            let mut world = world();
            if slope {
                // 20°: 220 units over a 600-unit run.
                world
                    .add_body(RigidBody::ramp(
                        BodyId(2),
                        Vec3i::new(0, 110, 0),
                        Vec3i::new(300, 110, 300),
                        crate::RampRise::PosX,
                    ))
                    .unwrap();
            }
            world
        };
        let mut in_gap = 0;
        for slope in [false, true] {
            for nudge in 0..64 {
                let mut world = build(slope);
                world
                    .add_body(RigidBody::dynamic(
                        unit,
                        Vec3i::new(0, 400, 0),
                        Vec3i::ZERO,
                        BODY,
                    ))
                    .unwrap();
                for _ in 0..60 {
                    world.step().unwrap();
                }
                let rest = world.body(unit).unwrap().exact_position()[1];
                // Up by 5 units (less one tick's gravity) and up to a quarter unit more.
                world
                    .set_velocity(unit, Vec3i::new(0, 6 * S + 4 * nudge, 0))
                    .unwrap();
                world.step().unwrap();
                let body = world.body(unit).unwrap();
                let risen = body.exact_position()[1] - rest;
                if !slope && risen > 5.0 && risen <= 5.25 {
                    in_gap += 1;
                }
                let mut rebuilt = build(slope);
                rebuilt
                    .add_body(RigidBody::moving(
                        unit,
                        body.exact_position(),
                        body.exact_velocity(),
                        BODY,
                    ))
                    .unwrap();
                for tick in 0..30 {
                    assert_eq!(
                        rebuilt.grounded(unit),
                        world.grounded(unit),
                        "slope {slope}, nudge {nudge}, tick {tick}"
                    );
                    for world in [&mut world, &mut rebuilt] {
                        if world.grounded(unit) {
                            world.set_velocity(unit, Vec3i::new(S, 6 * S, 0)).unwrap();
                        }
                        world.step().unwrap();
                    }
                    assert_eq!(
                        rebuilt.body(unit),
                        world.body(unit),
                        "slope {slope}, nudge {nudge}, tick {tick}"
                    );
                }
            }
        }
        assert!(
            in_gap > 0,
            "some rise ends inside the gap between the reaches"
        );
    }
}
