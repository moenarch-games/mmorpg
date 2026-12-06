//! Weapon-traced strike coverage (#1315): a basic strike covers a body its weapon's slash
//! passes within the weapon's thickness of, so positioning matters while a near miss by a
//! blade's width still lands.
//!
//! - **The slash.** [`strike_trace`] lists, per strike, the striking weapon's segment (grip end
//!   to far end, a fist's knuckles, or one joint) every 1/120 s over its active frames around
//!   the contact, in the striker's frame: feet at the origin, facing +Z, and +X yaw 0's +X, in
//!   units. Successive segments lie closer than the thickness, so together they sweep the
//!   slash's surface. It is measured from the shipped clip by the native client, like
//!   [`crate::melee::blade_sweep`].
//! - **The aim.** The clips swing at a standing human's chest height, so a strike aims high or
//!   low at what it strikes: [`aim_pitch`] turns the upper body about its pivot (`spine_01` at
//!   the contact frame) so the tip at contact meets the body's height, at most
//!   [`MAX_AIM_DOWN`] down and [`MAX_AIM_UP`] up. The zone aims each body's test at that body;
//!   both clients bend the drawn swing the same way toward the unit they show it striking.
//! - **The test.** [`trace_covers`]: a segment, pitched by the aim, turned to the facing and
//!   stretched by an item trait's reach and arc, passes within the thickness of the body's box.
//! - **The timing (#1603).** Frame `i` of a slash is the blade `i - CONTACT_FRAME` 120ths of a
//!   second from its contact: [`CONTACT_FRAME`] frames of the blade coming in (the last four
//!   ticks), the contact frame, then [`FOLLOW_THROUGH_FRAMES`] of its follow-through (the next two
//!   ticks). The clients fit the clip's contact frame to the authoritative contact tick, so the
//!   drawn blade is on the contact frame then. [`swept_frames`] says how many frames the blade
//!   has passed a number of ticks before its contact, for a view that follows the cut tick by
//!   tick.
//! - **First contact (#1618).** A game tests each tick only the frames the blade newly passes
//!   that tick ([`tick_frames`]) against the bodies where they stand that tick, and a body takes
//!   the blow on the first tick the blade meets it, once per strike. The contact tick also
//!   tests the follow-through, so a blow lands at most two ticks early, never after the blade
//!   has passed.
//!
//! Pure integer geometry; target filtering and line of sight stay with each game.

use sim_foundation::physics::Vec3i;
use sim_foundation::trig;

pub use crate::melee::strike_trace;

/// One frame of a slash: the weapon's grip end `[x, y, z]` and far end `[x, y, z]` in the
/// striker's frame, in units.
pub type TraceSegment = [i16; 6];

/// Where one strike carries its weapon around its contact (#1315).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StrikeTrace {
    /// The upper body's pivot at the contact frame: height above the feet and distance ahead.
    pub pivot: [i16; 2],
    /// The weapon's tip at the contact frame: height above the feet and distance ahead.
    pub focus: [i16; 2],
    /// How far from a segment the slash reaches, in units: the weapon's forgiving thickness.
    pub radius: i16,
    /// The weapon's segment each 1/120 s, in order.
    pub segments: &'static [TraceSegment],
}

impl StrikeTrace {
    #[must_use]
    pub const fn new(
        pivot: [i16; 2],
        focus: [i16; 2],
        radius: i16,
        segments: &'static [TraceSegment],
    ) -> Self {
        Self {
            pivot,
            focus,
            radius,
            segments,
        }
    }
}

/// Frames of a slash per second: one every 1/120 s, two a 60 Hz tick.
pub const FRAMES_PER_SECOND: u16 = 120;
/// Frames of a slash per zone tick.
pub const FRAMES_PER_TICK: u16 = FRAMES_PER_SECOND / 60;
/// The index of a slash's contact frame: the blade where the clip's contact frame puts it, after
/// this many frames of its approach (#1603).
pub const CONTACT_FRAME: usize = 8;
/// A slash's frames after its contact frame: the follow-through its contact also counts.
pub const FOLLOW_THROUGH_FRAMES: usize = 4;
/// Every slash's frames: the approach, the contact frame and the follow-through.
pub const SLASH_FRAMES: usize = CONTACT_FRAME + 1 + FOLLOW_THROUGH_FRAMES;

/// How many of a slash's frames, from its first, the blade has passed `ticks_to_contact` ticks
/// before its contact (#1603): none before its approach begins, then two a tick, up to and
/// including the contact frame at the contact. The contact itself tests all [`SLASH_FRAMES`].
#[must_use]
pub const fn swept_frames(ticks_to_contact: u16) -> usize {
    let ahead = ticks_to_contact as usize * FRAMES_PER_TICK as usize;
    (CONTACT_FRAME + 1).saturating_sub(ahead)
}

