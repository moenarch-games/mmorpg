//! The fighter's body (#1904, Atlas 5.2.i1896-19): one skeleton of joint-to-joint capsules,
//! posed from a handful of joint angles.
//!
//! [`solve`] turns a pose ([`Channels`]) into the [`Skeleton`]: ten capsules that share their
//! joints (thigh and shin meet in the knee, upper arm and forearm in the elbow), the two hands,
//! and the directions a weapon or a shield is held along. [`parts`] places that skeleton where a
//! body stands ([`Stand`]) and adds its [`Gear`]: the weapon's line, where a shot leaves, the
//! off forearm's line and a shield's disc. The weapon is fixed in its hand, so wherever a pose
//! puts the hand, the weapon is there too. Everything a fight reads comes from this one solve:
//! the volumes an attack lands on, the line a blade strikes along, the point a shot leaves from
//! and what a view draws.
//!
//! The body's frame has its left at +X, up at +Y and forward at +Z, with the lowest point of
//! the body on the ground at the origin; lengths are shares of the body's height. Angles are
//! degrees. The world is metres. Sine and cosine are `libm`'s, so every host solves alike.

use serde::Deserialize;

/// A point or direction.
pub type V = [f32; 3];

/// How many angles a pose has.
pub const CHANNELS: usize = 25;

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
    /// The main (right) arm, four angles: raised from hanging through forward to overhead,
    /// swung away from the body's middle, bent at the elbow in the arm's upright plane, and
    /// folded at the elbow level across the body.
    pub const MAIN_ARM: usize = 7;
    /// The off (left) arm, as the main arm.
    pub const OFF_ARM: usize = 11;
    /// The main hand's weapon, two angles: cocked up from the forearm's line, and fanned
    /// outward.
    pub const WEAPON: usize = 15;
    /// The main-side (right) leg, three angles: swung forward at the hip, spread outward, bent
    /// at the knee.
    pub const MAIN_LEG: usize = 17;
    /// The off-side (left) leg, as the main leg.
    pub const OFF_LEG: usize = 20;
    /// A second weapon in the off hand, as the main hand's.
    pub const OFF_WEAPON: usize = 23;
}

/// A pose: degrees per channel.
pub type Channels = [f32; CHANNELS];

/// The body standing straight with its arms hanging.
pub const STRAIGHT: Channels = [0.0; CHANNELS];

/// `a` moved `share` of the way to `b`.
#[must_use]
pub fn mix(a: &Channels, b: &Channels, share: f32) -> Channels {
    let mut out = *a;
    for (value, &to) in out.iter_mut().zip(b) {
        *value += (to - *value) * share;
    }
    out
}

/// A pose that names only some channels; the rest stay what it is laid over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Patch {
    named: u32,
    values: Channels,
}

impl Patch {
    /// Names the channels from `at` on.
    pub fn set(&mut self, at: usize, values: &[f32]) {
        for (offset, &value) in values.iter().enumerate() {
            self.named |= 1 << (at + offset);
            self.values[at + offset] = value;
        }
    }

    /// The patch laid over `base`.
    #[must_use]
    pub fn over(&self, base: &Channels) -> Channels {
        let mut out = *base;
        for (index, value) in out.iter_mut().enumerate() {
            if self.named & (1 << index) != 0 {
                *value = self.values[index];
            }
        }
        out
    }
}

/// How a pose is approached.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "kebab-case")]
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

/// A capsule: the volume within `r` of the segment from `a` to `b`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Capsule {
    pub a: V,
    pub b: V,
    pub r: f32,
}

/// Which part of the body a capsule is.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Part {
    Head,
    Torso,
    Arm,
    Leg,
    /// A beast's tail (#1916).
    Tail,
}

/// The capsules of a body.
pub const BONES: usize = 10;

