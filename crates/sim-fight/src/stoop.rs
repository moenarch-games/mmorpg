//! How a strike follows the look and the body it is aimed at, up and down.
//!
//! A stoop is one angle, positive down, added to what the move itself does. Down, its first part
//! bows the body about its hips. Past [`CROUCH_FROM`] a posed body also bends its knees over feet
//! that stay planted, and past [`MOST_CROUCH`] its arm drops, so a short blade or a fist comes
//! down to a rat at the feet without folding the body double. A sampled take has its own legs, so
//! it only bows. Up, the body leans back as far as [`MOST_BACK`], and the striking arm rises the
//! rest of the way.
//!
//! [`toward`] finds the stoop that carries a move's own cut through a body when the move begins,
//! and [`follow`] bends it after that body until the cut is over.

use crate::figure::{
    self, Channels, Limb, Lines, REFERENCE_HEIGHT, Stand, V, add, channel, scaled, sub,
};
use crate::rules::{Feel, Kit, Move};
use crate::sweep::segment_gap;

/// The furthest a body leans back, and the furthest a strike stoops, up and down, in degrees.
const MOST_BACK: f32 = -20.0;
const MOST_UP: f32 = -80.0;
const MOST_DOWN: f32 = 140.0;
/// The deepest a posed body crouches, in degrees.
const MOST_CROUCH: f32 = 100.0;
/// The furthest a sampled take bows, or any body whose aim line stays above the ground, in degrees.
const MOST_BOW: f32 = 65.0;
/// How high a strike raises its arm at most, in degrees from hanging: just past overhead.
const MOST_RAISED: f32 = 185.0;
/// A stoop deeper than this goes partly into the knees.
const CROUCH_FROM: f32 = 30.0;
/// The share of the stoop past [`CROUCH_FROM`] that still bows the body.
const BOW_SHARE: f32 = 0.8;
/// How far the hips come down at the deepest stoop, in shares of the body's height.
const DEEPEST: f32 = 0.22;
/// The stoops tried, in degrees apart: first all of them, then around the best
/// where none passes through.
const COARSE: f32 = 10.0;
const FINE: f32 = 2.5;
/// How far a strike in progress bends or straightens in a tick to follow a body that moves, in
/// degrees.
const FOLLOW: f32 = 6.0;
/// A strike that stays this far from its mark at its best, in metres, has no way to it and keeps
/// to the look.
const BESIDE: f32 = 0.2;
/// What a degree away from the look costs, in metres of a miss: nobody folds double for a hair's
/// breadth.
const STRAY: f32 = 0.0007;
/// The points looked at between one tick and the next, on the straight way between them.
const BETWEEN: u8 = 4;

/// The two shins among a body's capsules, whose far ends are its feet.
const SHINS: [usize; 2] = [7, 9];
/// How far off the ground the lower foot may come, in metres: a sampled take raises its heels.
const LIFT: f32 = 0.05;

/// How far a stoop of `degrees` bows a posed body, in degrees, and how far its hips come
/// down, in shares of its height.
pub(crate) fn split(degrees: f32) -> (f32, f32) {
    let past = (degrees - CROUCH_FROM).max(0.0);
    (
        degrees - past * (1.0 - BOW_SHARE),
        DEEPEST * (past / (MOST_CROUCH - CROUCH_FROM)).min(1.0),
    )
}

/// How far a stoop of `degrees` leans the body, and how far past that its striking arm rises:
/// nobody bends back further than [`MOST_BACK`], so a strike higher up lifts the arm, and one
/// lower than the deepest crouch drops it.
pub(crate) fn rise(degrees: f32) -> (f32, f32) {
    let lean = degrees.clamp(MOST_BACK, MOST_CROUCH);
    (lean, lean - degrees)
}

/// Lifts the striking arm of `limb` by `degrees` on top of what the pose has.
pub(crate) fn lift(pose: &mut Channels, limb: Limb, degrees: f32) {
    let (main, off) = match limb {
        Limb::OffArm | Limb::OffWeapon => (false, true),
        Limb::Both => (true, true),
        _ => (true, false),
    };
    for (arm, strikes) in [(channel::MAIN_ARM, main), (channel::OFF_ARM, off)] {
        if strikes {
            pose[arm] = (pose[arm] + degrees).min(MOST_RAISED.max(pose[arm]));
        }
    }
}

/// The stoop of a strike whose aim line stays above the ground over the move's `reach`, in
/// degrees: the angle from the eyes to where the line passes there. Heights are above the feet.
#[must_use]
pub fn along(feel: &Feel, eyes: f32, height: f32, reach: f32) -> f32 {
    let degrees = libm::atan2f(eyes - height, reach).to_degrees();
    degrees.clamp(MOST_BACK, MOST_BOW) * f32::from(feel.strike_pitch_percent) / 100.0
}

/// What a strike is aimed at, in metres on a body of [`REFERENCE_HEIGHT`] that faces it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// How far ahead of the feet it stands.
    pub ahead: f32,
    /// From how low to how high above the feet the strike may pass.
    pub heights: [f32; 2],
    /// How near the motion's step brings the feet to it.
    pub stop: f32,
}

