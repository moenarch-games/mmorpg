//! Items on the body's surface (#1718 slice 2b, Atlas 5.2.i1718): what rides the back, the hips
//! or the belt sits on the joint-chain skeleton's surface, and a book resting on a relaxed hand
//! stays out of the body. The body is the skeleton's trunk and thighs (sim-combat's standing
//! table, the one source of their radii) and a garment's thickness over them. Both skinning
//! adapters apply the same rules; nothing here decides a hit.

use super::{
    imported::{Hand, Held, Layer, Mask},
    kit::{Frame, Q, qm, qr},
    sword::{between, blend, conjugate},
};
use crate::geometry::{V, add, dot, length, norm, sub};

/// How far clothes stand at least over the skeleton's capsules (metres): a carried item rests on
/// them. A dressed figure's own clothes ([`shell`]) stand further where they do.
pub const GARMENT_LAYER: f64 = 0.03;

/// Stretches along each body segment the clothes' reach is measured over ([`shell`]).
pub const SHELL_BINS: usize = 8;

/// The share of a stretch's dressed vertices its clothes' reach covers ([`shell`]).
const SHELL_SHARE: f64 = 0.98;

/// The joints the body's surface runs between, in [`body`]'s order: the trunk's (pelvis, chest,
/// neck) and each thigh's (hip, knee).
pub const BODY_JOINTS: [&str; 7] = [
    "pelvis", "spine_03", "neck_01", "thigh_l", "calf_l", "thigh_r", "calf_r",
];

/// The joints whose vertices make the dressed body's surface ([`shell`]): the trunk's and the
/// thighs', not the arms', head's or hands'.
pub const SHELL_JOINTS: [&str; 6] = [
    "pelvis", "spine_01", "spine_02", "spine_03", "thigh_l", "thigh_r",
];

/// The sockets an item rides on the body's surface: across the back, at the hips and on the belt.
#[must_use]
pub fn on_surface(socket: &str) -> bool {
    socket.starts_with("back.") || socket.starts_with("hip_") || socket.starts_with("belt.")
}

/// The body's surface (#1718 slice 2b): the skeleton's two trunk segments and two thighs, each
/// with its reach from the axis along [`SHELL_BINS`] stretches.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub segments: [(V, V); 4],
    pub reach: [[f64; SHELL_BINS]; 4],
}

impl Body {
    /// This body dressed in clothes whose reach ([`shell`]) stands off it further.
    #[must_use]
    pub fn dressed(mut self, shell: &[[f64; SHELL_BINS]; 4]) -> Self {
        for (reach, worn) in self.reach.iter_mut().zip(shell) {
            for (at, &clothes) in reach.iter_mut().zip(worn) {
                *at = at.max(clothes);
            }
        }
        self
    }

    /// How far `p` lies outside the body (metres, negative inside it).
    fn outside(&self, p: V) -> f64 {
        self.segments
            .iter()
            .zip(&self.reach)
            .map(|(&(a, b), reach)| {
                let (at, t) = nearest_on(p, a, b);
                length(sub(p, at)) - reach_at(reach, t)
            })
            .fold(f64::MAX, f64::min)
    }
}

/// A segment's reach at `t` along it: between its stretches' middles, blended.
fn reach_at(reach: &[f64; SHELL_BINS], t: f64) -> f64 {
    let at = (t * SHELL_BINS as f64 - 0.5).clamp(0., (SHELL_BINS - 1) as f64);
    let low = at.floor() as usize;
    let high = (low + 1).min(SHELL_BINS - 1);
    let share = at - low as f64;
    reach[low] + (reach[high] - reach[low]) * share
}

/// The bare body's surface for a figure whose [`BODY_JOINTS`] are at `joints` (model space):
/// the skeleton's two trunk segments and two thighs, their radii from the standing table scaled
/// to the figure by its trunk's length, each widened by [`GARMENT_LAYER`].
#[must_use]
pub fn body(joints: [V; 7]) -> Body {
    use mmorpg_core::hurt::{BodyPlan, HurtPose, hurt_volumes};
    let table = hurt_volumes(BodyPlan::Humanoid, HurtPose::Stand);
    let measured = |index: usize| {
        table.get(index).map_or((0., 0.), |volume| {
            let [a, b] = volume.ends.map(|end| end.map(f64::from));
            (length(sub(b, a)), f64::from(volume.radius))
        })
    };
    let [(lower, _), (upper, _)] = [measured(0), measured(1)];
    let [pelvis, chest, neck, hip_l, knee_l, hip_r, knee_r] = joints;
    let drawn = length(sub(chest, pelvis)) + length(sub(neck, chest));
    let scale = if lower + upper > 0. {
        drawn / (lower + upper)
    } else {
        0.
    };
    let reach = |index: usize| [measured(index).1 * scale + GARMENT_LAYER; SHELL_BINS];
    Body {
        segments: [
            (pelvis, chest),
            (chest, neck),
            (hip_l, knee_l),
            (hip_r, knee_r),
        ],
        reach: [reach(0), reach(1), reach(12), reach(15)],
    }
}

