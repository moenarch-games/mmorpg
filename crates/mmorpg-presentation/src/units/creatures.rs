//! Procedural creatures with no imported model, fitted to their real content boxes.
use super::{animation::*, kit::*};
use crate::{Draw, colour::shade, geometry::V};
use mmorpg_core::{CreatureFamily, EntitySnapshot};
use std::f64::consts::PI;
struct Parts<'a> {
    id: &'a str,
    r: &'a mut Resources,
    draws: Vec<Draw>,
    dead: bool,
}
impl Parts<'_> {
    fn add(&mut self, n: &str, p: Primitive, c: u32, f: Frame) {
        self.draws.push(self.r.primitive(
            format!("{}-{n}", self.id),
            p,
            if self.dead { shade(c, 0.45) } else { c },
            f,
        ));
    }
    fn bx(&mut self, n: &str, s: V, c: u32, f: Frame) {
        self.add(n, Primitive::Box(s), c, f);
    }
}
pub fn accent(e: &EntitySnapshot, f: CreatureFamily) -> u32 {
    if e.flags.tapped_by_other {
        return 0x8b8b8b;
    }
    match (f, e.flags.hostile) {
        (CreatureFamily::Mirefin, true) => 0xa55a4c,
        (CreatureFamily::Mirefin, false) => 0xb7a553,
        (CreatureFamily::Ogre, true) => 0x8f4a32,
        (CreatureFamily::Ogre, false) => 0xb39a4a,
        (CreatureFamily::Prop, _) => 0x8a6a45,
        _ => 0x4f9d5d,
    }
}
pub fn skeleton(
    r: &mut Resources,
    id: &str,
    placement: Frame,
    half: V,
    loc: Locomotion,
    action: Option<Action>,
    life: Life,
) -> Vec<Draw> {
    const BONE: u32 = 0xd8d0b4;
    const SHADE: u32 = 0x8f8a78;
    humanoid_in(
        r,
        id,
        placement,
        half,
        (BONE, SHADE, BONE, SHADE, Stance::Sword, 0.12),
        None,
        0x9cff7a,
        loc,
        action,
        life,
    )
}

pub fn humanoid(
    r: &mut Resources,
    id: &str,
    placement: Frame,
    half: V,
    family: Option<CreatureFamily>,
    accent: u32,
    loc: Locomotion,
    action: Option<Action>,
    life: Life,
) -> Vec<Draw> {
    let palette = match family {
        Some(CreatureFamily::Mirefin) => {
            (0x4d8e88, 0x4d8e88, 0x3a6f6b, 0x2f5a57, Stance::Sword, 0.25)
        }
        Some(CreatureFamily::Ogre) => (0x7d8a5c, accent, 0x4f4436, 0x34291f, Stance::Sword, 0.18),
        _ => (0xe2cdb8, 0xf1f1f4, 0xf1f1f4, 0xd8d8de, Stance::Staff, 0.),
    };
    humanoid_in(
        r, id, placement, half, palette, family, accent, loc, action, life,
    )
}

