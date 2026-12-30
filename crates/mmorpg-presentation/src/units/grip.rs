//! Two-handed grips on the joint-chain body (#1718 slice 2, Atlas 5.2.i1718): a great weapon,
//! spear or polearm held in the main (right) hand is held by the off hand at the item's own
//! `grip.offhand` frame, its left arm fitted by two-bone inverse kinematics after the authored
//! clip mix. The shoulder stays where the clip puts it, the elbow bends in the plane the clip
//! bends it in, and the hand takes the hold the mirrored off-hand socket gives the item. Both
//! skinning adapters apply the same fit; nothing here decides a hit.

use super::{
    imported::{GREAT_WEAPON_DRAW, GREAT_WEAPON_SHEATHE, Hand, Held, Layer, Mask},
    kit::{Frame, Q, qa, qm, qr},
    sword::{between, blend, conjugate},
};
use crate::geometry::{V, add, cross, dot, length, norm, sub};
use mmorpg_core::hurt::BodyPlan;
use mmorpg_core::hurt::body::{JointKind, JointLimit, skeleton};

/// The `humanoid-item` frame where the off hand holds a two-handed item, in the item's frame
/// (its origin the main hand's grip).
pub const OFFHAND_FRAME: &str = "grip.offhand";

/// The nearest the off hand holds to the main hand along the haft (metres): a hand's width.
const HAND_WIDTH: f64 = 0.1;
/// Halvings of the slide along the haft from the item's off-hand point toward the main hand
/// that find where the arm reaches.
const SLIDE_STEPS: u8 = 8;

/// The humanoid's trunk (#1718) for a body whose pelvis, chest (`spine_03`) and neck
/// (`neck_01`) joints are at `joints`, in its model space: the skeleton's two trunk segments
/// (sim-combat's standing table, the one source of their radii) scaled to the body by the
/// length of its trunk.
#[must_use]
pub fn trunk(joints: [V; 3]) -> [(V, V, f64); 2] {
    use mmorpg_core::hurt::{BodyPlan, HurtPose, hurt_volumes};
    let table = hurt_volumes(BodyPlan::Humanoid, HurtPose::Stand);
    let segment = |index: usize| {
        table.get(index).map_or((0., 0.), |volume| {
            let [a, b] = volume.ends.map(|end| end.map(f64::from));
            (length(sub(b, a)), f64::from(volume.radius))
        })
    };
    let [(lower, lower_r), (upper, upper_r)] = [segment(0), segment(1)];
    let [pelvis, chest, neck] = joints;
    let drawn = length(sub(chest, pelvis)) + length(sub(neck, chest));
    let scale = if lower + upper > 0. {
        drawn / (lower + upper)
    } else {
        0.
    };
    [
        (pelvis, chest, lower_r * scale),
        (chest, neck, upper_r * scale),
    ]
}

/// The off hand's socket for an item the main hand holds on `socket`: the right hand's socket
/// mirrored, so the left hand holds the item the way it would hold it alone. `None` for a
/// socket no two-handed hold uses.
#[must_use]
pub fn offhand_socket(socket: &str) -> Option<&'static str> {
    match socket {
        "hand_r.weapon" => Some("hand_l.weapon"),
        "hand_r.staff" => Some("hand_l.staff"),
        _ => None,
    }
}

/// How firmly the off hand holds this frame: while both hands grip the shaft at once (each
/// hand's `Grip_Staff_*` finger layer, which the presenter eases in and out and drops when a
/// cast frees the left hand or the weapon is sheathed), by the lesser of the two weights, and
/// letting go while a draw or sheathe clip moves the weapon between the back and the hand.
#[must_use]
pub fn offhand_weight(pose: &[Layer]) -> f32 {
    let weight = |hand: Hand| {
        let clip = Held::Staff.grip(hand);
        pose.iter()
            .filter(|layer| layer.clip == clip && layer.mask == Mask::Fingers(hand))
            .map(|layer| layer.weight)
            .sum::<f32>()
    };
    let moving: f32 = pose
        .iter()
        .filter(|layer| [GREAT_WEAPON_DRAW, GREAT_WEAPON_SHEATHE].contains(&layer.clip))
        .map(|layer| layer.weight)
        .sum();
    (weight(Hand::Left).min(weight(Hand::Right)) * (1. - moving).max(0.)).clamp(0., 1.)
}