/// The clothes' reach over `body` (bare, [`body`]) of a dressed figure whose trunk and thigh
/// vertices ([`SHELL_JOINTS`]) are at `points`, in the same pose: per segment and stretch, as far
/// from the axis as [`SHELL_SHARE`] of the vertices nearest it lie. Measured once per dressed
/// figure in its rest pose; a stretch no vertex is nearest keeps the bare reach.
#[must_use]
pub fn shell(body: &Body, points: &[V]) -> [[f64; SHELL_BINS]; 4] {
    let mut seen: [[Vec<f64>; SHELL_BINS]; 4] = Default::default();
    for &p in points {
        let nearest = body
            .segments
            .iter()
            .zip(&body.reach)
            .enumerate()
            .map(|(index, (&(a, b), reach))| {
                let (at, t) = nearest_on(p, a, b);
                let away = length(sub(p, at));
                (index, t, away, away - reach_at(reach, t))
            })
            .min_by(|x, y| x.3.total_cmp(&y.3));
        if let Some((index, t, away, _)) = nearest {
            let bin = ((t * SHELL_BINS as f64) as usize).min(SHELL_BINS - 1);
            seen[index][bin].push(away);
        }
    }
    let mut reach = body.reach;
    for (segment, bins) in reach.iter_mut().zip(seen.iter_mut()) {
        for (at, away) in segment.iter_mut().zip(bins.iter_mut()) {
            if away.is_empty() {
                continue;
            }
            away.sort_by(f64::total_cmp);
            let index = ((away.len() - 1) as f64 * SHELL_SHARE).round() as usize;
            *at = at.max(away[index]);
        }
    }
    reach
}

/// The nearest point of segment `a`–`b` to `p`, and how far along it (0 at `a`, 1 at `b`).
fn nearest_on(p: V, a: V, b: V) -> (V, f64) {
    let ab = sub(b, a);
    let t = if dot(ab, ab) > 0. {
        (dot(sub(p, a), ab) / dot(ab, ab)).clamp(0., 1.)
    } else {
        0.
    };
    (add(a, ab.map(|v| v * t)), t)
}

/// How far the item whose vertices are at `points` lies off the body (metres): its nearest
/// vertex's distance outside, negative when one lies inside.
#[must_use]
pub fn gap(points: &[V], body: &Body) -> f64 {
    points
        .iter()
        .map(|&p| body.outside(p))
        .fold(f64::MAX, f64::min)
}

/// The shift that sets the item whose vertices are at `points` (model space) on the body's
/// surface: away from the nearest capsule's axis through the item's middle, by as far as its
/// deepest vertex lies inside the body, or back toward it by as far as its nearest vertex
/// floats off it. `None` for no item or no body.
#[must_use]
pub fn seat_shift(points: &[V], body: &Body) -> Option<V> {
    seat_shift_counted(points, body, &mut 0)
}

/// [`seat_shift`], counting into `tests` the vertices it tests against the body.
fn seat_shift_counted(points: &[V], body: &Body, tests: &mut usize) -> Option<V> {
    if points.is_empty() {
        return None;
    }
    let count = points.len() as f64;
    let middle = points
        .iter()
        .fold([0.; 3], |sum, &p| add(sum, p))
        .map(|v| v / count);
    let (axis, _) = body
        .segments
        .iter()
        .zip(&body.reach)
        .map(|(&(a, b), reach)| {
            let (at, t) = nearest_on(middle, a, b);
            (at, length(sub(middle, at)) - reach_at(reach, t))
        })
        .min_by(|x, y| x.1.total_cmp(&y.1))?;
    let out = sub(middle, axis);
    if length(out) < 1e-6 {
        return None;
    }
    // Along that line, step by the nearest vertex's gap until it lies on the surface: a vertex
    // moves off or onto the body no faster than the item does, so the steps never overshoot.
    let out = norm(out);
    let gap = |shift: f64| {
        points
            .iter()
            .map(|&p| body.outside(add(p, out.map(|v| v * shift))))
            .fold(f64::MAX, f64::min)
    };
    let mut shift = 0.;
    for _ in 0..SEAT_STEPS {
        *tests += points.len();
        let off = gap(shift);
        if off.abs() < 1e-5 {
            break;
        }
        shift -= off;
    }
    Some(out.map(|v| v * shift))
}

