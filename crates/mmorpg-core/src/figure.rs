//! The fresh fighting rules' body (#1904, Atlas 5.2.i1896-19): one skeleton of joint-to-joint
//! capsules that the zone poses from fight state alone.
//!
//! A [`Pose`] is a handful of joint angles. [`solve`] turns one into the [`Skeleton`]: ten
//! capsules that share their joints (thigh and shin meet in the knee, upper arm and forearm in
//! the elbow), the two hands, and the directions a weapon or a shield is held along. The
//! weapon is fixed in its hand, so wherever a pose puts the hand, the weapon is there too.
//! Everything a fresh fight reads comes from this one solve: the volumes an attack lands on,
//! the path a blade strikes along, the point a shot leaves from, and what a stick-figure view
//! draws. No art clip, measured table or client clock takes part.
//!
//! The body's frame has its left at +X, up at +Y and forward at +Z, with the lowest point of
//! the body on the ground at the origin; lengths are shares of the body's height. Angles are
//! degrees. The sine and cosine are `libm`'s, so every host and the browser solve alike.

use sim_combat::hurt::BodyPart;

/// A point or direction in the body's frame.
pub type V = [f32; 3];

/// How many angles a pose has.
pub const CHANNELS: usize = 23;

/// A pose's channels by index.
pub mod channel {
    /// The torso bows forward.
    pub const LEAN: usize = 0;
    /// The torso turns to the left.
    pub const TWIST: usize = 1;
    /// The torso tips to the left.
    pub const TILT: usize = 2;
    /// The whole body turns to the left: a spin.
    pub const SPIN: usize = 3;
    /// The whole body pitches forward about its hips: a roll.
    pub const TUMBLE: usize = 4;
    /// The hips move ahead of the feet, in hundredths of the body's height.
    pub const ADVANCE: usize = 5;
    /// The head nods forward.
    pub const HEAD: usize = 6;
    /// The main (right) arm: raised from hanging through forward to overhead, swung away from
    /// the body's middle, bent at the elbow in the arm's upright plane, and folded at the elbow
    /// level across the body.
    pub const MAIN_ARM: usize = 7;
    /// The off (left) arm, as the main arm.
    pub const OFF_ARM: usize = 11;
    /// The main hand's weapon: cocked up from the forearm's line, and fanned outward.
    pub const WEAPON: usize = 15;
    /// The main-side (right) leg: swung forward at the hip, spread outward, bent at the knee.
    pub const MAIN_LEG: usize = 17;
    /// The off-side (left) leg, as the main leg.
    pub const OFF_LEG: usize = 20;
}

/// A pose as authored: whole degrees per channel.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Pose(pub [i16; CHANNELS]);

/// A pose between authored ones.
pub type Channels = [f32; CHANNELS];

impl Pose {
    #[must_use]
    pub fn channels(self) -> Channels {
        self.0.map(f32::from)
    }
}

/// `a` moved `share` of the way to `b`.
#[must_use]
pub fn mix(a: &Channels, b: &Channels, share: f32) -> Channels {
    let mut out = *a;
    for (value, &to) in out.iter_mut().zip(b) {
        *value += (to - *value) * share;
    }
    out
}

/// How a key is approached.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Ease {
    #[default]
    Linear,
    /// Slow, then fast: a blow.
    In,
    /// Fast, then slow: a wind-up or a follow-through.
    Out,
    /// Slow at both ends.
    Smooth,
}

impl Ease {
    #[must_use]
    pub fn of(self, share: f32) -> f32 {
        let t = share.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::In => t * t,
            Self::Out => 1.0 - (1.0 - t) * (1.0 - t),
            Self::Smooth => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// One capsule of the body, between two joints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bone {
    pub part: BodyPart,
    pub ends: [V; 2],
    pub radius: f32,
}

/// The capsules of a body.
pub const BONES: usize = 10;

/// A solved pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skeleton {
    pub bones: [Bone; BONES],
    /// The main and the off hand.
    pub hands: [V; 2],
    /// The main and the off elbow.
    pub elbows: [V; 2],
    /// The unit direction the main hand's weapon points along.
    pub weapon: V,
    /// The unit direction a stave in the off hand stands along: square to its forearm.
    pub stave: V,
    /// The unit direction the outside of the off forearm faces: a shield's face.
    pub face: V,
}