/// The off hand's arm fitted to a two-handed hold (#1718): the left arm's local rotations
/// (upper arm, forearm, hand) that put the hand on `held`'s `point`, blended from the clip's
/// by `weight`.
///
/// `frames` are the left arm's parent, upper arm, forearm and hand in model space after the
/// clip mix; `held` is the item's grip frame (the main hand's) in model space; `point` is its
/// [`OFFHAND_FRAME`] in the item's frame; `socket` is the off hand's socket ([`offhand_socket`])
/// in the hand's frame; `trunk` is the body's trunk ([`trunk`]), which the arm keeps out of. The
/// bones keep their lengths: a hold out of the arm's reach stretches
/// it straight toward the point rather than longer. `None` for a degenerate arm.
#[must_use]
pub fn offhand_fit(
    frames: [Frame; 4],
    held: Frame,
    point: V,
    socket: Frame,
    trunk: &[(V, V, f64)],
    weight: f32,
) -> Option<[Q; 3]> {
    offhand_fit_counted(
        frames,
        held,
        point,
        socket,
        trunk,
        weight,
        &mut GripWork::default(),
    )
}

/// The work of [`offhand_fit`] (#1718), for the performance contract: the haft points tried for
/// reach, at most `SLIDE_STEPS + 1`, and the arms solved, at most 2 (the clip's bend, then
/// pushed out of the trunk) a fit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GripWork {
    pub reach_checks: usize,
    pub candidate_arms: usize,
}

/// [`offhand_fit`], counting its work into `work`.
#[must_use]
pub fn offhand_fit_counted(
    frames: [Frame; 4],
    held: Frame,
    point: V,
    socket: Frame,
    trunk: &[(V, V, f64)],
    weight: f32,
    work: &mut GripWork,
) -> Option<[Q; 3]> {
    let [_, upper, lower, hand] = frames;
    let (a, b) = (length(sub(lower.p, upper.p)), length(sub(hand.p, lower.p)));
    if a < 1e-5 || b < 1e-5 {
        return None;
    }
    // The hand closes round the haft turned about it so its wrist lies nearest where the clip
    // has it: the wrist sweeps a circle round the haft as the hand turns, and its nearest point
    // to the clip's wrist moves smoothly with the clip, so the hand never flips between frames.
    let reach_in_hand = qr(conjugate(socket.q), socket.p);
    let clip_wrist = qr(
        conjugate(held.q),
        sub(hand.p, add(held.p, qr(held.q, point))),
    );
    let azimuth = |v: V| v[0].atan2(v[2]);
    let roll = azimuth(clip_wrist.map(|v| -v)) - azimuth(reach_in_hand);
    let hand_q = qm(qm(held.q, qa(1, roll)), conjugate(socket.q));
    let wrist_for = |share: f64| {
        let grip = add(held.p, qr(held.q, point.map(|v| v * share)));
        sub(grip, qr(hand_q, socket.p))
    };
    // The elbow bends no further than its limit allows (#1718), so the wrist comes no nearer
    // the shoulder than that bend puts it.
    let limits = arm_limits();
    let most_bend = match limits[1].map(|limit| limit.kind) {
        Some(JointKind::Hinge { bend, .. }) => f64::from(bend[1]) / 1_000.,
        _ => std::f64::consts::PI,
    };
    let nearest_wrist = (a * a + b * b + 2. * a * b * most_bend.cos())
        .max(0.)
        .sqrt();
    let reaches = |share: f64| length(sub(wrist_for(share), upper.p)) <= a + b;
    // The hand holds the item at the point, or, where the clip holds the arm too far for it, as
    // far along the haft toward the main hand as the arm needs (bisected, so it slides smoothly),
    // never closer than a hand's width.
    let nearest = if length(point) > 1e-6 {
        (HAND_WIDTH / length(point)).min(1.)
    } else {
        1.
    };
    work.reach_checks += 1;
    let share = if reaches(1.) {
        1.
    } else {
        let (mut out, mut inside) = (1., nearest);
        for _ in 0..SLIDE_STEPS {
            work.reach_checks += 1;
            let middle = (out + inside) / 2.;
            if reaches(middle) {
                inside = middle;
            } else {
                out = middle;
            }
        }
        inside
    };
    let wanted = wrist_for(share);
    let reach = sub(wanted, upper.p);
    if length(reach) < 1e-5 {
        return None;
    }
    let direction = norm(reach);
    let distance = length(reach).clamp(nearest_wrist.max((a - b).abs()) + 1e-5, a + b - 1e-5);
    let wrist = add(upper.p, direction.map(|v| v * distance));
    let along = (a * a - b * b + distance * distance) / (2. * distance);
    let out = (a * a - along * along).max(0.).sqrt();
    let middle = add(upper.p, direction.map(|v| v * along));
    // The elbow bends in the plane the clip bends it in ...
    let bend = square_bend(clip_pole(&frames), direction);
    // ... pushed out of the trunk by as far as it would go in (no arm through the body), which
    // grows smoothly from nothing at the trunk's surface.
    work.candidate_arms += 1;
    let elbow = add(middle, bend.map(|v| v * out));
    let mut push = [0.; 3];
    for &(c, d, r) in trunk {
        let cd = sub(d, c);
        let t = if dot(cd, cd) > 0. {
            (dot(sub(elbow, c), cd) / dot(cd, cd)).clamp(0., 1.)
        } else {
            0.
        };
        let away = sub(elbow, add(c, cd.map(|v| v * t)));
        let depth = r - length(away);
        if depth > 0. && length(away) > 1e-6 {
            push = add(push, norm(away).map(|v| v * depth));
        }
    }
    let bend = if length(push) > 0. && out > 1e-6 {
        work.candidate_arms += 1;
        square_bend(add(bend.map(|v| v * out), push.map(|v| v * 2.)), direction)
    } else {
        bend
    };
    let elbow = add(middle, bend.map(|v| v * out));
    Some(blended(frames, elbow, wrist, hand_q, weight))
}