/// A humanoid in `palette` (skin, tunic, trousers, boots, stance, hunch).
fn humanoid_in(
    r: &mut Resources,
    id: &str,
    placement: Frame,
    half: V,
    palette: (u32, u32, u32, u32, Stance, f64),
    family: Option<CreatureFamily>,
    accent: u32,
    loc: Locomotion,
    action: Option<Action>,
    life: Life,
) -> Vec<Draw> {
    let dead = life.dead();
    let fall = life.fall();
    let (skin, tunic, trousers, boots, stance, hunch) = palette;
    let [sx, sy, sz] = [half[0] / 0.3, half[1] * 2. / 1.8, half[2] / 0.3];
    let pose = super::animation::action(
        pose(if dead { Locomotion::default() } else { loc }, stance),
        if dead { None } else { action },
    );
    let rt = root(
        placement.p,
        2. * placement.q[1].atan2(placement.q[3]),
        half[1],
        dead.then(|| {
            (
                tilt(-PI / 2. * fall, 0., 0.),
                half[1] + (0.16 * sz - half[1]) * fall,
            )
        }),
    );
    let mut p = Parts {
        id,
        r,
        draws: Vec::new(),
        dead,
    };
    let pelvis = offset(rt, [0., 0.9 * sy + pose.bob, 0.]);
    for (i, name, side) in [(0, "left", 1.), (1, "right", -1.)] {
        let leg = pose.legs[i];
        let hip = child(
            pelvis,
            [side * 0.1 * sx, 0., 0.],
            tilt(-leg.swing, side * leg.spread, 0.),
        );
        p.bx(
            &format!("{name}-leg"),
            [0.15 * sx, 0.78 * sy, 0.17 * sz],
            trousers,
            offset(hip, [0., -0.39 * sy, 0.]),
        );
        p.bx(
            &format!("{name}-boot"),
            [0.16 * sx, 0.1 * sy, 0.27 * sz],
            boots,
            offset(hip, [0., -0.83 * sy, 0.04 * sz]),
        );
    }
    let spine = child(
        pelvis,
        [0., 0.04 * sy, 0.],
        tilt(pose.lean + hunch, 0., pose.twist),
    );
    let breathe = 1. + pose.breathe;
    p.bx(
        "torso",
        [0.42 * sx * breathe, 0.56 * sy, 0.24 * sz * breathe],
        tunic,
        offset(spine, [0., 0.28 * sy, 0.]),
    );
    let neck = child(spine, [0., 0.58 * sy, 0.], tilt(pose.head_pitch, 0., 0.));
    let head = offset(neck, [0., 0.12 * sy, 0.01 * sz]);
    p.add("head", Primitive::Ball(0.125 * sy), skin, head);
    let mut hands = [rt; 2];
    let mut fore = [rt; 2];
    for (i, name, side) in [(0, "left", 1.), (1, "right", -1.)] {
        let a = pose.arms[i];
        let shoulder = child(
            spine,
            [side * 0.22 * sx, 0.5 * sy, 0.],
            tilt(-a.swing, side * a.spread * 0.4, 0.),
        );
        p.bx(
            &format!("{name}-arm"),
            [0.085 * sx, 0.28 * sy, 0.09 * sz],
            tunic,
            offset(shoulder, [0., -0.14 * sy, 0.]),
        );
        let elbow = child(shoulder, [0., -0.28 * sy, 0.], tilt(-a.elbow, 0., 0.));
        fore[i] = elbow;
        p.bx(
            &format!("{name}-forearm"),
            [0.075 * sx, 0.27 * sy, 0.08 * sz],
            skin,
            offset(elbow, [0., -0.135 * sy, 0.]),
        );
        hands[i] = offset(elbow, [0., -0.29 * sy, 0.]);
        p.add(
            &format!("{name}-hand"),
            Primitive::Ball(0.045 * sy),
            skin,
            hands[i],
        );
    }
    match family {
        Some(CreatureFamily::Ogre) => {
            p.bx(
                "club",
                [0.09 * sx, 0.55 * sy, 0.09 * sz],
                0x5a3e28,
                child(hands[1], [0., -0.22 * sy, 0.05 * sz], tilt(0.35, 0., 0.)),
            );
        }
        Some(CreatureFamily::Mirefin) => {
            for (i, (z, h)) in [(0.06, 0.14), (-0.02, 0.19), (-0.1, 0.13)]
                .into_iter()
                .enumerate()
            {
                p.bx(
                    &format!("fin-{i}"),
                    [0.03 * sx, h * sy, 0.07 * sz],
                    0x2f9a8f,
                    child(
                        head,
                        [0., (0.11 + h / 2.) * sy, z * sz],
                        tilt(-0.35, 0., 0.),
                    ),
                );
            }
            for (i, name, side) in [(0, "left", 1.), (1, "right", -1.)] {
                p.bx(
                    &format!("eye-{name}"),
                    [0.045 * sx, 0.045 * sy, 0.04 * sz],
                    accent,
                    offset(head, [side * 0.07 * sx, 0.05 * sy, 0.1 * sz]),
                );
                p.bx(
                    &format!("fin-{name}"),
                    [0.02 * sx, 0.18 * sy, 0.12 * sz],
                    0x2f9a8f,
                    offset(fore[i], [side * 0.03 * sx, -0.1 * sy, 0.]),
                );
            }
            p.bx(
                "harness",
                [0.45 * sx, 0.24 * sy, 0.27 * sz],
                accent,
                offset(spine, [0., 0.36 * sy, 0.]),
            );
            p.bx(
                "loincloth",
                [0.3 * sx, 0.24 * sy, 0.03 * sz],
                accent,
                offset(pelvis, [0., -0.14 * sy, 0.1 * sz]),
            );
        }
        _ => {
            p.bx(
                "robe",
                [0.4 * sx, 0.8 * sy, 0.28 * sz],
                0xf7f7fa,
                offset(pelvis, [0., -0.4 * sy, 0.]),
            );
            p.add(
                "hood",
                Primitive::Ball(0.145 * sy),
                0xe4e6ee,
                offset(head, [0., 0.015 * sy, -0.035 * sz]),
            );
            p.bx(
                "sash",
                [0.44 * sx, 0.06 * sy, 0.27 * sz],
                0x9fc4e8,
                offset(spine, [0., 0.08 * sy, 0.]),
            );
            p.add(
                "orb",
                Primitive::Ball(0.05 * sy),
                0xbfe8ff,
                offset(hands[1], [0., -0.03 * sy, 0.01 * sz]),
            );
        }
    }
    p.draws
}