const SPINE: f32 = 0.29;
const NECK: f32 = 0.11;
const SHOULDER: f32 = 0.11;
const UPPER_ARM: f32 = 0.16;
const FOREARM: f32 = 0.15;
const HIP: f32 = 0.05;
const THIGH: f32 = 0.25;
const SHIN: f32 = 0.25;
const HEAD_RADIUS: f32 = 0.075;
const TORSO_RADIUS: f32 = 0.08;
const UPPER_ARM_RADIUS: f32 = 0.032;
const FOREARM_RADIUS: f32 = 0.028;
const THIGH_RADIUS: f32 = 0.042;
const SHIN_RADIUS: f32 = 0.034;

const DOWN: V = [0.0, -1.0, 0.0];
const FORWARD: V = [0.0, 0.0, 1.0];

fn turn(degrees: f32) -> (f32, f32) {
    let radians = degrees * (core::f32::consts::PI / 180.0);
    (libm::sinf(radians), libm::cosf(radians))
}

/// `v` raised by `degrees`: down turns to forward, forward to up.
fn raised(v: V, degrees: f32) -> V {
    let (s, c) = turn(degrees);
    [v[0], c * v[1] + s * v[2], -s * v[1] + c * v[2]]
}

/// `v` turned to the left by `degrees`: forward turns to the left.
fn turned(v: V, degrees: f32) -> V {
    let (s, c) = turn(degrees);
    [c * v[0] + s * v[2], v[1], -s * v[0] + c * v[2]]
}

/// `v` tipped to the left by `degrees`: up turns to the left.
fn tipped(v: V, degrees: f32) -> V {
    let (s, c) = turn(degrees);
    [c * v[0] + s * v[1], -s * v[0] + c * v[1], v[2]]
}

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scaled(v: V, by: f32) -> V {
    [v[0] * by, v[1] * by, v[2] * by]
}