/// What each capsule of a [`Skeleton`] is, in its order: head, torso, the main arm's upper arm
/// and forearm, the off arm's, the main leg's thigh and shin, the off leg's.
pub const BONE_PARTS: [Part; BONES] = [
    Part::Head,
    Part::Torso,
    Part::Arm,
    Part::Arm,
    Part::Arm,
    Part::Arm,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Leg,
];

/// A solved pose, in the body's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skeleton {
    pub bones: [Capsule; BONES],
    /// The main and the off hand.
    pub hands: [V; 2],
    /// The main and the off elbow.
    pub elbows: [V; 2],
    /// The unit direction the main hand's weapon points along.
    pub weapon: V,
    /// The unit direction a second weapon in the off hand points along.
    pub off_weapon: V,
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
const HEAD_RADIUS: f32 = 0.08;
const TORSO_RADIUS: f32 = 0.095;
const UPPER_ARM_RADIUS: f32 = 0.042;
const FOREARM_RADIUS: f32 = 0.037;
const THIGH_RADIUS: f32 = 0.056;
const SHIN_RADIUS: f32 = 0.046;

pub(crate) const RADII: [f32; BONES] = [
    HEAD_RADIUS,
    TORSO_RADIUS,
    UPPER_ARM_RADIUS,
    FOREARM_RADIUS,
    UPPER_ARM_RADIUS,
    FOREARM_RADIUS,
    THIGH_RADIUS,
    SHIN_RADIUS,
    THIGH_RADIUS,
    SHIN_RADIUS,
];

const DOWN: V = [0.0, -1.0, 0.0];
const FORWARD: V = [0.0, 0.0, 1.0];

fn turn(degrees: f32) -> (f32, f32) {
    let radians = degrees * (core::f32::consts::PI / 180.0);
    (libm::sinf(radians), libm::cosf(radians))
}

