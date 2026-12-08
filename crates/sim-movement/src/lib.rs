//! How a character's body moves: run and jump speeds, the grounded walk and jump step
//! ([`walk`]), the dodge roll, climbing, cradled support in steep creases ([`cradle`]) and surface
//! hazards. Built on `sim-foundation`; it knows nothing of combat, zones or authored content.
#![forbid(unsafe_code)]
// No platform-libm float functions in authoritative code (clippy.toml, #1109).
#![cfg_attr(not(test), warn(clippy::disallowed_methods))]

pub mod approach;
pub mod climb;
pub mod cradle;
pub mod feel;
pub mod posture;
pub mod roll;
pub mod surface;
pub mod walk;

pub use feel::{Feel, Footing};
pub use posture::Posture;
pub use roll::Roll;

use sim_foundation::collision::{
    self, MAX_CONTENT_COORDINATE_UNITS, MAX_STATIC_COLLIDERS, XzBounds,
};
use sim_foundation::{TICK_HZ, ZoneError, entity, physics, subunits_per_tick, ticks_from_ms, trig};

/// Character collision box: 0.6 m × 1.8 m × 0.6 m, shared with clients.
pub const PLAYER_HALF_EXTENTS_UNITS: [i32; 3] = [30, 90, 30];
/// Horizontal speed for forward, strafe and forward-diagonal intent (6.3 m/s).
pub const RUN_SPEED_UNITS_PER_SECOND: i32 = 630;
pub const RUN_SPEED_SUBUNITS_PER_TICK: i32 = subunits_per_tick(RUN_SPEED_UNITS_PER_SECOND);
/// Horizontal speed whenever intent has a backward component (3.9 m/s).
pub const BACKPEDAL_SPEED_UNITS_PER_SECOND: i32 = 390;
pub const BACKPEDAL_SPEED_SUBUNITS_PER_TICK: i32 =
    subunits_per_tick(BACKPEDAL_SPEED_UNITS_PER_SECOND);
/// Upward velocity a grounded jump sets before physics applies gravity (4.8 m/s).
pub const JUMP_VELOCITY_UNITS_PER_SECOND: i32 = 480;
pub const JUMP_VELOCITY_SUBUNITS_PER_TICK: i32 = subunits_per_tick(JUMP_VELOCITY_UNITS_PER_SECOND);

/// The highest riser a walking character steps up without jumping, and follows down (#1640):
/// the masonry kit's 25 cm risers (asset-tooling greyhaven-masonry) with 3 cm to spare for the
/// ground at a flight's foot. Walls, fences, palisades, rocks and furniture stand taller.
pub const STEP_UP_HEIGHT_UNITS: i32 = 28;
/// The free depth a step's top needs (#1640): a kerb or tread, not a post or a rail.
pub const STEP_UP_MIN_WIDTH_UNITS: i32 = 20;
/// The step-up every character body walks with (#1640, [`physics::World::set_step_up`]).
pub const STEP_UP: physics::StepUp = physics::StepUp {
    max_height: STEP_UP_HEIGHT_UNITS,
    min_width: STEP_UP_MIN_WIDTH_UNITS,
};

/// Scales a horizontal velocity by `percent`, rounding toward zero.
#[must_use]
pub fn scale_velocity(velocity: [i32; 2], percent: i32) -> [i32; 2] {
    velocity.map(|component| {
        i32::try_from(i64::from(component) * i64::from(percent) / 100).unwrap_or(0)
    })
}
