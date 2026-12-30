//! Wolf motion sampled from the shipped model by web/scripts/bake-wolf.ts.
//! Positions are millimetres in the standing wolf's frame, 20 points per source frame.
use crate::figure::{Capsule, Part, Stand, V, add, scaled, sub};
use crate::foe::{Foe, FoeKind, Way};

const ANCHORS: usize = 20;
/// Each animated chain contributes two contiguous volumes, root to tip.
pub const PARTS: [Part; 13] = [
    Part::Torso,
    Part::Head,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Tail,
    Part::Tail,
    Part::Head,
];

/// These same bytes enter the authored sandbox's content fingerprint.
pub const SAMPLES: &[u8; 152 * ANCHORS * 6] = include_bytes!("../../../content/fight/wolf.bin");
/// The wolf's paws to ear tips at rest, in metres.
pub const HEIGHT: f32 = 0.9;
/// Radius around the last part of the muzzle that can deal damage.
pub const JAW_RADIUS: f32 = 0.065;

/// Clip, time and root shared by hit testing and the skinned model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub clip: &'static str,
    pub seconds: f32,
    pub feet: V,
    pub forward: [f32; 2],
    first: usize,
    frame: f32,
}

fn mix(a: V, b: V, t: f32) -> V {
    add(a, scaled(sub(b, a), t))
}

impl Pose {
    fn point(self, joint: usize) -> V {
        let read = |frame: usize| {
            let at = ((self.first + frame) * ANCHORS + joint) * 6;
            std::array::from_fn(|axis| {
                let i = at + axis * 2;
                f32::from(i16::from_le_bytes([SAMPLES[i], SAMPLES[i + 1]])) / 1000.
            })
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let start = libm::floorf(self.frame) as usize;
        let fraction = self.frame - libm::floorf(self.frame);
        let a = read(start);
        if fraction == 0. {
            a
        } else {
            mix(a, read(start + 1), fraction)
        }
    }

    pub(crate) fn body(self, stand: &Stand) -> [Capsule; PARTS.len()] {
        // Sample each joint once. Both segments meet at the identical world point.
        let points: [V; ANCHORS] = std::array::from_fn(|i| stand.point(self.point(i)));
        let [back, chest, neck, head, nose, ..] = points;
        let cap = |a, b, r| Capsule { a, b, r };
        let chain = |i: usize, upper, lower| {
            [
                cap(points[i], points[i + 1], upper),
                cap(points[i + 1], points[i + 2], lower),
            ]
        };
        let [front_left, left_shin] = chain(5, 0.057, 0.042);
        let [front_right, right_shin] = chain(8, 0.057, 0.042);
        let [back_left, left_hock] = chain(11, 0.075, 0.042);
        let [back_right, right_hock] = chain(14, 0.075, 0.042);
        let [tail, tip] = chain(17, 0.050, 0.034);
        [
            cap(back, chest, 0.158),
            cap(chest, neck, 0.118),
            front_left,
            left_shin,
            front_right,
            right_shin,
            back_left,
            left_hock,
            back_right,
            right_hock,
            tail,
            tip,
            cap(mix(neck, head, 0.65), mix(head, nose, 0.58), 0.103),
        ]
    }

    pub(crate) fn jaw(self, stand: &Stand) -> Capsule {
        let head = self.point(3);
        let nose = self.point(4);
        Capsule {
            a: stand.point(mix(head, nose, 0.48)),
            b: stand.point(mix(head, nose, 0.88)),
            r: JAW_RADIUS,
        }
    }
}

impl Foe {
    /// Play the source clips on the simulation clock. Only the attack phases are
    /// retimed to the wind-up, contact and recovery of the equipped rules.
    #[must_use]
    pub fn wolf_pose(&self, kind: &FoeKind, stand: &Stand) -> Option<Pose> {
        if !kind.sampled_wolf {
            return None;
        }
        let (clip, first, frame) = if !self.alive {
            ("Death", 126, (f32::from(self.fallen) * 0.4).min(25.))
        } else if let Some((attack, tick)) = self.doing(kind)
            && let Way::Lunge(m) = &attack.way
            && (tick <= m.wind + m.lunge || self.flinch == 0)
        {
            let phase =
                |elapsed: u16, duration: u16| f32::from(elapsed) / f32::from(duration.max(1));
            let frame = if tick <= m.wind {
                5. * phase(tick, m.wind)
            } else if tick <= m.wind + m.lunge {
                5. + 4. * phase(tick - m.wind, m.lunge)
            } else {
                9. + 12. * phase(tick - m.wind - m.lunge, m.recover)
            };
            ("Attack_A", 95, frame.min(21.))
        } else if self.flinch > 0 {
            (
                "Hit",
                117,
                8. * (1. - f32::from(self.flinch) / f32::from(crate::fighter::FLINCH_TICKS))
                    .clamp(0., 1.),
            )
        } else if self.moving > 0.05 {
            ("Run", 81, self.gait % 13.)
        } else {
            ("Idle", 0, self.gait % 80.)
        };
        Some(Pose {
            clip,
            first,
            frame,
            seconds: frame / 24.,
            feet: stand.feet,
            forward: stand.forward,
        })
    }
}