/// How near `mv`'s cut comes to `mark` on a body that stoops `degrees`, in metres past the
/// weapon's own thickness, from `at` ticks into the motion on. Within the weapon's thickness
/// every stoop is as good as another.
fn gap(kit: &Kit, mv: &Move, mark: &Mark, at: u16, degrees: f32) -> f32 {
    let Some(cut) = mv.motion.cut else { return 0.0 };
    let gear = &kit.weapon.gear;
    let stand = Stand::new([0.0; 3], [0.0, 1.0], REFERENCE_HEIGHT);
    let room = (mark.ahead - mark.stop).max(0.0);
    let travel = |tick: u16| match mv.motion.clip {
        Some(clip) => (0..tick).map(|t| clip.travel(t)).sum::<f32>(),
        None => mv.motion.step * f32::from(tick.min(cut.to)) / f32::from(cut.to),
    };
    let done = travel(at);
    let (mut nearest, mut lifted) = (f32::INFINITY, 0.0_f32);
    let mut before: Option<Lines> = None;
    for tick in cut.from.max(at)..=cut.to {
        let degrees = degrees * crate::fighter::dip_share(&mv.motion, f32::from(tick));
        let parts = if let Some(clip) = mv.motion.clip {
            clip.parts(tick, 0.0, degrees, &stand, gear)
        } else {
            let mut pose = mv.motion.pose(&kit.stance, f32::from(tick));
            let (bow, up) = rise(degrees);
            let (bow, drop) = split(bow);
            pose[channel::LEAN] += bow;
            lift(&mut pose, cut.limb, up);
            figure::crouch(&mut pose, drop);
            figure::parts(&pose, &stand, gear)
        };
        let away = mark.ahead - (travel(tick) - done).min(room);
        let aimed: [V; 2] = mark.heights.map(|height| [0.0, height, away]);
        // The body stands on its lowest point: a hand dug into the ground would lift the feet
        // off it.
        let feet = SHINS.map(|shin| parts.capsules[shin].b[1] - parts.capsules[shin].r);
        lifted = lifted.max(feet[0].min(feet[1]));
        let lines = parts.limb(cut.limb);
        for (index, &to) in lines.iter().enumerate() {
            let from = before.as_ref().map_or(to, |lines| lines[index]);
            for part in 1..=BETWEEN {
                let share = f32::from(part) / f32::from(BETWEEN);
                let line = [0, 1].map(|end| add(from[end], scaled(sub(to[end], from[end]), share)));
                nearest = nearest.min(segment_gap(line, aimed).distance);
            }
        }
        before = Some(lines);
    }
    (nearest - gear.thick * 0.5).max(0.0) + (lifted - LIFT).max(0.0)
}

/// The furthest down `mv` may stoop: a sampled take only bows.
fn deepest(mv: &Move) -> f32 {
    if mv.motion.clip.is_some() {
        MOST_BOW
    } else {
        MOST_DOWN
    }
}

/// The stoop that carries `mv`'s cut through `mark`, in degrees: the one nearest the `look`'s own
/// that passes within the weapon's own thickness, else the one that comes nearest, or the look's
/// own where the move cannot get there at all. Zero for a move that does not cut.
#[must_use]
pub fn toward(kit: &Kit, mv: &Move, mark: &Mark, look: f32) -> f32 {
    if mv.motion.cut.is_none() {
        return 0.0;
    }
    let most = deepest(mv);
    let look = look.clamp(MOST_UP, most);
    let gap = |degrees: f32| gap(kit, mv, mark, 0, degrees) + (degrees - look).abs() * STRAY;
    // From the look outwards, so of equals the stoop nearest it wins.
    let better = |best: (f32, f32), degrees: f32| {
        let degrees = degrees.clamp(MOST_UP, most);
        let found = (gap(degrees), degrees);
        let nearer = (degrees - look).abs() < (best.1 - look).abs();
        if found.0 < best.0 - 1e-4 || (found.0 < best.0 + 1e-4 && nearer) {
            found
        } else {
            best
        }
    };
    let mut best = (gap(look), look);
    let mut apart = COARSE;
    while best.0 > apart * STRAY && apart <= MOST_DOWN - MOST_UP {
        for degrees in [look + apart, look - apart] {
            if (MOST_UP..=most).contains(&degrees) {
                best = better(best, degrees);
            }
        }
        apart += COARSE;
    }
    // One that passes through needs no finer look.
    let about = best.1;
    if best.0 > (about - look).abs() * STRAY {
        for step in [-3.0, -2.0, -1.0, 1.0, 2.0, 3.0] {
            best = better(best, about + step * FINE);
        }
    }
    let beside = best.0 - (best.1 - look).abs() * STRAY;
    if beside > BESIDE { look } else { best.1 }
}

/// The stoop a tick later, `at` ticks into `mv` with a `stoop` so far: a little nearer to what the
/// cut still to come needs as the body at `mark` moves, which is where it stands now, or back to
/// the `look` where it got out of the cut's way.
#[must_use]
pub fn follow(kit: &Kit, mv: &Move, mark: &Mark, look: f32, (at, stoop): (u16, f32)) -> f32 {
    if mv.motion.cut.is_none_or(|cut| at >= cut.to) {
        return stoop;
    }
    let gap = |degrees: f32| gap(kit, mv, mark, at, degrees);
    let mut best = (gap(stoop), stoop);
    if best.0 > 0.0 {
        for apart in [FOLLOW, 5.0 * FOLLOW, 10.0 * FOLLOW] {
            for degrees in [stoop + apart, stoop - apart] {
                let degrees = degrees.clamp(MOST_UP, deepest(mv));
                let found = gap(degrees);
                if found < best.0 - 1e-4 {
                    best = (found, degrees);
                }
            }
        }
    }
    let goal = if best.0 > BESIDE { look } else { best.1 };
    stoop + (goal - stoop).clamp(-FOLLOW, FOLLOW)
}
