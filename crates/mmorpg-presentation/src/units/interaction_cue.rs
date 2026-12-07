//! The Interact cue (#1649, Atlas 5.2.i1649): a restrained, steady ring on the one object the
//! Interact prompt names, from `mmorpg_client_model::interaction::prompt`. It is an ordinary
//! depth-tested draw, so walls and terrain hide it, and it stays apart from the combat selection
//! disc: thinner, paler and wider, and it never selects, aims or picks anything.

use super::kit::{Frame, IQ, Primitive, Resources};
use crate::{Draw, geometry::metres};
use mmorpg_client_model::interaction::Cue;

/// A ready interaction's ring: a pale cool white, unlike the gold selection disc.
const READY: u32 = 0xdde9f7;
/// A blocked interaction's ring (a drawn weapon): muted grey.
const BLOCKED: u32 = 0x8b9098;
/// The ring's band, metres.
const BAND: f64 = 0.06;
/// How far a unit's ring reaches past its body, beyond the selection disc's 0.35 m.
pub const UNIT_MARGIN: f64 = 0.5;
/// Lift above the anchor against depth fighting with the ground.
const LIFT: f64 = 0.03;

/// The draw id of the cue's ring; one per frame at most.
pub const DRAW_ID: &str = "interaction-cue";

/// The ring of `cue` with outer radius `radius` metres on the ground at `at` (metres).
pub fn ring(resources: &mut Resources, cue: Cue, at: [f64; 3], radius: f64) -> Draw {
    // Whole centimetres keep the cached ring meshes few.
    let radius = (radius * 100.).round() / 100.;
    let mut ring = resources.primitive(
        DRAW_ID.to_owned(),
        Primitive::Ring(radius.max(BAND * 2.), BAND),
        if cue.blocked { BLOCKED } else { READY },
        Frame {
            p: [at[0], at[1] + LIFT, at[2]],
            q: IQ,
        },
    );
    ring.material.unlit = true;
    ring.material.double_sided = true;
    ring.material.opacity = if cue.blocked { 0.45 } else { 0.7 };
    ring
}

/// A spot ring's radius in metres from the cue's radius in units.
#[must_use]
pub const fn spot_radius(radius: i32) -> f64 {
    metres(radius)
}