/// Steps [`seat_shift`] takes at most toward the surface.
const SEAT_STEPS: u8 = 8;

/// `socket` (an item's place in its `joint`'s frame) moved so the item, whose vertices are at
/// `points` in its own frame, sits on the body's surface ([`seat_shift`]), the joint at `joint`
/// in model space; the socket as it is without a shift.
#[must_use]
pub fn seat(socket: Frame, joint: Frame, points: &[V], body: &Body) -> Frame {
    let placed = |p: V| {
        let in_joint = add(socket.p, qr(socket.q, p));
        add(joint.p, qr(joint.q, in_joint))
    };
    let world: Vec<V> = points.iter().map(|&p| placed(p)).collect();
    match seat_shift(&world, body) {
        Some(shift) => Frame {
            p: add(socket.p, qr(conjugate(joint.q), shift)),
            q: socket.q,
        },
        None => socket,
    }
}

/// How firmly a book rests on the left hand this frame (the `Grip_Book_L` finger layer the
/// presenter eases in while the book is in hand and no cast frees it): the clearing's weight.
#[must_use]
pub fn book_weight(pose: &[Layer]) -> f32 {
    let clip = Held::Book.grip(Hand::Left);
    pose.iter()
        .filter(|layer| layer.clip == clip && layer.mask == Mask::Fingers(Hand::Left))
        .map(|layer| layer.weight)
        .sum::<f32>()
        .clamp(0., 1.)
}

/// The left arm moved so the item it holds stays out of the body (#1718): a book resting on a
/// relaxed hand that the clip hangs into the hip. `frames` are the arm's parent, upper arm,
/// forearm and hand in model space after the clip mix, and `points` the item's vertices in model
/// space as the hand holds it. The hand keeps its turn and the elbow its
/// bend; the wrist moves out of the body by as far as the item's deepest vertex lies in it, and
/// never in. `None` while the item is clear of the body or the arm is degenerate.
#[must_use]
pub fn clear_fit(frames: [Frame; 4], points: &[V], body: &Body, weight: f32) -> Option<[Q; 3]> {
    clear_fit_counted(frames, points, body, weight, &mut 0)
}

/// [`clear_fit`], counting into `tests` the vertices it tests against the body: at most
/// `(SEAT_STEPS + 1)` times the book's sampled vertices a fit.
#[must_use]
pub fn clear_fit_counted(
    frames: [Frame; 4],
    points: &[V],
    body: &Body,
    weight: f32,
    tests: &mut usize,
) -> Option<[Q; 3]> {
    let [parent, upper, lower, hand] = frames;
    let world = points;
    let shift = seat_shift_counted(world, body, tests)?;
    // Out only: an item clear of the body stays where the clip holds it.
    *tests += world.len();
    let clear = world
        .iter()
        .map(|&p| body.outside(p))
        .fold(f64::MAX, f64::min)
        >= 0.;
    if clear {
        return None;
    }
    let wanted = add(hand.p, shift);
    let (a, b) = (length(sub(lower.p, upper.p)), length(sub(hand.p, lower.p)));
    if a < 1e-5 || b < 1e-5 {
        return None;
    }
    let reach = sub(wanted, upper.p);
    if length(reach) < 1e-5 {
        return None;
    }
    let direction = norm(reach);
    let distance = length(reach).clamp((a - b).abs() + 1e-5, a + b - 1e-5);
    let wrist = add(upper.p, direction.map(|v| v * distance));
    let along = (a * a - b * b + distance * distance) / (2. * distance);
    let out = (a * a - along * along).max(0.).sqrt();
    // The elbow bends in the plane the clip bends it in.
    let clip_axis = norm(sub(hand.p, upper.p));
    let clip_bend = sub(
        sub(lower.p, upper.p),
        clip_axis.map(|v| v * dot(sub(lower.p, upper.p), clip_axis)),
    );
    let pole = if length(clip_bend) > 1e-4 {
        clip_bend
    } else {
        [1., -1., 0.]
    };
    let off = sub(pole, direction.map(|v| v * dot(pole, direction)));
    let bend = if length(off) > 1e-6 {
        norm(off)
    } else {
        norm(sub([0., -1., 0.], direction.map(|v| v * -direction[1])))
    };
    let elbow = add(
        add(upper.p, direction.map(|v| v * along)),
        bend.map(|v| v * out),
    );
    let upper_q = qm(between(sub(lower.p, upper.p), sub(elbow, upper.p)), upper.q);
    let lower_q = qm(between(sub(hand.p, lower.p), sub(wrist, elbow)), lower.q);
    let original = [
        qm(conjugate(parent.q), upper.q),
        qm(conjugate(upper.q), lower.q),
        qm(conjugate(lower.q), hand.q),
    ];
    let fitted = [
        qm(conjugate(parent.q), upper_q),
        qm(conjugate(upper_q), lower_q),
        qm(conjugate(lower_q), hand.q),
    ];
    let weight = f64::from(weight.clamp(0., 1.));
    Some(std::array::from_fn(|i| {
        blend(original[i], fitted[i], weight)
    }))
}