/// The frames a strike tests on the tick `ticks_to_contact` ticks before its contact, its
/// countdown having begun at `countdown` (#1618): those the blade passes that tick, every frame
/// up to there on its first tick (a wind-up shorter than the approach), and at the contact
/// the rest, its follow-through included. Successive ticks' frames follow one another without
/// a gap or an overlap, and together they are every frame once.
#[must_use]
pub const fn tick_frames(ticks_to_contact: u16, countdown: u16) -> std::ops::Range<usize> {
    let start = if ticks_to_contact.saturating_add(1) >= countdown {
        0
    } else {
        swept_frames(ticks_to_contact + 1)
    };
    let end = if ticks_to_contact == 0 {
        SLASH_FRAMES
    } else {
        swept_frames(ticks_to_contact)
    };
    start..end
}

/// The furthest a strike aims down: 75°, a stoop, so even a jab reaches a critter at the feet.
pub const MAX_AIM_DOWN: i16 = (75 * 65_536 / 360) as i16;
/// The furthest a strike aims up: 30°.
pub const MAX_AIM_UP: i16 = (30 * 65_536 / 360) as i16;
/// `aim` within the bounds a strike aims: [`MAX_AIM_DOWN`] down to [`MAX_AIM_UP`] up (#1319).
#[must_use]
pub const fn clamp_aim(aim: i16) -> i16 {
    if aim < -MAX_AIM_DOWN {
        -MAX_AIM_DOWN
    } else if aim > MAX_AIM_UP {
        MAX_AIM_UP
    } else {
        aim
    }
}

/// How far inside a body's vertical extent the aim puts the tip, at most.
const AIM_INSET_UNITS: i32 = 20;

/// The pitch (yaw units, positive up) that brings `trace`'s tip at contact to a body spanning
/// `low..=high` above the striker's feet: none when the tip already passes through it.
#[must_use]
pub fn aim_pitch(trace: &StrikeTrace, low: i32, high: i32) -> i16 {
    let [pivot_y, pivot_z] = trace.pivot.map(i32::from);
    let [focus_y, focus_z] = trace.focus.map(i32::from);
    let inset = ((high - low) / 4).clamp(0, AIM_INSET_UNITS);
    let wanted = focus_y.clamp(low + inset, (high - inset).max(low + inset));
    let (dy, dz) = (focus_y - pivot_y, focus_z - pivot_z);
    if wanted == focus_y || dz <= 0 {
        return 0;
    }
    let radius = trig::xz_length(dy, dz) as i64;
    let rise = i64::from(wanted - pivot_y).clamp(-radius, radius);
    let ahead = (radius * radius - rise * rise).isqrt();
    // Both fit i32: at most the radius, the length of two differences of i16s.
    #[allow(clippy::cast_possible_truncation)]
    let (Some(from), Some(to)) = (
        trig::yaw_from_vector(dy, dz),
        trig::yaw_from_vector(rise as i32, ahead as i32),
    ) else {
        return 0;
    };
    #[allow(clippy::cast_possible_wrap)]
    let turn = to.wrapping_sub(from) as i16;
    turn.clamp(-MAX_AIM_DOWN, MAX_AIM_UP)
}

/// An item trait's stretch of a trace (#1249's traits): its reach and its arc, in permille.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TraceScale {
    /// Of the segments' distance from the striker's vertical axis.
    pub reach_permille: i32,
    /// Of the thickness.
    pub radius_permille: i32,
}

impl TraceScale {
    pub const ONE: Self = Self {
        reach_permille: 1_000,
        radius_permille: 1_000,
    };
}

/// A trace placed in the world: its segments' ends and its thickness, in units.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PlacedTrace {
    pub segments: Vec<[[i32; 3]; 2]>,
    pub radius: i32,
}

