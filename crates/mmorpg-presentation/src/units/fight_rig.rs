//! Map the public fighter's lines onto a dressed humanoid, relative to its feet.
//! The skin keeps its bind rotations. Contacts and strike sampling stay in sim-fight.
use super::{
    kit::{Frame, Q, from_axes, qm, qr},
    sword::{between, blend, conjugate},
};
use crate::geometry::{V, add, cross, norm, sub};

/// The kit's ordinary striking implement and the stock used for a bolt wind-up.
#[must_use]
pub const fn foe_weapon(crossbow: bool) -> &'static str {
    if crossbow {
        super::imported::CROSSBOW_ITEM
    } else {
        "equipment.mace.club"
    }
}

pub const JOINTS: [&str; 18] = [
    "pelvis",
    "spine_01",
    "spine_02",
    "spine_03",
    "neck_01",
    "Head",
    "upperarm_r",
    "lowerarm_r",
    "hand_r",
    "upperarm_l",
    "lowerarm_l",
    "hand_l",
    "thigh_r",
    "calf_r",
    "foot_r",
    "thigh_l",
    "calf_l",
    "foot_l",
];

/// Joint centres and grip offsets in metres, bind rotations in figure space.
pub struct Bind {
    pub joints: [Frame; 18],
    pub grips: [V; 2],
    pub sockets: [Q; 2],
}

/// Shared dressed model space. Placement scales the result to the fighter's stature.
pub const BIND_HEIGHT: f32 = 1.8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CombatPose {
    Player(mmorpg_core::FightPose),
    Foe(mmorpg_core::FoePose),
}

impl Bind {
    /// An idle or walking fighter keeps the presentation clip outside the arms.
    /// Traversal and emotes keep the entire clip and never call this method.
    #[must_use]
    pub fn fit(&self, pose: &CombatPose) -> Option<[Option<Frame>; 18]> {
        let (parts, clip, at_rest) = match pose {
            CombatPose::Player(pose) => {
                let body = pose.local_skeleton()?;
                (body.parts, body.clip, body.at_rest)
            }
            CombatPose::Foe(pose) => (pose.local_parts(BIND_HEIGHT)?, None, false),
        };
        let metres =
            |v: [f32; 3]| v.map(|value| f64::from(value) / f64::from(mmorpg_core::UNITS_PER_METRE));
        let bones = &parts.capsules;
        let start = |i: usize| metres(bones[i].a);
        let end = |i: usize| metres(bones[i].b);
        let basis = |right: usize, left: usize| {
            let x = norm(sub(start(left), start(right)));
            let up = sub(end(1), start(1));
            let z = norm(cross(x, up));
            from_axes(x, cross(z, x), z)
        };
        let hips = basis(6, 8);
        let chest = basis(2, 4);
        let sampled = clip.and_then(|(frame, _)| mmorpg_core::sim_fight::clip::turns(frame));
        let turn = |index: usize, procedural: Q| {
            sampled
                .as_ref()
                .map_or(procedural, |turns| turns[index].map(f64::from))
        };
        let bind = &self.joints;
        let mut fitted = [None; 18];
        if !at_rest {
            let mut last = start(1);
            for i in 0..6 {
                let base = match i {
                    0..=3 => blend(hips, chest, i as f64 / 3.),
                    _ => qm(
                        between(qr(chest, [0., 1., 0.]), sub(end(0), start(0))),
                        chest,
                    ),
                };
                let delta = turn(i, base);
                let p = match i {
                    0 => start(1),
                    5 => start(0),
                    _ => add(last, qr(turn(i - 1, base), sub(bind[i].p, bind[i - 1].p))),
                };
                fitted[i] = Some(Frame {
                    p,
                    q: qm(delta, bind[i].q),
                });
                last = p;
            }
        }
        for limb in 0..if at_rest { 2 } else { 4 } {
            let joint = 6 + limb * 3;
            let bone = 2 + limb * 2;
            let base = if limb < 2 { chest } else { hips };
            let mut delta = base;
            for step in 0..2 {
                let i = joint + step;
                let axis = qr(base, sub(bind[i + 1].p, bind[i].p));
                let direction = sub(end(bone + step), start(bone + step));
                delta = turn(i, qm(between(axis, direction), base));
                fitted[i] = Some(Frame {
                    p: start(bone + step),
                    q: qm(delta, bind[i].q),
                });
            }
            let i = joint + 2;
            let mut p = end(bone + 1);
            let mut q = qm(turn(i, if limb < 2 { delta } else { hips }), bind[i].q);
            if limb < 2 {
                // A sampled wrist carries the absolute orientation of the item socket.
                if let Some(turns) = sampled.as_ref() {
                    q = qm(turns[i].map(f64::from), conjugate(self.sockets[limb]));
                }
                p = sub(p, qr(q, self.grips[limb]));
            }
            fitted[i] = Some(Frame { p, q });
        }
        Some(fitted)
    }
}
