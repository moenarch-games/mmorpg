//! The slash trail (#1802): the blade's measured path drawn where the zone tests it.
//!
//! Every sword trail is the zone's own placed slash ([`mmorpg_core::trace::place`] of the trace
//! the strike table's clip measured, #1249/#1315): the blade's segment every 1/120 s, joined
//! into a ribbon behind the blade as it passes, so the trail is the sweep is the hit. A timed
//! directed swing (#679) keeps only its clock here; its clip (the one the strike table names for
//! its aim) carries the arm, with no procedural arm layer over it.
use mmorpg_core::{
    StrikeAim, UNITS_PER_METRE,
    physics::Vec3i,
    trace::{CONTACT_FRAME, FRAMES_PER_SECOND, PlacedTrace, StrikeTrace, TraceScale, place},
};

use super::kit::Q;
use crate::geometry::{Geometry, V, dot, norm};

/// How long a slash's afterimage lingers behind the blade, in seconds.
pub const TRAIL_SECONDS: f64 = 0.1;

/// An accepted timed swing. Its clock, heading and aim come from `SwingBegan`, never local
/// input.
#[derive(Clone, Copy, Debug)]
pub struct Swing {
    pub aim: StrikeAim,
    pub facing: u16,
    pub began: f64,
    pub startup: f64,
    pub active: f64,
    /// Seconds from `began` to the zone's contact tick ([`mmorpg_core::swing_contact_ticks`]).
    pub contact: f64,
}

impl Swing {
    pub fn yaw(self) -> f64 {
        f64::from(self.facing) / 65536. * std::f64::consts::TAU
    }

    pub fn until(self) -> f64 {
        self.began + self.startup + self.active + 0.25
    }

    /// The swing's trail at `now` for a striker standing on `feet` (metres), aimed `pitch`
    /// (the zone's aim at what it struck, or level).
    pub fn trail(self, id: &str, feet: V, pitch: i16, now: f64) -> Option<crate::Draw> {
        let trace = striking(self.aim);
        let contact = self.began + self.contact;
        trail(
            id,
            &trace,
            (feet, self.facing, pitch),
            contact,
            now,
            0xc4dcff,
        )
    }
}

/// The directed strike toward `aim`'s measured slash, cut to the frames it strikes with
/// ([`mmorpg_core::DIRECTED_FRAMES`]): its trail is the zone's sweep.
#[must_use]
pub fn striking(aim: StrikeAim) -> StrikeTrace {
    let trace = mmorpg_core::directed_trace(mmorpg_core::strike_cell(aim));
    let frames = trace.segments.len().min(mmorpg_core::DIRECTED_FRAMES);
    StrikeTrace {
        segments: &trace.segments[..frames],
        ..trace
    }
}

/// The trail of `trace` at `now` for a striker standing on `feet` (metres) facing `facing`
/// and aimed `pitch`, whose contact frame is drawn at `contact` seconds: the frames the blade
/// has passed in the last [`TRAIL_SECONDS`], fading after its last frame. `None` before the
/// blade comes in or once it has faded.
pub fn trail(
    id: &str,
    trace: &StrikeTrace,
    (feet, facing, pitch): (V, u16, i16),
    contact: f64,
    now: f64,
    colour: u32,
) -> Option<crate::Draw> {
    let frame_seconds = 1. / f64::from(FRAMES_PER_SECOND);
    let at = |frame: usize| contact + (frame as f64 - CONTACT_FRAME as f64) * frame_seconds;
    let last = trace.segments.len().checked_sub(1)?;
    let passed = (0..=last).filter(|&frame| at(frame) <= now).count();
    if passed < 2 {
        return None;
    }
    let newest = passed - 1;
    let fade = (1. - (now - at(last)).max(0.) / TRAIL_SECONDS).clamp(0., 1.);
    let oldest = (0..=newest)
        .find(|&frame| now - at(frame) <= TRAIL_SECONDS + frame_seconds)
        .unwrap_or(newest)
        .min(newest - 1);
    if fade <= 0. {
        return None;
    }
    let placed = placed(trace, feet, facing, pitch);
    let geometry = ribbon(&placed, oldest..newest + 1);
    Some(crate::Draw {
        id: format!("{id}-slash-trail"),
        resource_key: format!(
            "slash-trail:{id}:{oldest}:{newest}:{:x}:{:x}",
            contact.to_bits(),
            now.to_bits()
        ),
        geometry: std::sync::Arc::new(geometry),
        model: super::kit::model(
            super::kit::Frame {
                p: [0.; 3],
                q: super::kit::IQ,
            },
            [1.; 3],
        ),
        material: crate::Material {
            color: crate::colour::rgb(colour),
            emissive: [0.35, 0.4, 0.5],
            opacity: (0.55 * fade) as f32,
            unlit: true,
            double_sided: true,
            ground: None,
            water: None,
        },
    })
}