/// `trace` in the world for a striker with its feet at `feet`, facing `facing`, aimed `pitch`
/// and stretched by `scale`.
#[must_use]
pub fn place(
    feet: Vec3i,
    facing: u16,
    trace: &StrikeTrace,
    pitch: i16,
    scale: TraceScale,
) -> PlacedTrace {
    #[allow(clippy::cast_sign_loss)]
    let pitch = pitch as u16;
    let (sin_pitch, cos_pitch) = (i64::from(trig::sin(pitch)), i64::from(trig::cos(pitch)));
    let (sin_yaw, cos_yaw) = trig::direction(facing);
    let (sin_yaw, cos_yaw) = (i64::from(sin_yaw), i64::from(cos_yaw));
    let one = i64::from(trig::TRIG_ONE);
    let [pivot_y, pivot_z] = trace.pivot.map(i64::from);
    let point = |x: i16, y: i16, z: i16| {
        let (x, y, z) = (i64::from(x), i64::from(y) - pivot_y, i64::from(z) - pivot_z);
        // Pitched about the pivot, up toward +Y for a positive pitch.
        let pitched_y = pivot_y + (z * sin_pitch + y * cos_pitch) / one;
        let pitched_z = pivot_z + (z * cos_pitch - y * sin_pitch) / one;
        let stretch = |axis: i64| axis * i64::from(scale.reach_permille) / 1_000;
        let (x, z) = (stretch(x), stretch(pitched_z));
        // Turned to the facing: +Z to `direction(facing)`.
        let world_x = (x * cos_yaw + z * sin_yaw) / one;
        let world_z = (z * cos_yaw - x * sin_yaw) / one;
        // Every term is a few metres in units, far inside i32.
        #[allow(clippy::cast_possible_truncation)]
        [
            feet.x + world_x as i32,
            feet.y + pitched_y as i32,
            feet.z + world_z as i32,
        ]
    };
    PlacedTrace {
        segments: trace
            .segments
            .iter()
            .map(|&[gx, gy, gz, tx, ty, tz]| [point(gx, gy, gz), point(tx, ty, tz)])
            .collect(),
        radius: i32::from(trace.radius) * scale.radius_permille / 1_000,
    }
}

/// The squared distance from `point` to the box `centre ± half`.
fn box_distance_squared(point: [i64; 3], centre: [i32; 3], half: [i32; 3]) -> i64 {
    (0..3)
        .map(|axis| {
            let gap =
                ((point[axis] - i64::from(centre[axis])).abs() - i64::from(half[axis])).max(0);
            gap * gap
        })
        .sum()
}

/// Steps of the search along a segment for its nearest point to a box.
const SEARCH_STEPS: i64 = 1_024;

/// The squared distance from the segment `ends` to the box `centre ± half`: the distance along
/// a segment is convex, so a ternary search over [`SEARCH_STEPS`] finds its minimum.
fn segment_distance_squared(ends: [[i32; 3]; 2], centre: [i32; 3], half: [i32; 3]) -> i64 {
    let [a, b] = ends.map(|end| end.map(i64::from));
    let at = |step: i64| {
        let point = [0, 1, 2].map(|axis| a[axis] + (b[axis] - a[axis]) * step / SEARCH_STEPS);
        box_distance_squared(point, centre, half)
    };
    let (mut low, mut high) = (0, SEARCH_STEPS);
    while high - low > 2 {
        let (left, right) = (low + (high - low) / 3, high - (high - low) / 3);
        if at(left) <= at(right) {
            high = right;
        } else {
            low = left;
        }
    }
    (low..=high).map(at).min().unwrap_or(i64::MAX)
}

impl PlacedTrace {
    /// Whether the slash passes within its thickness of the box `centre ± half`.
    #[must_use]
    pub fn covers(&self, centre: Vec3i, half: Vec3i) -> bool {
        let (centre, half) = ([centre.x, centre.y, centre.z], [half.x, half.y, half.z]);
        let reach = i64::from(self.radius).pow(2);
        self.segments
            .iter()
            .any(|&ends| segment_distance_squared(ends, centre, half) <= reach)
    }
}

