//! Offline sampled combat motion. The renderer never supplies a joint or decides contact.
//! One sample per tick, with interpolation for the six substeps of a weapon sweep.
//! See web/scripts/bake-fight-clip.ts for the source and frame layout.
use crate::figure::Limb;
use crate::figure::{self, Gear, Parts, Stand, V, add, scaled, sub};
use crate::motion::Cut;

const STRIDE: usize = (1 + 16 * 3 + 6 + 18 * 4) * 4;
/// The same bytes identify the sandbox rules and supply both the body and its joint turns.
pub const SWORD: &[u8; STRIDE * 303] = include_bytes!("../../../content/fight/sword-combo.bin");

/// A stretch of the continuous combo and the exit to use if no next attack is requested.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    start: u16,
    end: u16,
    exit: Option<(u16, u16)>,
}

impl Clip {
    fn frame(self, tick: u16) -> u16 {
        let at = self.start + tick.min(self.end - self.start);
        if tick > self.end - self.start
            && let Some((first, last)) = self.exit
        {
            return first
                .saturating_add(tick - (self.end - self.start))
                .min(last);
        }
        at
    }

    pub(crate) fn travel(self, tick: u16) -> f32 {
        value(self.frame(tick + 1), 0) - value(self.frame(tick), 0)
    }

    pub(crate) fn parts(self, tick: u16, fraction: f32, stand: &Stand, gear: &Gear) -> Parts {
        let a = self.frame(tick);
        let b = self.frame(tick + 1);
        interpolate(a, b, fraction, stand, gear)
    }
}

/// Place the joints of a projected sample using exactly the strike solver's joint layout.
#[must_use]
pub fn frame_parts(frame: u16, stand: &Stand, gear: &Gear) -> Option<Parts> {
    valid_frame(frame).then(|| interpolate(frame, frame, 0., stand, gear))
}

#[must_use]
pub const fn valid_frame(frame: u16) -> bool {
    (frame as usize) < SWORD.len() / STRIDE
}

fn interpolate(a: u16, b: u16, fraction: f32, stand: &Stand, gear: &Gear) -> Parts {
    let vector = |index: usize| -> V {
        let from = triple(a, index);
        add(from, scaled(sub(triple(b, index), from), fraction))
    };
    let point = |index| scaled(vector(index), 1.0 / figure::REFERENCE_HEIGHT);
    let bones = [
        (0, 1),
        (2, 3),
        (4, 5),
        (5, 6),
        (7, 8),
        (8, 9),
        (10, 11),
        (11, 12),
        (13, 14),
        (14, 15),
    ];
    let skeleton = figure::Skeleton {
        bones: std::array::from_fn(|i| figure::Capsule {
            a: point(bones[i].0),
            b: point(bones[i].1),
            r: figure::RADII[i],
        }),
        hands: [point(6), point(9)],
        elbows: [point(5), point(8)],
        weapon: figure::unit(vector(16)),
        face: figure::unit(vector(17)),
        off_weapon: [0.; 3],
        stave: [0.; 3],
    };
    let mut parts = figure::equipped(&skeleton, stand, gear);
    if let Some(shield) = &mut parts.shield {
        shield.centre = parts.off;
    }
    parts
}

fn value(frame: u16, index: usize) -> f32 {
    let i = usize::from(frame) * STRIDE + index * 4;
    f32::from_le_bytes(SWORD[i..i + 4].try_into().expect("one sampled float"))
}

fn triple(frame: u16, index: usize) -> V {
    std::array::from_fn(|axis| value(frame, 1 + index * 3 + axis))
}

/// Bind-relative rotations before facing, with absolute socket rotations for the hands.
#[must_use]
pub fn turns(frame: u16) -> Option<[[f32; 4]; 18]> {
    valid_frame(frame)
        .then(|| std::array::from_fn(|i| std::array::from_fn(|j| value(frame, 55 + i * 4 + j))))
}

/// Keep the weapon's damage, tokens, class slots and input semantics. Each basic starts
/// the next stretch of the same take. The finisher includes its own recovery.
pub fn equip_sword(kit: &mut crate::Kit) {
    if kit.weapon_name != "sword" {
        return;
    }
    let sections = [
        (0, 26, Some((181, 239)), 10, 18),
        (26, 58, Some((240, 302)), 13, 21),
        (58, 180, None, 32, 44),
    ];
    for (mv, (start, end, exit, from, to)) in kit.weapon.chain.iter_mut().zip(sections) {
        let clip = Clip { start, end, exit };
        mv.motion.clip = Some(clip);
        mv.motion.cut = Some(Cut {
            from,
            to,
            limb: Limb::Weapon,
        });
        mv.motion.keys.clear();
        mv.motion.ticks = end - start + exit.map_or(0, |(a, b)| b - a);
        mv.motion.step = value(end, 0) - value(start, 0);
        mv.recovery = end - start;
    }
    crate::rules::measure(kit);
}

impl crate::Fighter {
    /// Sample zero is the sword guard. Other moves, locomotion and falls use their own poses.
    pub(crate) fn clip(&self, kit: &crate::Kit) -> Option<(Clip, u16)> {
        if let Some((mv, tick)) = self.doing(kit) {
            return Some((mv.motion.clip?, tick));
        }
        if !self.alive
            || self.body.air
            || self.body.stunned
            || self.body.rolling.is_some()
            || self.body.moving > 0.05
            || self.charge != 0
            || self.flinch != 0
        {
            return None;
        }
        Some((kit.weapon.chain.first()?.motion.clip?, 0))
    }

    /// The frame the model takes its joint rotations from, including a released attack's exit.
    #[must_use]
    pub fn clip_frame(&self, kit: &crate::Kit) -> Option<u16> {
        self.clip(kit).map(|(clip, tick)| clip.frame(tick))
    }
}