/// `trace` placed in the world as the zone places it (#1315), for a striker standing on `feet`
/// (metres).
#[must_use]
pub fn placed(trace: &StrikeTrace, feet: V, facing: u16, pitch: i16) -> PlacedTrace {
    #[allow(clippy::cast_possible_truncation)]
    let units = |metres: f64| (metres * f64::from(UNITS_PER_METRE)).round() as i32;
    place(
        Vec3i::new(units(feet[0]), units(feet[1]), units(feet[2])),
        facing,
        trace,
        pitch,
        TraceScale::ONE,
    )
}

/// The blade's surface over `frames` of a placed slash, in metres: a quad from each frame's
/// segment to the next one's.
#[must_use]
pub fn ribbon(placed: &PlacedTrace, frames: std::ops::Range<usize>) -> Geometry {
    let metres = |p: [i32; 3]| p.map(|v| f64::from(v) / f64::from(UNITS_PER_METRE));
    let mut geometry = Geometry::default();
    let frames = frames.start.min(placed.segments.len())..frames.end.min(placed.segments.len());
    let segments = &placed.segments[frames];
    let apart = |a: [i32; 3], b: [i32; 3]| {
        a.iter()
            .zip(b)
            .map(|(&a, b)| (i64::from(a) - i64::from(b)).pow(2))
            .sum::<i64>()
    };
    for pair in segments.windows(2) {
        let [[a0, a1], [b0, b1]] = [pair[0], pair[1]];
        // The measurement orders each frame's ends by their distance from the body's axis, which
        // can swap between frames of a raised blade: join like ends so the ribbon never twists.
        let [b0, b1] = if apart(a0, b1) + apart(a1, b0) < apart(a0, b0) + apart(a1, b1) {
            [b1, b0]
        } else {
            [b0, b1]
        };
        geometry.face(&[metres(a0), metres(a1), metres(b1), metres(b0)]);
    }
    geometry
}

/// The blade's point at the contact frame and its direction of travel through it, in metres
/// and as a unit vector: where an impact flashes and which way its sparks fly.
#[must_use]
pub fn contact_point(placed: &PlacedTrace) -> Option<(V, V)> {
    let metres = |p: [i32; 3]| p.map(|v| f64::from(v) / f64::from(UNITS_PER_METRE));
    let [_, tip] = *placed.segments.get(CONTACT_FRAME)?;
    let [_, before] = *placed.segments.get(CONTACT_FRAME.checked_sub(2)?)?;
    let travel = [0, 1, 2].map(|axis| f64::from(tip[axis] - before[axis]));
    Some((metres(tip), norm(travel)))
}

pub(super) fn conjugate([x, y, z, w]: Q) -> Q {
    [-x, -y, -z, w]
}

pub(super) fn between(a: V, b: V) -> Q {
    let (a, b) = (norm(a), norm(b));
    let q = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
        1. + dot(a, b),
    ];
    let n = q.iter().map(|v| v * v).sum::<f64>();
    if n < 1e-12 {
        let axis = if a[0].abs() < 0.9 {
            [0., a[2], -a[1]]
        } else {
            [-a[2], 0., a[0]]
        };
        let [x, y, z] = norm(axis);
        return [x, y, z, 0.];
    }
    q.map(|v| v / n.sqrt())
}

pub(super) fn blend(a: Q, b: Q, weight: f64) -> Q {
    let sign = if a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>() < 0. {
        -1.
    } else {
        1.
    };
    let q: Q = std::array::from_fn(|i| a[i] + (b[i] * sign - a[i]) * weight);
    let n = q.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
    q.map(|v| v / n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{StrikeHeight, StrikeSide};

    #[test]
    fn the_trail_is_the_zones_slash() {
        // An overhead (#1802): the trail runs top to bottom, never flat across.
        let aim = StrikeAim::new(StrikeSide::Centre, StrikeHeight::High);
        let swing = Swing {
            aim,
            facing: 0,
            began: 0.,
            startup: 0.25,
            active: 0.1,
            contact: 0.3,
        };
        assert!(swing.trail("test", [0.; 3], 0, 0.2).is_none());
        let draw = swing
            .trail("test", [0.; 3], 0, 0.3)
            .expect("a trail at contact");
        let trace = mmorpg_core::directed_trace(mmorpg_core::strike_cell(aim));
        let zone = placed(&trace, [0.; 3], 0, 0);
        // Every vertex is one of the zone's placed segment ends.
        for p in &draw.geometry.p {
            assert!(
                zone.segments.iter().flatten().any(|end| {
                    end.iter()
                        .zip(p)
                        .all(|(&u, &m)| (f64::from(u) / 100. - m).abs() < 1e-9)
                }),
                "{p:?}"
            );
        }
        assert!(swing.trail("test", [0.; 3], 0, 0.6).is_none());
    }
}