/// `v` raised by `degrees`: down turns to forward, forward to up.
pub(crate) fn raised(v: V, degrees: f32) -> V {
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

pub(crate) fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scaled(v: V, by: f32) -> V {
    [v[0] * by, v[1] * by, v[2] * by]
}

pub(crate) fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn length(v: V) -> f32 {
    libm::sqrtf(dot(v, v))
}

/// `v` at length one; a vector of no length stays as it is.
pub(crate) fn unit(v: V) -> V {
    let long = length(v);
    if long > 0.0 { scaled(v, 1.0 / long) } else { v }
}

/// Where an arm reaches from its `shoulder` toward `target`: its elbow, bent toward `pole`,
/// and its hand, which is on the target when that is in reach.
fn reach(shoulder: V, target: V, pole: V) -> (V, V) {
    let to = sub(target, shoulder);
    let far = length(to);
    let along = if far > 1e-6 {
        scaled(to, 1.0 / far)
    } else {
        DOWN
    };
    let far = far.clamp(
        (UPPER_ARM - FOREARM).abs() + 1e-4,
        UPPER_ARM + FOREARM - 1e-4,
    );
    // The elbow sits on the circle where the two bones' spheres meet.
    let foot = (UPPER_ARM * UPPER_ARM - FOREARM * FOREARM + far * far) / (2.0 * far);
    let out = libm::sqrtf((UPPER_ARM * UPPER_ARM - foot * foot).max(0.0));
    let aside = unit(sub(pole, scaled(along, dot(pole, along))));
    (
        add(add(shoulder, scaled(along, foot)), scaled(aside, out)),
        add(shoulder, scaled(along, far)),
    )
}

/// Bends both knees until the hips are `drop` lower, in shares of the height, with each foot
/// left where the pose has it under the body.
pub(crate) fn crouch(pose: &mut Channels, drop: f32) {
    const {
        assert!(THIGH == SHIN, "an even leg bends half at the hip");
    }
    if drop <= 0.0 {
        return;
    }
    for leg in [channel::MAIN_LEG, channel::OFF_LEG] {
        let (thigh, shin) = (turn(pose[leg]), turn(pose[leg] - pose[leg + 2]));
        // The foot from the hip: ahead, and down in the leg's own plane, which tips outward.
        let ahead = THIGH * thigh.0 + SHIN * shin.0;
        let long = THIGH * thigh.1 + SHIN * shin.1;
        let spread = turn(pose[leg + 1]);
        let (out, down) = (long * spread.0, (long * spread.1 - drop).max(0.1));
        pose[leg + 1] = libm::atan2f(out, down).to_degrees();
        let down = libm::hypotf(out, down);
        let far = libm::hypotf(ahead, down).min(THIGH + SHIN);
        // The knee points forward: it bends by twice what the thigh lifts off the foot's line.
        let half = libm::acosf(far / (THIGH + SHIN)).to_degrees();
        pose[leg] = libm::atan2f(ahead, down).to_degrees() + half;
        pose[leg + 2] = 2.0 * half;
    }
}

/// The skeleton `pose` gives, standing on the ground at the origin.
///
/// `grip` is for a weapon held in both hands: how far along the weapon from the main hand the
/// off hand holds it, in shares of the height. The off arm then reaches for that point,
/// whatever its own channels say.
#[must_use]
pub fn solve(pose: &Channels, grip: Option<f32>) -> Skeleton {
    use channel::{
        ADVANCE, HEAD, LEAN, MAIN_ARM, MAIN_LEG, OFF_ARM, OFF_LEG, OFF_WEAPON, SPIN, TILT, TUMBLE,
        TWIST, WEAPON,
    };
    // The whole body spins about its upright axis and tumbles about its hips.
    let whole = |v: V| turned(raised(v, -pose[TUMBLE]), pose[SPIN]);
    let torso = |v: V| {
        whole(turned(
            raised(tipped(v, pose[TILT]), -pose[LEAN]),
            pose[TWIST],
        ))
    };
    let hips = [0.0, 0.0, pose[ADVANCE] * 0.01];
    let chest = add(hips, torso([0.0, SPINE, 0.0]));
    let head = add(chest, torso(raised([0.0, NECK, 0.0], -pose[HEAD])));
    // The head's capsule runs from partway up the neck, so the neck is covered too.
    let neck = add(chest, torso(raised([0.0, NECK * 0.6, 0.0], -pose[HEAD])));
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
    let (off_shoulder, mut off_elbow, mut off_hand) = arm(1.0, OFF_ARM);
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
    let off_weapon = torso(turned(
        raised(DOWN, off_line + pose[OFF_WEAPON]),
        off_swing + pose[OFF_WEAPON + 1],
    ));
    if let Some(grip) = grip {
        let held = add(main_hand, scaled(weapon, grip));
        (off_elbow, off_hand) = reach(off_shoulder, held, torso([0.5, -1.0, -0.4]));
    }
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
    let bone = |a: V, b: V, r: f32| Capsule { a, b, r };
    let mut skeleton = Skeleton {
        bones: [
            bone(neck, head, HEAD_RADIUS),
            bone(hips, chest, TORSO_RADIUS),
            bone(main_shoulder, main_elbow, UPPER_ARM_RADIUS),
            bone(main_elbow, main_hand, FOREARM_RADIUS),
            bone(off_shoulder, off_elbow, UPPER_ARM_RADIUS),
            bone(off_elbow, off_hand, FOREARM_RADIUS),
            bone(main_hip, main_knee, THIGH_RADIUS),
            bone(main_knee, main_foot, SHIN_RADIUS),
            bone(off_hip, off_knee, THIGH_RADIUS),
            bone(off_knee, off_foot, SHIN_RADIUS),
        ],
        hands: [main_hand, off_hand],
        elbows: [main_elbow, off_elbow],
        weapon,
        off_weapon,
        stave,
        face,
    };
    // The body stands on its lowest point.
    let lowest = skeleton
        .bones
        .iter()
        .flat_map(|bone| [bone.a[1] - bone.r, bone.b[1] - bone.r])
        .fold(f32::INFINITY, f32::min);
    let lift = |v: &mut V| v[1] -= lowest;
    for bone in &mut skeleton.bones {
        lift(&mut bone.a);
        lift(&mut bone.b);
    }
    skeleton.hands.iter_mut().for_each(lift);
    skeleton.elbows.iter_mut().for_each(lift);
    skeleton
}

/// Where a body stands in the world: its feet, the unit vectors of its left and its forward on
/// the ground (x, z), and its height, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub feet: V,
    pub left: [f32; 2],
    pub forward: [f32; 2],
    pub height: f32,
}