/// Where the clip bends an arm of [`offhand_fit`]'s `frames`: its elbow's offset from the
/// shoulder–wrist line, or down and out for an arm the clip holds straight.
pub(super) fn clip_pole([_, upper, lower, hand]: &[Frame; 4]) -> V {
    let axis = norm(sub(hand.p, upper.p));
    let bend = sub(
        sub(lower.p, upper.p),
        axis.map(|v| v * dot(sub(lower.p, upper.p), axis)),
    );
    if length(bend) > 1e-4 {
        bend
    } else {
        [1., -1., 0.]
    }
}

/// `pole` turned square to the arm's `direction`, a unit vector.
pub(super) fn square_bend(pole: V, direction: V) -> V {
    let off = sub(pole, direction.map(|v| v * dot(pole, direction)));
    if length(off) > 1e-6 {
        norm(off)
    } else {
        norm(sub([0., -1., 0.], direction.map(|v| v * -direction[1])))
    }
}

/// The local rotations (upper arm, forearm, hand) that bring the arm of `frames` to `elbow` and
/// `wrist` with its hand turned `hand_q`, blended from the clip's by `weight`.
pub(super) fn blended(
    [parent, upper, lower, hand]: [Frame; 4],
    elbow: V,
    wrist: V,
    hand_q: Q,
    weight: f32,
) -> [Q; 3] {
    let upper_q = qm(between(sub(lower.p, upper.p), sub(elbow, upper.p)), upper.q);
    let lower_q = qm(between(sub(hand.p, lower.p), sub(wrist, elbow)), lower.q);
    let fitted = [
        qm(conjugate(parent.q), upper_q),
        qm(conjugate(upper_q), lower_q),
        qm(conjugate(lower_q), hand_q),
    ];
    let original = [
        qm(conjugate(parent.q), upper.q),
        qm(conjugate(upper.q), lower.q),
        qm(conjugate(lower.q), hand.q),
    ];
    let weight = f64::from(weight.clamp(0., 1.));
    std::array::from_fn(|i| blend(original[i], fitted[i], weight))
}

