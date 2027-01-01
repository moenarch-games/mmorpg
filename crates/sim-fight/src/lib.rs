//! The complete fight rules of one fighter (#1904, Atlas 5.2.i1896): its skeleton, its
//! motions, what a press does and what its limb touches; and of one foe (#1916, Atlas
//! 5.2.i1916), a creature that fights on a skeleton: its body, its attacks and what they touch.
//!
//! The crate owns what a fighter's body *does*; its host owns where the body *is* and what a
//! hit *costs*. So there is one source for a fighter's body, hit and picture:
//!
//! - [`source`] reads the data files of `content/fight/` and [`rules`] compiles them into the
//!   [`Rules`] and the [`Kit`] one fighter plays by;
//! - [`figure`] solves a pose into the skeleton's capsules, hands and weapon lines;
//! - [`motion`] is a pose over time;
//! - [`fighter`] is the driver: presses and the host's facts in, steering and events out, and
//!   the pose the fighter is in now;
//! - [`foe`] is a foe's body (a humanoid on the skeleton with a club, a wolf's capsules) and
//!   the driver of its attacks; when it attacks is its host's AI's;
//! - [`stoop`] fits how far the body bows and crouches so a strike passes through its aim;
//! - [`sweep`] tests a striking limb against any unit's capsules.
//!
//! It depends on no other rules crate, deliberately: nothing here can reach the earlier
//! combat, movement or zone code, and one adapter plugs it into a zone. It reads no file, no
//! clock and no dice; time is whole 60 Hz ticks and the float functions are `libm`'s, so every
//! host plays a fight alike.
#![forbid(unsafe_code)]
// No platform-libm float functions in authoritative code (clippy.toml, #1109).
#![cfg_attr(not(test), warn(clippy::disallowed_methods))]

pub mod clip;
pub mod fighter;
pub mod figure;
pub mod foe;
pub mod motion;
pub mod rules;
pub mod source;
pub mod stoop;
pub mod sweep;
pub mod wolf;

pub use fighter::{Event, Facts, Fighter, Ground, Input, Press, Refusal, Steer, Token};
pub use figure::{Capsule, Channels, Gear, Parts, Stand, V};
pub use foe::{Foe, FoeEvent, FoeFacts, FoeKind, FoeSteer, Foes};
pub use rules::{Kit, Move, MoveRef, Rules, Weight, ticks};

/// The fight runs at 60 ticks a second.
pub const TICK_HZ: u8 = 60;

/// A class has four ability slots.
pub const SLOTS: usize = 4;

/// A cut samples its limb this many times between one tick and the next, so a fast blade
/// passes through nothing unseen.
pub const SWEEP_STEPS: u8 = 6;