impl Stand {
    /// A stand at `feet` facing the unit direction `forward` (x, z). The left is the facing
    /// turned a quarter: a body facing +Z has its left at +X.
    #[must_use]
    pub fn new(feet: V, forward: [f32; 2], height: f32) -> Self {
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

    /// A point of the body's frame in the world.
    #[must_use]
    pub fn point(&self, v: V) -> V {
        add(self.feet, scaled(self.direction(v), self.height))
    }
}

/// The height the gear's lengths are written for; a taller body's weapon is longer in
/// proportion.
pub const REFERENCE_HEIGHT: f32 = 1.8;

/// What a weapon is on the skeleton.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum GearKind {
    Blade,
    Axe,
    /// A short haft with a heavy head at its end.
    Mace,
    /// A foe's plain club: a haft as thick as its blow (#1916).
    Club,
    Staff,
    Wand,
    /// Held upright in the off hand, drawn with the main hand: a shot leaves the off hand.
    Bow,
    /// Empty hands: the weapon's line has no length and lies in the main hand.
    #[serde(rename = "fists")]
    None,
}

/// The weapon a fighter holds, in metres on a body of [`REFERENCE_HEIGHT`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gear {
    pub kind: GearKind,
    pub length: f32,
    /// How thick the path it strikes along is, each side of its line.
    pub thick: f32,
    /// How much of its length lies behind the main hand.
    pub butt: f32,
    /// A second one of it in the off hand.
    pub dual: bool,
    /// Held in both hands: the off hand grips it `off_grip` along from the main hand.
    pub two_handed: bool,
    pub off_grip: f32,
    /// A shield on the off forearm.
    pub shield: bool,
}

/// Which limb a motion strikes with.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Limb {
    /// The weapon in the main hand.
    #[default]
    Weapon,
    /// The off forearm and what it carries: a shield bash.
    OffArm,
    /// The second weapon, in the off hand.
    OffWeapon,
    /// Both weapons at once.
    Both,
}

/// A line of a limb, from its base to its tip.
pub type Line = [V; 2];

/// The one or two lines a limb strikes along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lines {
    lines: [Line; 2],
    count: usize,
}

impl core::ops::Deref for Lines {
    type Target = [Line];

    fn deref(&self) -> &[Line] {
        &self.lines[..self.count]
    }
}

/// A shield's disc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shield {
    pub centre: V,
    /// The unit direction it faces.
    pub normal: V,
    pub radius: f32,
}

/// A posed body and its gear in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    /// What an attack lands on, in [`BONE_PARTS`] order.
    pub capsules: [Capsule; BONES],
    /// The main hand.
    pub hand: V,
    /// The off hand.
    pub off: V,
    /// The weapon's line. A bow's is its stave, through the off hand.
    pub weapon: Line,
    /// The second weapon's line, in the off hand.
    pub weapon2: Option<Line>,
    /// Where a shot leaves the weapon: its tip, or a bow's hand.
    pub muzzle: V,
    /// The off forearm's line, reaching a little past the hand: what a bash strikes with.
    pub off_arm: Line,
    pub shield: Option<Shield>,
}

impl Parts {
    /// The lines `limb` strikes along. A body without a second weapon strikes with its one.
    #[must_use]
    pub fn limb(&self, limb: Limb) -> Lines {
        let one = |line| Lines {
            lines: [line; 2],
            count: 1,
        };
        match (limb, self.weapon2) {
            (Limb::OffArm, _) => one(self.off_arm),
            (Limb::OffWeapon, Some(second)) => one(second),
            (Limb::Both, Some(second)) => Lines {
                lines: [self.weapon, second],
                count: 2,
            },
            _ => one(self.weapon),
        }
    }
}