/// The left arm's limits (#1718): the shoulder's, the elbow's and the wrist's, from the body
/// description; `None` for one the description does not measure.
fn arm_limits() -> [Option<JointLimit>; 3] {
    let limits = skeleton(BodyPlan::Humanoid).map_or(&[][..], |skeleton| skeleton.limits);
    ["upperarm_l", "lowerarm_l", "hand_l"]
        .map(|bone| limits.iter().find(|limit| limit.bone == bone).copied())
}

/// An angle wrapped into (−π, π].
pub(super) fn wrapped(angle: f64) -> f64 {
    let turned = (angle + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU);
    turned - std::f64::consts::PI
}

/// The angle between two directions.
fn angle(a: V, b: V) -> f64 {
    dot(norm(a), norm(b)).clamp(-1., 1.).acos()
}

/// A bone's turn at a ball joint (#1718): where it points in its parent bone's frame, and how
/// far it turns about its own length (radians), for its `local` rotation (in its parent's
/// frame) and its own `axis` (toward its child, in its own frame).
#[must_use]
pub fn ball_turn(local: Q, axis: V) -> (V, f64) {
    let twist = 2. * dot([local[0], local[1], local[2]], axis).atan2(local[3]);
    (qr(local, axis), wrapped(twist))
}

/// A bend sharper than this (radians, 20°) says which way a hinge bends; a near-straight one
/// does not.
pub const HINGE_AXIS_BEND: f64 = 0.35;

/// A bone's turn at a hinge (#1718): how far it bends from the bone before it (radians, 0
/// straight) and about which axis (in the parent bone's frame; `None` while it is too straight
/// to say, [`HINGE_AXIS_BEND`]), for the parent bone's own axis `from`, its `local` rotation and
/// its own `axis`.
#[must_use]
pub fn hinge_turn(from: V, local: Q, axis: V) -> (f64, Option<V>) {
    let to = qr(local, axis);
    let about = cross(from, to);
    (
        angle(from, to),
        (length(about) > HINGE_AXIS_BEND.sin()).then(|| norm(about)),
    )
}

/// A hinge's bend about its `hinge` axis (#1718): signed, so a bend the other way (past
/// straight) is negative, and how far the bend's own axis tilts off the hinge's (`None` while
/// too straight to say).
#[must_use]
pub fn hinge_bend(from: V, local: Q, axis: V, hinge: V) -> (f64, Option<f64>) {
    let to = qr(local, axis);
    let about = cross(from, to);
    let bend = dot(about, hinge).atan2(dot(norm(from), norm(to)));
    let tilt = (length(about) > HINGE_AXIS_BEND.sin()).then(|| {
        let about = norm(about);
        angle(about, hinge).min(angle(about.map(|v| -v), hinge))
    });
    (bend, tilt)
}

/// A direction or axis of thousandths as a unit vector.
#[must_use]
pub fn unit(thousandths: [i16; 3]) -> V {
    norm(thousandths.map(f64::from))
}

