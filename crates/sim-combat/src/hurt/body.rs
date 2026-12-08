//! The body description (#1692, Atlas 5.2.i1692): one source per body plan for every shape the
//! zone simulates, measured from the model and clips both clients draw, and the checks that the
//! shapes agree with that body.
//!
//! - **Authored.** A small manifest per plan, kept beside the generator in the native client
//!   (`hurt_volumes/manifest.rs`): each volume's joints, the part each attack strikes with
//!   ([`StrikingPart`]), the collision shape kind ([`CollisionShape`]) and one height per body.
//! - **Measured.** The part capsules per pose, track and loop key ([`super::measured_volumes`],
//!   [`super::track_keys`]); and here ([`description`]) the idle [`Footprint`], each attack's
//!   [`StrikePath`] and each basic strike's drawn blade per played frame ([`BladeTrack`]).
//!   The humanoid's capsules are its joint-chain [`Skeleton`] (#1718): segments from rig joint
//!   to rig joint, not capsules fitted part by part.
//! - **Agreement.** How far the zone's shapes are from the drawn body on every frame the zone
//!   places them ([`BODIES`], [`STRIKES`]), measured by the same generator. The checks
//!   (`checks.rs`) hold them to the thresholds the owner approved; today's failures are listed
//!   there as known exceptions, and that list only shrinks.
//!
//! Regenerate (about 6 minutes, after the hurt tables moved):
//! `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client --lib body_description -- --ignored`.
//! `body_description_is_current` fails until it runs, whenever the models or the zone's
//! generated tables differ from those [`INPUTS`] fingerprints.
//!
//! **Collision** (#1692 slice 6) is derived from it: a beast's capsule radius is half its idle
//! width ([`collision_half_width`]), its height the body's one height (a body wider than tall
//! is a ball as wide as it).

use super::{BodyPart, BodyPlan};
use crate::melee::{StrikeVariant, WeaponFamily};

mod agreement;
#[cfg(test)]
mod checks;
mod description;

pub use agreement::{BODIES, INPUTS, STRIKES, TEMPLATES};
pub use description::{
    HEIGHTS, blade_track, collision_shape, footprint, skeleton, strike_path, striking_part,
};

/// A body plan's joint-chain skeleton (#1718, Atlas 5.2.i1718): a pictogram stick figure whose
/// volumes are segments from one rig joint to the next, so two segments meeting at a joint (the
/// thigh and the shin at the knee) share that end exactly, each segment at one radius in every
/// pose. Hidden: the drawn art is unchanged.
#[derive(Clone, Copy, Debug)]
pub struct Skeleton {
    /// Its joints, by rig name (a ball joint is its bone's `centre`).
    pub joints: &'static [&'static str],
    /// Each volume's two joints (indices into `joints`), in the order the plan lists its
    /// volumes; a ball's two are the same.
    pub segments: &'static [[u8; 2]],
    /// How far its limb joints turn (#1718): measured over every clip of the rig, with a margin.
    pub limits: &'static [JointLimit],
}

/// How far one rig joint turns (#1718), measured from the rig's clips: the extremes over every
/// frame of every clip, widened by a margin, never chosen by hand. Directions are unit vectors
/// in thousandths, angles milliradians, each in the frame of the bone the joint hangs from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JointLimit {
    /// The bone the joint turns (`upperarm_l` turns at the shoulder, `lowerarm_l` at the elbow).
    pub bone: &'static str,
    /// The bone's own axis, toward its child joint, in its own frame.
    pub axis: [i16; 3],
    pub kind: JointKind,
}

/// A joint's kind and range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JointKind {
    /// A ball (shoulder, hip, wrist): the bone points within `cone` of `centre`, and turns about
    /// its own length between `twist[0]` and `twist[1]` (an arc, which may run past ±π; ±π is no
    /// limit).
    Ball {
        centre: [i16; 3],
        cone: i16,
        twist: [i16; 2],
    },
    /// A hinge (elbow, knee): the bone bends from `from` (the bone before it, its own axis in
    /// its own frame) about `axis` (the axis tilting at most `wobble`) between `bend[0]` and
    /// `bend[1]`, 0 straight and below it bent the other way.
    Hinge {
        from: [i16; 3],
        axis: [i16; 3],
        wobble: i16,
        bend: [i16; 2],
    },
}

/// Half the idle width (cm) of a `plan` body `height_cm` tall, from its measured
/// [`Footprint`]; `None` for a plan with no measured footprint.
#[must_use]
pub const fn footprint_half_width(plan: BodyPlan, height_cm: i32) -> Option<i32> {
    let Some(footprint) = footprint(plan) else {
        return None;
    };
    Some((footprint.width as i32 * height_cm + 1_000) / 2_000)
}

