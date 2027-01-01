//! How far a body stoops so its strike follows the look, down to a low body at its feet.
//!
//! A stoop is one angle, positive down. Its first part bows the body about its hips. Past
//! [`CROUCH_FROM`] a posed body also bends its knees over feet that stay planted, so a short
//! blade or a fist comes down to a rat at the feet without folding the body double. A sampled
//! take has its own legs, so it only bows.

use crate::figure::{self, Lines, REFERENCE_HEIGHT, Stand, V, add, channel, scaled, sub};
use crate::rules::{Feel, Kit, Move};
use crate::sweep::segment_gap;

/// The furthest a strike stoops, up and down, in degrees.
const MOST_UP: f32 = -20.0;
const MOST_DOWN: f32 = 100.0;
/// The furthest a sampled take bows, or any body whose aim line stays above the ground, in degrees.
const MOST_BOW: f32 = 65.0;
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
/// Half the width of what a strike is aimed at, in metres.
const HALF_WIDTH: f32 = 0.08;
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
        DEEPEST * (past / (MOST_DOWN - CROUCH_FROM)).min(1.0),
    )
}

/// The stoop of a strike whose aim line stays above the ground over the move's `reach`, in
/// degrees: the angle from the eyes to where the line passes there. Heights are above the feet.
#[must_use]
pub fn along(feel: &Feel, eyes: f32, height: f32, reach: f32) -> f32 {
    let degrees = libm::atan2f(eyes - height, reach).to_degrees();
    degrees.clamp(MOST_UP, MOST_BOW) * f32::from(feel.strike_pitch_percent) / 100.0
}

/// The stoop that carries `mv`'s cut through a low body `ahead` of the feet at `height` above
/// them, in degrees: the least one that passes within the weapon's own thickness, else the one
/// that comes nearest. Zero for a move that does not cut.
///
/// Both are metres on a body of [`REFERENCE_HEIGHT`]. `stop` is how near the motion's step
/// brings the feet to what stands in its way.
#[must_use]
pub fn toward(kit: &Kit, mv: &Move, ahead: f32, height: f32, stop: f32) -> f32 {
    let Some(cut) = mv.motion.cut else { return 0.0 };
    let gear = &kit.weapon.gear;
    let stand = Stand::new([0.0; 3], [0.0, 1.0], REFERENCE_HEIGHT);
    let room = (ahead - stop).max(0.0);
    let gap = |degrees: f32| {
        let (mut nearest, mut lifted) = (f32::INFINITY, 0.0_f32);
        let mut before: Option<Lines> = None;
        for tick in cut.from..=cut.to {
            let (stepped, parts) = if let Some(clip) = mv.motion.clip {
                let stepped = (0..tick).map(|t| clip.travel(t)).sum::<f32>();
                (stepped, clip.parts(tick, 0.0, degrees, &stand, gear))
            } else {
                let stepped = mv.motion.step * f32::from(tick) / f32::from(cut.to);
                let mut pose = mv.motion.pose(&kit.stance, f32::from(tick));
                let (bow, drop) = split(degrees);
                pose[channel::LEAN] += bow;
                figure::crouch(&mut pose, drop);
                (stepped, figure::parts(&pose, &stand, gear))
            };
            let away = ahead - stepped.min(room);
            let aimed: [V; 2] = [[-HALF_WIDTH, height, away], [HALF_WIDTH, height, away]];
            // The body stands on its lowest point: a hand dug into the ground would lift the feet
            // off it.
            let feet = SHINS.map(|shin| parts.capsules[shin].b[1] - parts.capsules[shin].r);
            lifted = lifted.max(feet[0].min(feet[1]));
            let lines = parts.limb(cut.limb);
            for (index, &to) in lines.iter().enumerate() {
                let from = before.as_ref().map_or(to, |lines| lines[index]);
                for part in 1..=BETWEEN {
                    let share = f32::from(part) / f32::from(BETWEEN);
                    let line =
                        [0, 1].map(|end| add(from[end], scaled(sub(to[end], from[end]), share)));
                    nearest = nearest.min(segment_gap(line, aimed).distance);
                }
            }
            before = Some(lines);
        }
        // Within the weapon's thickness every stoop is as good as another.
        (nearest - gear.thick * 0.5).max(0.0) + (lifted - LIFT).max(0.0)
    };
    let most = if mv.motion.clip.is_some() {
        MOST_BOW
    } else {
        MOST_DOWN
    };
    // From upright outwards, so of equals the least stoop wins.
    let better = |best: (f32, f32), degrees: f32| {
        let degrees = degrees.clamp(MOST_UP, most);
        let found = (gap(degrees), degrees);
        if found.0 < best.0 - 1e-4 || (found.0 < best.0 + 1e-4 && degrees.abs() < best.1.abs()) {
            found
        } else {
            best
        }
    };
    let mut best = (gap(0.0), 0.0);
    let mut degrees = COARSE;
    while best.0 > 0.0 && degrees <= MOST_DOWN {
        best = better(best, degrees);
        if degrees <= -MOST_UP {
            best = better(best, -degrees);
        }
        degrees += COARSE;
    }
    // One that passes through needs no finer look.
    if best.0 > 0.0 {
        let about = best.1;
        for step in [-3.0, -2.0, -1.0, 1.0, 2.0, 3.0] {
            best = better(best, about + step * FINE);
        }
    }
    best.1 * f32::from(kit.tuning.feel.strike_pitch_percent) / 100.0
}
