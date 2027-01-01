//! Combat rules every game shares: the unit baseline, the hit table, swing reach and height
//! band with the hurt volumes and arc test that apply them, the movement-state strikes by weapon
//! family (#885), which only the earlier combat plays by (ADR 0025), and the player classes with
//! their resources. Built on `sim-foundation`; it knows
//! nothing of zones, quests or authored content.
#![forbid(unsafe_code)]
// No platform-libm float functions in authoritative code (clippy.toml, #1109).
#![cfg_attr(not(test), warn(clippy::disallowed_methods))]

pub mod class;
pub mod hurt;
pub mod melee;
pub mod reaction;
pub mod swing;
pub mod trace;
pub mod unit;

#[cfg(test)]
use sim_foundation::ZoneId;
use sim_foundation::{long_ticks_from_ms, rng, ticks_from_ms};