/// The radius (cm) a `plan` body `height_cm` tall collides at, when its capsule takes it from
/// the body's width ([`CollisionShape::RadiusFromWidth`], owner decision Atlas 5.2.i1692): half
/// its idle width (a bat's without its wings), so its muzzle and tail (a bat's wings) overhang
/// the capsule by half its length less its width (owner decisions 2026-12-08). The capsule is the
/// body's one height, or for a body wider than it is tall (the
/// spider, lurker, adder, crayfish, badger and toad: [`is_collision_ball`]) a ball as wide
/// as the body, taller than it (owner decision 2026-12-08 on #1692).
///
/// `None` for an upright body and a plan with no measured footprint.
#[must_use]
pub const fn collision_half_width(plan: BodyPlan, height_cm: i32) -> Option<i32> {
    let CollisionShape::RadiusFromWidth = collision_shape(plan) else {
        return None;
    };
    footprint_half_width(plan, height_cm)
}

/// Whether a `plan` body `height_cm` tall collides as a ball wider than it is tall
/// ([`collision_half_width`]): its capsule's top stands above the body's.
#[must_use]
pub const fn is_collision_ball(plan: BodyPlan, height_cm: i32) -> bool {
    match collision_half_width(plan, height_cm) {
        Some(half) => 2 * half > height_cm,
        None => false,
    }
}

/// What an attack strikes with, as the manifest declares it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StrikingPart {
    Jaw,
    Claw,
    Paw,
    Horns,
    /// A held weapon (#1724): the ogre's club. No volume carries it; its blow is the weapon's,
    /// held in a hand.
    Weapon,
}

impl StrikingPart {
    /// The volumes whose joints carry the striking part: a held weapon's, the arm holding it.
    #[must_use]
    pub const fn part(self) -> BodyPart {
        match self {
            Self::Jaw | Self::Horns => BodyPart::Head,
            Self::Claw | Self::Weapon => BodyPart::Arm,
            Self::Paw => BodyPart::Leg,
        }
    }
}

/// How a body collides as it moves: always one upright capsule its box makes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollisionShape {
    /// The capsule covers the body's width and length (an upright body).
    Upright,
    /// The capsule's radius is half the body's width (owner decision, Atlas 5.2.i1692): a long
    /// body's muzzle and tail overhang it by an accepted, checked amount, half its length less
    /// its width.
    RadiusFromWidth,
}

/// The idle body's extent about its vertical axis at the first idle frame, in thousandths of its
/// height: twice its furthest reach across, twice fore and aft, and its top.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Footprint {
    pub width: i16,
    pub length: i16,
    pub height: i16,
}

/// Where an attack's [`StrikingPart`] is each tick from the attack's first tick through its
/// clips: the end of that part's fitted volume reaching furthest ahead (a monster's: the joint its kit
/// records the strike at, #1724), in the body's frame and thousandths of its height like a
/// volume, and the zone's contact tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StrikePath {
    pub part: StrikingPart,
    pub contact: u16,
    pub ends: &'static [[i16; 3]],
}

/// A basic strike's drawn weapon each tick the clients play it (grip, then far end), in the
/// striker's frame at that tick and thousandths of its height, from the strike's first tick;
/// `contact` indexes the zone's contact tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BladeTrack {
    pub contact: u16,
    pub frames: &'static [[[i16; 3]; 2]],
}

/// A body's one height (manifest): drawn, struck and collided at it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BodyHeight {
    pub plan: BodyPlan,
    /// A creature template's name, or a body that is not one (the player, a Druid's wolf form
    /// and companion).
    pub body: &'static str,
    pub cm: u16,
}

/// The worst of one measure over a clip's frames (centimetres or percent) and the frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Worst {
    pub value: i16,
    pub at: &'static str,
}

/// How one clip's drawn body fits the volumes the zone places on its frames: the mesh outside
/// every volume (95th percentile and largest, cm), and the volume most outside the mesh's
/// silhouette (percent of it) with its part.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClipFit {
    pub clip: &'static str,
    pub p95: Worst,
    pub max: Worst,
    pub outside: Worst,
    pub part: BodyPart,
}

/// One body as the zone and the clients size it, and how its shapes agree with it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BodyAgreement {
    pub body: &'static str,
    pub plan: BodyPlan,
    /// The [`BodyHeight`] it should have.
    pub height_of: &'static str,
    /// The height the clients draw it, its volumes are scaled to and its box has (cm).
    pub drawn_cm: u16,
    pub hurt_cm: u16,
    pub box_cm: u16,
    /// Its collision capsule's radius and top (cm).
    pub capsule: [u16; 2],
    /// The drawn idle body's top, half width and half length about its axis (cm).
    pub idle: [i16; 3],
    /// Reported only: its plan's whole-body bound reach less the furthest the mesh reaches.
    pub bound_margin_cm: Option<i16>,
    pub fits: &'static [ClipFit],
}

/// A basic strike's drawn weapon against the slash frame the zone tests each tick from four
/// before its contact to two after (cm, the larger of the two ends' gaps); `None` where the
/// clients draw no weapon then.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StrikeAgreement {
    pub family: WeaponFamily,
    pub variant: StrikeVariant,
    pub clip: &'static str,
    pub gaps: [Option<i16>; 7],
}