/// The skeleton `pose` gives, standing on the ground at the origin.
#[must_use]
pub fn solve(pose: &Channels) -> Skeleton {
    use channel::{
        ADVANCE, HEAD, LEAN, MAIN_ARM, MAIN_LEG, OFF_ARM, OFF_LEG, SPIN, TILT, TUMBLE, TWIST,
        WEAPON,
    };
    // The whole body spins about its upright axis and tumbles about its hips.
    let whole = |v: V| turned(raised(v, -pose[TUMBLE]), pose[SPIN]);
    let torso = |v: V| whole(turned(raised(tipped(v, pose[TILT]), -pose[LEAN]), pose[TWIST]));
    let hips = [0.0, 0.0, pose[ADVANCE] * 0.01];
    let chest = add(hips, torso([0.0, SPINE, 0.0]));
    let head = add(
        chest,
        torso(raised([0.0, NECK, 0.0], -pose[HEAD])),
    );
    // An arm's upright plane swings away from the body's middle by `out`; its elbow bends
    // inside that plane and folds across it.
    let arm = |side: f32, at: usize| {
        let [raise, out, bend, fold] = [pose[at], pose[at + 1], pose[at + 2], pose[at + 3]];
        let shoulder = add(chest, torso([side * SHOULDER, -0.01, 0.0]));
        let upper = torso(turned(raised(DOWN, raise), side * out));
        let fore = torso(turned(raised(DOWN, raise + bend), side * (out - fold)));
        let elbow = add(shoulder, scaled(upper, UPPER_ARM));
        let hand = add(elbow, scaled(fore, FOREARM));
        (shoulder, elbow, hand)
    };
    let (main_shoulder, main_elbow, main_hand) = arm(-1.0, MAIN_ARM);
    let (off_shoulder, off_elbow, off_hand) = arm(1.0, OFF_ARM);
    let main_line = pose[MAIN_ARM] + pose[MAIN_ARM + 2];
    let main_swing = pose[MAIN_ARM + 1] - pose[MAIN_ARM + 3];
    let weapon = torso(turned(
        raised(DOWN, main_line + pose[WEAPON]),
        -(main_swing + pose[WEAPON + 1]),
    ));
    let off_line = pose[OFF_ARM] + pose[OFF_ARM + 2];
    let off_swing = pose[OFF_ARM + 1] - pose[OFF_ARM + 3];
    let stave = torso(turned(raised(DOWN, off_line + 90.0), off_swing));
    let face = torso(turned(FORWARD, off_swing + 90.0));
    let leg = |side: f32, at: usize| {
        let [swing, spread, knee] = [pose[at], pose[at + 1], pose[at + 2]];
        let hip = add(hips, whole([side * HIP, 0.0, 0.0]));
        let thigh = whole(tipped(raised(DOWN, swing), -side * spread));
        let shin = whole(tipped(raised(DOWN, swing - knee), -side * spread));
        let joint = add(hip, scaled(thigh, THIGH));
        (hip, joint, add(joint, scaled(shin, SHIN)))
    };
    let (main_hip, main_knee, main_foot) = leg(-1.0, MAIN_LEG);
    let (off_hip, off_knee, off_foot) = leg(1.0, OFF_LEG);
    let bone = |part, a: V, b: V, radius| Bone {
        part,
        ends: [a, b],
        radius,
    };
    let mut skeleton = Skeleton {
        bones: [
            bone(BodyPart::Head, chest, head, HEAD_RADIUS),
            bone(BodyPart::Torso, hips, chest, TORSO_RADIUS),
            bone(BodyPart::Arm, main_shoulder, main_elbow, UPPER_ARM_RADIUS),
            bone(BodyPart::Arm, main_elbow, main_hand, FOREARM_RADIUS),
            bone(BodyPart::Arm, off_shoulder, off_elbow, UPPER_ARM_RADIUS),
            bone(BodyPart::Arm, off_elbow, off_hand, FOREARM_RADIUS),
            bone(BodyPart::Leg, main_hip, main_knee, THIGH_RADIUS),
            bone(BodyPart::Leg, main_knee, main_foot, SHIN_RADIUS),
            bone(BodyPart::Leg, off_hip, off_knee, THIGH_RADIUS),
            bone(BodyPart::Leg, off_knee, off_foot, SHIN_RADIUS),
        ],
        hands: [main_hand, off_hand],
        elbows: [main_elbow, off_elbow],
        weapon,
        stave,
        face,
    };
    // The head's capsule is its ball: both ends at the head's centre would leave the neck
    // bare, so it runs from the chest. The body then stands on its lowest point.
    let lowest = skeleton
        .bones
        .iter()
        .flat_map(|bone| bone.ends.map(|end| end[1] - bone.radius))
        .fold(f32::INFINITY, f32::min);
    let lift = |v: &mut V| v[1] -= lowest;
    for bone in &mut skeleton.bones {
        bone.ends.iter_mut().for_each(lift);
    }
    skeleton.hands.iter_mut().for_each(lift);
    skeleton.elbows.iter_mut().for_each(lift);
    skeleton
}

/// Where a body stands in the world: its feet (units), the unit vectors of its left and its
/// forward on the ground, and its height (units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub feet: V,
    pub left: [f32; 2],
    pub forward: [f32; 2],
    pub height: f32,
}

impl Stand {
    /// A stand at `feet` facing `facing` (yaw units).
    #[must_use]
    pub fn new(feet: V, facing: u16, height: f32) -> Self {
        let (x, z) = crate::trig::direction(facing);
        #[allow(clippy::cast_precision_loss)]
        let unit = |value: i32| value as f32 / crate::trig::TRIG_ONE as f32;
        let forward = [unit(x), unit(z)];
        // Yaw 0 faces +Z with its left at +X: the left is the facing turned a quarter clockwise.
        Self {
            feet,
            left: [forward[1], -forward[0]],
            forward,
            height,
        }
    }

    /// A direction of the body's frame in the world.
    #[must_use]
    pub fn direction(&self, v: V) -> V {
        [
            self.left[0] * v[0] + self.forward[0] * v[2],
            v[1],
            self.left[1] * v[0] + self.forward[1] * v[2],
        ]
    }

    /// A point of the body's frame in the world, in units.
    #[must_use]
    pub fn point(&self, v: V) -> V {
        add(self.feet, scaled(self.direction(v), self.height))
    }
}

