//! Wolf motion sampled from the shipped model by web/scripts/bake-wolf.ts.
//! Positions are millimetres in the standing wolf's frame, 15 points per source frame.
use crate::figure::{Capsule, Stand, V, add, scaled, sub};
use crate::foe::{Foe, FoeKind, Way};

/// These same bytes enter the authored sandbox's content fingerprint.
pub const SAMPLES: &[u8; 152 * 15 * 6] = include_bytes!("../../../content/fight/wolf.bin");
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
            let at = ((self.first + frame) * 15 + joint) * 6;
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

    pub(crate) fn body(self, stand: &Stand) -> [Capsule; 8] {
        let [
            back,
            chest,
            neck,
            head,
            nose,
            fl,
            fp,
            fr,
            fq,
            bl,
            bp,
            br,
            bq,
            tail,
            tip,
        ] = std::array::from_fn(|i| stand.point(self.point(i)));
        let cap = |a, b, r| Capsule { a, b, r };
        [
            cap(back, chest, 0.158),
            cap(chest, neck, 0.118),
            cap(fl, fp, 0.049),
            cap(fr, fq, 0.049),
            cap(bl, bp, 0.059),
            cap(br, bq, 0.059),
            cap(tail, tip, 0.043),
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
                8. * (1. - f32::from(self.flinch) / f32::from(crate::foe::FLINCH_TICKS))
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
