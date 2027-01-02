//! Offline sampled combat motion. The renderer never supplies a joint or decides contact.
//! One sample per tick, with interpolation for the six substeps of a weapon sweep.
//! See web/scripts/bake-fight-clip.ts for the source and frame layout.
use crate::figure::Limb;
use crate::figure::{self, Gear, Parts, Stand, V, add, scaled, sub};
use crate::motion::Cut;

const STRIDE: usize = (1 + 16 * 3 + 6 + 18 * 4) * 4;
/// The same bytes identify the sandbox rules and supply both the body and its joint turns.
pub const SWORD: &[u8; STRIDE * 303] = include_bytes!("../../../content/fight/sword-combo.bin");

/// The part of the body a strike leans: everything above the hips, as `figure::solve` leans it.
/// The anchors of a sample by index (head, crown, shoulders and both arms), and its joints.
const LEANING_POINTS: core::ops::Range<usize> = 0..10;
const HIPS: usize = 2;
const LEANING_JOINTS: core::ops::Range<usize> = 0..12;
/// The sword arm, which also rises for a strike above what leaning back reaches: its shoulder,
/// the points past it, and its joints.
const SHOULDER: usize = 4;
const RISING_POINTS: [usize; 2] = [5, 6];
const RISING_JOINTS: core::ops::Range<usize> = 6..9;

/// One sampled pose: a frame of the take and how far the body leans into the strike from it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Sample {
    pub frame: u16,
    /// Forward and down, in sixteenths of a degree.
    pub lean: i16,
}

impl Sample {
    #[must_use]
    pub(crate) fn new(frame: u16, degrees: f32) -> Self {
        #[allow(clippy::cast_possible_truncation)]
        let lean = libm::roundf(degrees * 16.0) as i16;
        Self { frame, lean }
    }

    fn degrees(self) -> f32 {
        f32::from(self.lean) / 16.0
    }

    /// A frame of the take, leaning no further than a strike can.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        (self.frame as usize) < SWORD.len() / STRIDE && self.lean.unsigned_abs() <= 90 * 16
    }
}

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

    /// The body `fraction` of the way from `tick` to the next, leaning `lean` degrees.
    pub(crate) fn parts(
        self,
        tick: u16,
        fraction: f32,
        lean: f32,
        stand: &Stand,
        gear: &Gear,
    ) -> Parts {
        let frames = [self.frame(tick), self.frame(tick + 1)];
        interpolate(frames, fraction, lean, stand, gear)
    }
}

/// Place the joints of a projected sample using exactly the strike solver's joint layout.
#[must_use]
pub fn frame_parts(sample: Sample, stand: &Stand, gear: &Gear) -> Option<Parts> {
    let frames = [sample.frame; 2];
    sample
        .is_valid()
        .then(|| interpolate(frames, 0., sample.degrees(), stand, gear))
}

fn interpolate([a, b]: [u16; 2], fraction: f32, lean: f32, stand: &Stand, gear: &Gear) -> Parts {
    let sampled = |index: usize| -> V {
        let from = triple(a, index);
        add(from, scaled(sub(triple(b, index), from), fraction))
    };
    let hips = sampled(HIPS);
    let (lean, rise) = crate::stoop::rise(lean);
    // A direction leans as the body does; a point leans about the hips, and the sword arm rises
    // about its shoulder.
    let vector = |index: usize, rise: f32| figure::raised(sampled(index), rise - lean);
    let point = |index: usize| {
        let at = if RISING_POINTS.contains(&index) {
            let shoulder = figure::raised(sub(sampled(SHOULDER), hips), -lean);
            let arm = figure::raised(sub(sampled(index), sampled(SHOULDER)), rise - lean);
            add(hips, add(shoulder, arm))
        } else if LEANING_POINTS.contains(&index) {
            add(hips, figure::raised(sub(sampled(index), hips), -lean))
        } else {
            sampled(index)
        };
        scaled(at, 1.0 / figure::REFERENCE_HEIGHT)
    };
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
        weapon: figure::unit(vector(16, rise)),
        face: figure::unit(vector(17, 0.0)),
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
pub fn turns(sample: Sample) -> Option<[[f32; 4]; 18]> {
    // Leaning turns a joint about the body's own left, after its sampled turn.
    let (lean, rise) = crate::stoop::rise(sample.degrees());
    let [leaning, rising] = [lean, lean - rise].map(|degrees| {
        let half = degrees.to_radians() * 0.5;
        (libm::sinf(half), libm::cosf(half))
    });
    sample.is_valid().then(|| {
        std::array::from_fn(|joint| {
            let [x, y, z, w] =
                std::array::from_fn(|axis| value(sample.frame, 55 + joint * 4 + axis));
            if LEANING_JOINTS.contains(&joint) {
                let rises = RISING_JOINTS.contains(&joint);
                let (s, c) = if rises { rising } else { leaning };
                [c * x + s * w, c * y - s * z, c * z + s * y, c * w - s * x]
            } else {
                [x, y, z, w]
            }
        })
    })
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

    /// The sample the model takes its joint rotations from, including a released attack's exit.
    #[must_use]
    pub fn clip_sample(&self, kit: &crate::Kit) -> Option<Sample> {
        self.clip(kit)
            .map(|(clip, tick)| Sample::new(clip.frame(tick), self.clip_lean(kit, f32::from(tick))))
    }
}