/// How far past the off hand a bash reaches, and a shield's place and size on the forearm.
const BASH_REACH: f32 = 0.3;
const SHIELD_ALONG: f32 = 0.6;
const SHIELD_OUT: f32 = 0.06;
const SHIELD_RADIUS: f32 = 0.32;

/// The body in `pose` where `stand` puts it, holding `gear`.
#[must_use]
pub fn parts(pose: &Channels, stand: &Stand, gear: &Gear) -> Parts {
    let grip = gear.two_handed.then_some(gear.off_grip / stand.height);
    let skeleton = solve(pose, grip);
    equipped(&skeleton, stand, gear)
}

pub(crate) fn equipped(skeleton: &Skeleton, stand: &Stand, gear: &Gear) -> Parts {
    let capsules = skeleton.bones.map(|bone| Capsule {
        a: stand.point(bone.a),
        b: stand.point(bone.b),
        r: bone.r * stand.height,
    });
    let hand = stand.point(skeleton.hands[0]);
    let off = stand.point(skeleton.hands[1]);
    let along = |from: V, direction: V, by: f32| add(from, scaled(direction, by));
    let (weapon, weapon2, muzzle);
    if gear.kind == GearKind::Bow {
        let stave = stand.direction(skeleton.stave);
        weapon = [
            along(off, stave, -0.5 * gear.length),
            along(off, stave, 0.5 * gear.length),
        ];
        weapon2 = None;
        muzzle = off;
    } else {
        let direction = stand.direction(skeleton.weapon);
        let scale = stand.height / REFERENCE_HEIGHT;
        let butt = gear.butt * scale;
        weapon = [
            along(hand, direction, -butt),
            along(hand, direction, gear.length * scale - butt),
        ];
        weapon2 = gear.dual.then(|| {
            let second = stand.direction(skeleton.off_weapon);
            [off, along(off, second, gear.length * scale)]
        });
        muzzle = weapon[1];
    }
    let elbow = stand.point(skeleton.elbows[1]);
    let forearm = unit(sub(off, elbow));
    let shield = gear.shield.then(|| {
        let normal = stand.direction(skeleton.face);
        let on_arm = add(elbow, scaled(sub(off, elbow), SHIELD_ALONG));
        Shield {
            centre: along(on_arm, normal, SHIELD_OUT),
            normal,
            radius: SHIELD_RADIUS,
        }
    });
    Parts {
        capsules,
        hand,
        off,
        weapon,
        weapon2,
        muzzle,
        off_arm: [elbow, along(off, forearm, BASH_REACH)],
        shield,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apart(a: V, b: V) -> f32 {
        length(sub(a, b))
    }

    #[test]
    fn a_resting_body_stands_one_height_tall_on_the_ground() {
        let skeleton = solve(&STRAIGHT, None);
        // The bones add up to one height; the head's and the feet's radii stand a little out.
        let top = skeleton.bones[0].b[1] + skeleton.bones[0].r;
        assert!((top - 1.0).abs() < 0.03, "{top}");
        let lowest = skeleton
            .bones
            .iter()
            .flat_map(|bone| [bone.a[1] - bone.r, bone.b[1] - bone.r])
            .fold(f32::INFINITY, f32::min);
        assert!(lowest.abs() < 1e-5);
    }

    #[test]
    fn limbs_share_their_joints_and_keep_their_length_in_every_pose() {
        let mut pose = STRAIGHT;
        for (index, value) in pose.iter_mut().enumerate() {
            *value = ((index * 37) % 160) as f32 - 60.0;
        }
        let skeleton = solve(&pose, None);
        let [_, _, upper, fore, off_upper, off_fore, thigh, shin, ..] = skeleton.bones;
        assert_eq!(upper.b, fore.a, "the elbow");
        assert_eq!(off_upper.b, off_fore.a);
        assert_eq!(thigh.b, shin.a, "the knee");
        assert_eq!(fore.b, skeleton.hands[0], "the hand ends the forearm");
        assert!((apart(upper.a, upper.b) - UPPER_ARM).abs() < 1e-4);
        assert!((apart(fore.a, fore.b) - FOREARM).abs() < 1e-4);
        assert!((apart(thigh.a, thigh.b) - THIGH).abs() < 1e-4);
        assert!((length(skeleton.weapon) - 1.0).abs() < 1e-4);
        assert!((length(skeleton.off_weapon) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn an_arm_raised_forward_points_ahead_and_a_weapon_cocked_square_points_up() {
        let mut pose = STRAIGHT;
        pose[channel::MAIN_ARM] = 90.0;
        pose[channel::WEAPON] = 90.0;
        let skeleton = solve(&pose, None);
        let [_, _, upper, ..] = skeleton.bones;
        assert!(skeleton.hands[0][2] > upper.a[2] + 0.3, "ahead");
        assert!(skeleton.hands[0][0] < 0.0, "the main hand is the right one");
        assert!(skeleton.weapon[1] > 0.99, "{:?}", skeleton.weapon);
    }

    #[test]
    fn a_two_handed_grip_takes_the_off_hand_to_the_weapon_and_keeps_the_arm_whole() {
        let mut pose = STRAIGHT;
        // The main hand before the chest, its weapon cocked up.
        pose[channel::MAIN_ARM..channel::MAIN_ARM + 3].copy_from_slice(&[60.0, -35.0, 50.0]);
        pose[channel::WEAPON] = 60.0;
        let [_, _, _, _, off_upper, off_fore, ..] = solve(&pose, None).bones;
        assert!(
            apart(off_fore.b, off_upper.a) > 0.3,
            "the arm hangs straight"
        );
        // A grip beside the main hand is within the off arm's reach, one far up the weapon is
        // not: the hand then stretches toward it.
        for (grip, within) in [(0.02, true), (0.6, false)] {
            let skeleton = solve(&pose, Some(grip));
            let held = add(skeleton.hands[0], scaled(skeleton.weapon, grip));
            let [_, _, _, _, off_upper, off_fore, ..] = skeleton.bones;
            let short = apart(off_upper.a, held) - (UPPER_ARM + FOREARM);
            assert_eq!(short < 0.0, within, "{grip}: {short}");
            let gap = apart(skeleton.hands[1], held);
            assert!((gap - short.max(0.0)).abs() < 2e-4, "{grip}: {gap} {short}");
            assert_eq!(off_upper.b, off_fore.a, "the elbow");
            assert_eq!(off_fore.b, skeleton.hands[1]);
            assert!((apart(off_upper.a, off_upper.b) - UPPER_ARM).abs() < 1e-4);
            assert!((apart(off_fore.a, off_fore.b) - FOREARM).abs() < 1e-4);
        }
    }

    #[test]
    fn an_arm_keeps_its_bones_when_its_target_is_too_near() {
        let skeleton = solve(&STRAIGHT, Some(0.0));
        let [_, _, _, _, off_upper, off_fore, ..] = skeleton.bones;
        assert_eq!(off_upper.b, off_fore.a, "the elbow");
        assert!((apart(off_upper.a, off_upper.b) - UPPER_ARM).abs() < 1e-4);
        assert!((apart(off_fore.a, off_fore.b) - FOREARM).abs() < 1e-4);
    }

    #[test]
    fn a_stand_puts_the_left_a_quarter_turn_from_the_facing() {
        let stand = Stand::new([2.0, 0.0, 3.0], [0.0, 1.0], 2.0);
        assert_eq!(stand.point([0.5, 1.0, 0.25]), [3.0, 2.0, 3.5]);
        let stand = Stand::new([0.0; 3], [0.0, -1.0], 1.0);
        assert_eq!(stand.point([1.0, 0.0, 1.0]), [-1.0, 0.0, -1.0]);
    }
}