#[cfg(test)]
mod tests {
    use super::super::kit::IQ;
    use super::*;

    /// A trunk standing on the origin: pelvis at 0.9 m, chest at 1.25 m, neck at 1.45 m, thighs
    /// 9 cm either side.
    fn standing() -> Body {
        body([
            [0., 0.9, 0.],
            [0., 1.25, 0.],
            [0., 1.45, 0.],
            [0.09, 0.9, 0.],
            [0.09, 0.5, 0.],
            [-0.09, 0.9, 0.],
            [-0.09, 0.5, 0.],
        ])
    }

    #[test]
    fn a_back_item_comes_to_rest_on_the_body_from_inside_or_off_it() {
        let body = standing();
        let item = [
            [-0.05, 0., 0.],
            [0.05, 0., 0.],
            [0., 0.2, -0.04],
            [0., -0.2, -0.04],
        ];
        for depth in [-0.3, -0.12, -0.02] {
            let socket = Frame {
                p: [0., 1.1, depth],
                q: IQ,
            };
            let joint = Frame { p: [0.; 3], q: IQ };
            let seated = seat(socket, joint, &item, &body);
            let gap = item
                .iter()
                .map(|&p| body.outside(add(seated.p, p)))
                .fold(f64::MAX, f64::min);
            assert!(gap.abs() < 1e-3, "{depth}: {gap}");
            assert!(seated.p[2] < 0., "it stays behind the body");
        }
    }
    #[test]
    fn clothes_that_stand_off_the_body_widen_its_surface() {
        let bare = standing();
        // A skirt 25 cm out round the hips.
        let skirt: Vec<V> = (0..64)
            .map(|i| {
                let a = f64::from(i) * std::f64::consts::TAU / 64.;
                [0.25 * a.sin(), 0.8, 0.25 * a.cos()]
            })
            .collect();
        let dressed = bare.dressed(&shell(&bare, &skirt));
        let beside = [[0.27, 0.8, 0.], [0.27, 0.75, 0.05]];
        assert!(gap(&beside, &bare) > 0.);
        assert!(gap(&beside, &dressed) < 0.03, "the skirt reaches the hips");
        assert!(
            dressed.reach[1][SHELL_BINS - 1] == bare.reach[1][SHELL_BINS - 1],
            "the chest is bare"
        );
    }

    #[test]
    fn a_book_in_the_hip_is_cleared_out_and_one_clear_of_it_left_alone() {
        let body = standing();
        let frames = |hand_x: f64| {
            [
                Frame {
                    p: [0.05, 1.45, 0.],
                    q: IQ,
                },
                Frame {
                    p: [0.19, 1.41, 0.],
                    q: IQ,
                },
                Frame {
                    p: [hand_x - 0.02, 1.15, 0.],
                    q: IQ,
                },
                Frame {
                    p: [hand_x, 0.92, 0.],
                    q: IQ,
                },
            ]
        };
        let socket = Frame { p: [0.; 3], q: IQ };
        let book = [[-0.03, 0., -0.1], [-0.03, -0.2, 0.1], [0.02, 0., 0.1]];
        let held =
            |hand_x: f64| book.map(|p| add([hand_x, 0.92, 0.], add(socket.p, qr(socket.q, p))));
        assert!(clear_fit(frames(0.4), &held(0.4), &body, 1.).is_none());
        let rotations = clear_fit(frames(0.18), &held(0.18), &body, 1.).expect("a clearing");
        let [parent, upper, lower, hand] = frames(0.18);
        let upper_q = qm(parent.q, rotations[0]);
        let lower_q = qm(upper_q, rotations[1]);
        let elbow = add(
            upper.p,
            qr(upper_q, qr(conjugate(upper.q), sub(lower.p, upper.p))),
        );
        let wrist = add(
            elbow,
            qr(lower_q, qr(conjugate(lower.q), sub(hand.p, lower.p))),
        );
        let gap = book
            .iter()
            .map(|&p| body.outside(add(wrist, p)))
            .fold(f64::MAX, f64::min);
        assert!(gap > -1e-3, "the book is {gap} m inside the body");
    }
}