/// Whether `trace`, placed as [`place`] places it, covers the box `target_center ±
/// target_half`.
#[must_use]
pub fn trace_covers(
    feet: Vec3i,
    facing: u16,
    trace: &StrikeTrace,
    pitch: i16,
    scale: TraceScale,
    target_center: Vec3i,
    target_half: Vec3i,
) -> bool {
    place(feet, facing, trace, pitch, scale).covers(target_center, target_half)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level slash ahead at 1.2 m height, from 0.5 m to 1 m out.
    const TRACE: StrikeTrace =
        StrikeTrace::new([100, 0], [120, 100], 20, &[[0, 120, 50, 0, 120, 100]]);
    const HALF: Vec3i = Vec3i::new(30, 30, 30);

    fn covers(facing: u16, pitch: i16, at: [i32; 3], half: Vec3i) -> bool {
        trace_covers(
            Vec3i::ZERO,
            facing,
            &TRACE,
            pitch,
            TraceScale::ONE,
            Vec3i::new(at[0], at[1], at[2]),
            half,
        )
    }

    #[test]
    fn a_slash_covers_a_box_within_its_thickness_and_turns_with_the_facing() {
        assert!(covers(0, 0, [0, 120, 140], HALF));
        assert!(
            covers(0, 0, [45, 120, 70], HALF),
            "beside the blade, within its thickness"
        );
        assert!(!covers(0, 0, [0, 120, 160], HALF), "past its reach");
        assert!(!covers(0, 0, [0, 30, 100], HALF), "below it");
        assert!(
            covers(16_384, 0, [140, 120, 0], HALF),
            "turned a quarter, ahead is +X"
        );
        assert!(!covers(16_384, 0, [0, 120, 140], HALF));
    }

    #[test]
    fn the_blade_sweeps_two_frames_a_tick_up_to_its_contact_frame() {
        assert_eq!(SLASH_FRAMES, 13);
        assert_eq!(swept_frames(9), 0, "before its approach");
        assert_eq!(swept_frames(5), 0);
        assert_eq!(swept_frames(4), 1, "the approach's first frame");
        assert_eq!(swept_frames(1), 7);
        assert_eq!(
            swept_frames(0),
            CONTACT_FRAME + 1,
            "through the contact frame"
        );
    }

    /// Each tick of a strike tests the frames its blade newly passes (#1618): two a tick through
    /// the approach, the contact frame's pair and the follow-through at the contact, every frame
    /// exactly once however short the wind-up.
    #[test]
    fn each_tick_tests_the_frames_its_blade_newly_passes() {
        assert_eq!(tick_frames(5, 20), 0..0, "before its approach");
        assert_eq!(tick_frames(4, 20), 0..1);
        assert_eq!(tick_frames(3, 20), 1..3);
        assert_eq!(tick_frames(1, 20), 5..7);
        assert_eq!(tick_frames(0, 20), 7..SLASH_FRAMES);
        for countdown in 1..=20 {
            let mut next = 0;
            for ticks in (0..countdown).rev() {
                let frames = tick_frames(ticks, countdown);
                assert_eq!(frames.start, next, "countdown {countdown}, tick {ticks}");
                next = frames.end.max(next);
            }
            assert_eq!(next, SLASH_FRAMES, "countdown {countdown}");
        }
    }

    /// Every family's slash (#1603) is its weapon's path around the contact frame: thirteen
    /// frames, the tip at the contact frame its focus, and every frame inside the blade sweep
    /// its strike's reach, half width and height are placed by (#1249), so the reach, arc and
    /// band a strike is aimed and broad-phased with cover the cut it lands.
    #[test]
    fn every_family_slash_lies_inside_its_reach_band_and_arc() {
        use crate::melee::{
            FamilyMelee, StrikeVariant, TARGET_RADIUS_UNITS, WeaponFamily, blade_sweep,
        };
        for family in WeaponFamily::ALL {
            for variant in StrikeVariant::ALL {
                let trace = strike_trace(family, variant);
                let sweep = blade_sweep(family, variant);
                let label = format!("{family:?} {variant:?}");
                assert_eq!(trace.segments.len(), SLASH_FRAMES, "{label}");
                let contact = trace.segments[CONTACT_FRAME];
                assert_eq!(trace.focus, [contact[4], contact[5]], "{label}");
                let reach = FamilyMelee::of(family).strike(variant).reach_units;
                for (frame, segment) in trace.segments.iter().enumerate() {
                    let [x, y, z] = [segment[3], segment[4], segment[5]].map(f64::from);
                    let out = x.hypot(z);
                    // Each table rounds its own metres to whole units.
                    assert!(
                        out <= f64::from(sweep.tip_units) + 2.,
                        "{label} {frame}: {out}"
                    );
                    assert!(
                        out + f64::from(TARGET_RADIUS_UNITS) <= f64::from(reach) + 2.,
                        "{label} {frame}"
                    );
                    assert!(
                        (f64::from(sweep.low_units) - 2.0..=f64::from(sweep.high_units) + 2.)
                            .contains(&y),
                        "{label} {frame}: {y} outside {}..{}",
                        sweep.low_units,
                        sweep.high_units
                    );
                    if z > 0. && out >= f64::from(sweep.tip_units) / 2. {
                        let degrees = x.atan2(z).to_degrees().abs();
                        assert!(
                            degrees <= f64::from(sweep.half_arc_degrees) + 2.,
                            "{label} {frame}: {degrees}°"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_strike_aims_down_at_a_low_body_and_not_at_one_it_passes_through() {
        assert_eq!(aim_pitch(&TRACE, 0, 180), 0);
        let down = aim_pitch(&TRACE, 0, 40);
        assert!(down < 0, "{down}");
        let low = Vec3i::new(30, 20, 30);
        assert!(!covers(0, 0, [0, 20, 95], low));
        assert!(covers(0, down, [0, 20, 95], low));
        assert!(aim_pitch(&TRACE, 300, 400) > 0);
        assert_eq!(aim_pitch(&TRACE, -900, -800), -MAX_AIM_DOWN, "bounded");
    }
}