/// How far a bone with `local` rotation turns past `limit` (radians, 0 within it).
#[must_use]
pub fn excess(limit: &JointLimit, local: Q) -> f64 {
    let radians = |milli: i16| f64::from(milli) / 1_000.;
    let outside = |value: f64, [low, high]: [i16; 2]| {
        (radians(low) - value).max(value - radians(high)).max(0.)
    };
    let axis = unit(limit.axis);
    match limit.kind {
        JointKind::Ball {
            centre,
            cone,
            twist,
        } => {
            let (points, turned) = ball_turn(local, axis);
            // The twist range is an arc about its middle, which may run past ±π.
            let [low, high] = twist.map(radians);
            let off = wrapped(turned - (low + high) / 2.).abs() - (high - low) / 2.;
            (angle(points, unit(centre)) - radians(cone)).max(0.) + off.max(0.)
        }
        JointKind::Hinge {
            from,
            axis: hinge,
            wobble,
            bend,
        } => {
            let (bent, tilt) = hinge_bend(unit(from), local, axis, unit(hinge));
            outside(bent, bend) + tilt.map_or(0., |tilt| (tilt - radians(wobble)).max(0.))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::kit::IQ;
    use super::*;

    /// Posed by the fitted local rotations: each joint's model-space position.
    fn chain(frames: [Frame; 4], rotations: [Q; 3]) -> ([V; 3], Q) {
        let [parent, upper, lower, hand] = frames;
        let upper_q = qm(parent.q, rotations[0]);
        let lower_q = qm(upper_q, rotations[1]);
        let hand_q = qm(lower_q, rotations[2]);
        let elbow = add(
            upper.p,
            qr(upper_q, qr(conjugate(upper.q), sub(lower.p, upper.p))),
        );
        let wrist = add(
            elbow,
            qr(lower_q, qr(conjugate(lower.q), sub(hand.p, lower.p))),
        );
        ([upper.p, elbow, wrist], hand_q)
    }

    #[test]
    fn the_off_hand_reaches_the_items_offhand_frame_with_the_arm_its_length() {
        // A left arm hanging beside the body, the elbow a little behind.
        let frames = [
            Frame {
                p: [0.05, 1.45, 0.],
                q: IQ,
            },
            Frame {
                p: [0.19, 1.41, 0.],
                q: IQ,
            },
            Frame {
                p: [0.25, 1.15, -0.05],
                q: IQ,
            },
            Frame {
                p: [0.30, 0.90, 0.],
                q: IQ,
            },
        ];
        let socket = Frame {
            p: [0.0365, 0.0839, -0.0043],
            q: qa(2, 0.4),
        };
        // An axe held before the body, its haft up and forward; the off hand 22 cm down it.
        let held = Frame {
            p: [0.2, 1.25, 0.1],
            q: qa(0, -0.6),
        };
        let point = [0., -0.22, 0.];
        let rotations = offhand_fit(frames, held, point, socket, &[], 1.).expect("a fit");
        let ([shoulder, elbow, wrist], hand_q) = chain(frames, rotations);
        let grip = add(wrist, qr(hand_q, socket.p));
        let target = add(held.p, qr(held.q, point));
        assert!(length(sub(grip, target)) < 1e-6, "{grip:?} vs {target:?}");
        // The hand holds the item as the socket says.
        let item_q = qm(hand_q, socket.q);
        assert!(dot(qr(item_q, [0., 1., 0.]), qr(held.q, [0., 1., 0.])) > 1. - 1e-9);
        // The bones keep their lengths; the elbow stays on the clip's side (out, +X).
        let (a, b) = (
            length(sub(frames[2].p, frames[1].p)),
            length(sub(frames[3].p, frames[2].p)),
        );
        assert!((length(sub(elbow, shoulder)) - a).abs() < 1e-9);
        assert!((length(sub(wrist, elbow)) - b).abs() < 1e-9);
        // At no weight the clip's arm is kept.
        let kept = offhand_fit(frames, held, point, socket, &[], 0.).expect("a fit");
        let ([_, _, kept_wrist], _) = chain(frames, kept);
        assert!(length(sub(kept_wrist, frames[3].p)) < 1e-9);
    }

    #[test]
    fn the_off_hand_holds_only_while_both_hands_grip_the_shaft() {
        let grip = |hand: Hand, weight: f32| Layer {
            clip: Held::Staff.grip(hand),
            time: 0.,
            weight,
            mask: Mask::Fingers(hand),
        };
        assert_eq!(offhand_weight(&[]), 0.);
        assert_eq!(offhand_weight(&[grip(Hand::Right, 1.)]), 0.);
        assert_eq!(
            offhand_weight(&[grip(Hand::Right, 1.), grip(Hand::Left, 0.4)]),
            0.4
        );
        assert_eq!(offhand_socket("hand_r.staff"), Some("hand_l.staff"));
        assert_eq!(offhand_socket("hand_l.shield"), None);
    }
}