/// The shortest distance between the segments `a` and `b`, and the point of `b` nearest `a`.
#[must_use]
pub fn segment_gap(a: [V; 2], b: [V; 2]) -> (f32, V) {
    let sub = |p: V, q: V| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let dot = |p: V, q: V| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let (d1, d2, r) = (sub(a[1], a[0]), sub(b[1], b[0]), sub(a[0], b[0]));
    let (aa, ee, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    let (s, t);
    if aa <= f32::EPSILON && ee <= f32::EPSILON {
        (s, t) = (0.0, 0.0);
    } else if aa <= f32::EPSILON {
        (s, t) = (0.0, (f / ee).clamp(0.0, 1.0));
    } else {
        let c = dot(d1, r);
        if ee <= f32::EPSILON {
            (s, t) = ((-c / aa).clamp(0.0, 1.0), 0.0);
        } else {
            let b_ = dot(d1, d2);
            let denominator = aa * ee - b_ * b_;
            let mut s_ = if denominator > f32::EPSILON {
                ((b_ * f - c * ee) / denominator).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t_ = (b_ * s_ + f) / ee;
            if t_ < 0.0 {
                t_ = 0.0;
                s_ = (-c / aa).clamp(0.0, 1.0);
            } else if t_ > 1.0 {
                t_ = 1.0;
                s_ = ((b_ - c) / aa).clamp(0.0, 1.0);
            }
            (s, t) = (s_, t_);
        }
    }
    let on_a = add(a[0], scaled(d1, s));
    let on_b = add(b[0], scaled(d2, t));
    let gap = sub(on_a, on_b);
    (libm::sqrtf(dot(gap, gap)), on_b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn length(a: V, b: V) -> f32 {
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        libm::sqrtf(d[0] * d[0] + d[1] * d[1] + d[2] * d[2])
    }

    #[test]
    fn a_resting_body_stands_one_height_tall_on_the_ground() {
        let skeleton = solve(&Pose::default().channels());
        let top = skeleton.bones[0].ends[1][1] + skeleton.bones[0].radius;
        assert!((top - 1.0).abs() < 0.02, "{top}");
        let lowest = skeleton
            .bones
            .iter()
            .flat_map(|bone| bone.ends.map(|end| end[1] - bone.radius))
            .fold(f32::INFINITY, f32::min);
        assert!(lowest.abs() < 1e-5);
    }

    #[test]
    fn limbs_share_their_joints_and_keep_their_length_in_every_pose() {
        let mut pose = Pose::default();
        for (index, value) in pose.0.iter_mut().enumerate() {
            *value = (index as i16 * 37) % 160 - 60;
        }
        let skeleton = solve(&pose.channels());
        let [_, _, upper, fore, off_upper, off_fore, thigh, shin, ..] = skeleton.bones;
        assert_eq!(upper.ends[1], fore.ends[0], "the elbow");
        assert_eq!(off_upper.ends[1], off_fore.ends[0]);
        assert_eq!(thigh.ends[1], shin.ends[0], "the knee");
        assert_eq!(fore.ends[1], skeleton.hands[0], "the hand ends the forearm");
        assert!((length(upper.ends[0], upper.ends[1]) - UPPER_ARM).abs() < 1e-4);
        assert!((length(fore.ends[0], fore.ends[1]) - FOREARM).abs() < 1e-4);
        assert!((length(thigh.ends[0], thigh.ends[1]) - THIGH).abs() < 1e-4);
        assert!((length(skeleton.weapon, [0.0; 3]) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn an_arm_raised_forward_points_ahead_and_a_weapon_cocked_square_points_up() {
        let mut pose = Pose::default();
        pose.0[channel::MAIN_ARM] = 90;
        pose.0[channel::WEAPON] = 90;
        let skeleton = solve(&pose.channels());
        let [_, _, upper, ..] = skeleton.bones;
        assert!(skeleton.hands[0][2] > upper.ends[0][2] + 0.3, "ahead");
        assert!(skeleton.hands[0][0] < 0.0, "the main hand is the right one");
        assert!(skeleton.weapon[1] > 0.99, "{:?}", skeleton.weapon);
    }

    #[test]
    fn crossing_segments_touch_and_parallel_ones_keep_their_gap() {
        let (gap, _) = segment_gap(
            [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[0.0, -1.0, 0.0], [0.0, 1.0, 0.0]],
        );
        assert!(gap < 1e-5);
        let (gap, _) = segment_gap(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[0.0, 2.0, 0.0], [1.0, 2.0, 0.0]],
        );
        assert!((gap - 2.0).abs() < 1e-5);
        let (gap, near) = segment_gap(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[3.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        );
        assert!((gap - 2.0).abs() < 1e-5);
        assert_eq!(near, [3.0, 0.0, 0.0]);
    }
}
