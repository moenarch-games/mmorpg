//! Where each body is (#1539): the hurt volumes `sim-combat`'s `hurt` module tests every attack
//! against, measured here from the shipped models and clips so the zone hits the body it draws.
//!
//! Each body plan is its model posed by the clip both clients play for a pose, skinned on the
//! CPU. Its vertices fall to the joint that carries most of each, and each volume (head, torso,
//! a limb's upper or lower part) is the capsule fitted to the vertices of its joints: along their
//! principal axis between the 3rd and 97th percentile of their spread, as thick as three in four
//! of them lie from that axis. Joints a volume does not list (a tail, ears' tips, IK helpers)
//! hold no volume. Coordinates are the body's frame (feet at the origin, facing +Z) in
//! thousandths of its height, so any body of the plan scales them to its own.
//!
//! A creature's blow strikes from the end of the volume that reaches furthest ahead at its
//! attack's contact frame: the muzzle of a biter, a crayfish's claw, a stag's antlers.
use super::*;
use mmorpg_core::hurt::{BodyPart, BodyPlan, HurtPose, HurtTrack};
use mmorpg_core::{
    CreatureAttack, CreatureFamily, EntityRef, Equipment, GreatWeapon, ItemId, PlayerClass,
    SpawnGrid, StaticCollider, StrikeVariant, WeaponFamily, ZoneAreas, ZoneCommand, ZoneContent,
    ZoneDefinition, ZoneId, ZoneSimulation,
};
use mmorpg_presentation::units::imported::melee_clips;
use mmorpg_presentation::units::{FrameInput, SampledUnit, UnitPresenter, Viewer};
use strum::VariantArray;

const TABLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/hurt/shapes.rs"
);

/// The plan a model kind's bodies take.
fn plan(kind: Kind) -> BodyPlan {
    match kind {
        Kind::Ranger => BodyPlan::Humanoid,
        Kind::Wolf => BodyPlan::Wolf,
        Kind::Rat => BodyPlan::Rat,
        Kind::Boar => BodyPlan::Boar,
        Kind::Bear => BodyPlan::Bear,
        Kind::Spider => BodyPlan::Spider,
        Kind::Lurker => BodyPlan::Lurker,
        Kind::Lynx => BodyPlan::Lynx,
        Kind::Adder => BodyPlan::Adder,
        Kind::Bat => BodyPlan::Bat,
        Kind::Crayfish => BodyPlan::Crayfish,
        Kind::Stag => BodyPlan::Stag,
        Kind::Badger => BodyPlan::Badger,
        Kind::Ram => BodyPlan::Ram,
        Kind::Toad => BodyPlan::Toad,
    }
}

/// The creature family a beast model draws, for its attacks' contacts.
fn family(kind: Kind) -> Option<CreatureFamily> {
    CreatureFamily::VARIANTS
        .iter()
        .copied()
        .find(|&family| Kind::of_family(family) == Some(kind))
}

/// One volume: its part and the joints whose vertices it fits.
type Group = (BodyPart, &'static [&'static str]);

const FINGERS_L: [&str; 20] = [
    "index_01_l",
    "index_02_l",
    "index_03_l",
    "index_04_leaf_l",
    "middle_01_l",
    "middle_02_l",
    "middle_03_l",
    "middle_04_leaf_l",
    "pinky_01_l",
    "pinky_02_l",
    "pinky_03_l",
    "pinky_04_leaf_l",
    "ring_01_l",
    "ring_02_l",
    "ring_03_l",
    "ring_04_leaf_l",
    "thumb_01_l",
    "thumb_02_l",
    "thumb_03_l",
    "thumb_04_leaf_l",
];

/// The volumes of `kind`, in order: the head and torso first, then the limbs left before right.
fn groups(kind: Kind) -> Vec<Group> {
    use BodyPart::{Arm, Head, Leg, Tail, Torso, Wing};
    const QUADRUPED: [Group; 6] = [
        (Head, &["Head", "Jaw", "Neck", "EarL", "EarR"]),
        (Torso, &["Body", "Hips", "Chest"]),
        (Leg, &["LegFL", "ShinFL", "PawFL"]),
        (Leg, &["LegFR", "ShinFR", "PawFR"]),
        (Leg, &["LegHL", "ShinHL", "PawHL"]),
        (Leg, &["LegHR", "ShinHR", "PawHR"]),
    ];
    const RUNNER: [Group; 6] = [
        (
            Head,
            &[
                "Neck1", "Neck2", "Neck3", "Head", "Ear1.L", "Ear2.L", "Ear3.L", "Ear4.L",
                "Ear1.R", "Ear2.R", "Ear3.R", "Ear4.R",
            ],
        ),
        (
            Torso,
            &[
                "Body",
                "Back",
                "Torso",
                "Torso2",
                "Torso3",
                "BackShoulder.L",
                "BackShoulder.R",
                "FrontShoulder.L",
                "FrontShoulder.R",
            ],
        ),
        (Leg, &["FrontUpperLeg.L", "FrontLowerLeg.L"]),
        (Leg, &["FrontUpperLeg.R", "FrontLowerLeg.R"]),
        (Leg, &["BackLeg.L", "BackUpperLeg.L", "BackLowerLeg.L"]),
        (Leg, &["BackLeg.R", "BackUpperLeg.R", "BackLowerLeg.R"]),
    ];
    match kind {
        Kind::Ranger => {
            vec![
                (Head, &["Head", "neck_01"]),
                (
                    Torso,
                    &[
                        "pelvis",
                        "spine_01",
                        "spine_02",
                        "spine_03",
                        "clavicle_l",
                        "clavicle_r",
                    ],
                ),
                (Arm, &["upperarm_l"]),
                (Arm, &LOWER_ARM_L),
                (Arm, &["upperarm_r"]),
                (Arm, &LOWER_ARM_R),
                (Leg, &["thigh_l"]),
                (Leg, &["calf_l", "foot_l", "ball_l", "ball_leaf_l"]),
                (Leg, &["thigh_r"]),
                (Leg, &["calf_r", "foot_r", "ball_r", "ball_leaf_r"]),
            ]
        }
        Kind::Wolf | Kind::Stag => RUNNER.to_vec(),
        Kind::Rat => vec![
            (Head, &["Neck", "Head"]),
            (Torso, &["Body", "Back", "Hips", "Torso", "Shoulders"]),
            (
                Leg,
                &["FrontLeg.L", "FrontUpLeg.L", "FrontLowLeg.L", "FrontFoot.L"],
            ),
            (
                Leg,
                &["FrontLeg.R", "FrontUpLeg.R", "FrontLowLeg.R", "FrontFoot.R"],
            ),
            (
                Leg,
                &["BackLeg.L", "BackUpLeg.L", "BackLowLeg.L", "BackFoot.L"],
            ),
            (
                Leg,
                &["BackLeg.R", "BackUpLeg.R", "BackLowLeg.R", "BackFoot.R"],
            ),
        ],
        Kind::Boar | Kind::Bear | Kind::Ram | Kind::Badger | Kind::Lynx => QUADRUPED.to_vec(),
        Kind::Lurker => {
            let mut groups = QUADRUPED.to_vec();
            groups.push((Tail, &["Tail1", "Tail2", "Tail3"]));
            groups
        }
        Kind::Spider => vec![
            (Head, &["FangL", "FangR"]),
            (Torso, &["Body"]),
            (Torso, &["Abdomen"]),
            (Leg, &["LegL1", "ShinL1"]),
            (Leg, &["LegL2", "ShinL2"]),
            (Leg, &["LegL3", "ShinL3"]),
            (Leg, &["LegL4", "ShinL4"]),
            (Leg, &["LegR1", "ShinR1"]),
            (Leg, &["LegR2", "ShinR2"]),
            (Leg, &["LegR3", "ShinR3"]),
            (Leg, &["LegR4", "ShinR4"]),
        ],
        Kind::Adder => vec![
            (Head, &["Head", "Jaw", "Tongue"]),
            (Torso, &["Spine1", "Spine2", "Spine3", "Spine4"]),
            (Tail, &["Spine5", "Spine6", "Spine7", "Spine8", "Spine9"]),
            (
                Tail,
                &["Spine10", "Spine11", "Spine12", "Spine13", "Spine14"],
            ),
        ],
        Kind::Bat => vec![
            (Head, &["Head", "EarL", "EarR", "Jaw"]),
            (Torso, &["Body", "LegL", "LegR", "Tail"]),
            (
                Wing,
                &[
                    "ArmL", "ForeL", "Dig3L", "Dig4L", "Dig5L", "Mem1L", "Mem2L", "Mem3L", "Mem4L",
                ],
            ),
            (
                Wing,
                &[
                    "ArmR", "ForeR", "Dig3R", "Dig4R", "Dig5R", "Mem1R", "Mem2R", "Mem3R", "Mem4R",
                ],
            ),
        ],
        Kind::Crayfish => vec![
            (Torso, &["Body", "AntennaL", "AntennaR"]),
            (Arm, &["ArmL", "HandL", "FingerL"]),
            (Arm, &["ArmR", "HandR", "FingerR"]),
            (
                Leg,
                &[
                    "LegL1", "ShinL1", "LegL2", "ShinL2", "LegL3", "ShinL3", "LegL4", "ShinL4",
                ],
            ),
            (
                Leg,
                &[
                    "LegR1", "ShinR1", "LegR2", "ShinR2", "LegR3", "ShinR3", "LegR4", "ShinR4",
                ],
            ),
            (Tail, &["Tail1", "Tail2", "Tail3", "Fan"]),
        ],
        Kind::Toad => vec![
            (Head, &["Head", "Jaw", "Throat"]),
            (Torso, &["Body"]),
            (Arm, &["ArmFL", "HandFL"]),
            (Arm, &["ArmFR", "HandFR"]),
            (Leg, &["ThighHL", "ShinHL", "FootHL"]),
            (Leg, &["ThighHR", "ShinHR", "FootHR"]),
        ],
    }
}

const FINGERS_R: [&str; 20] = [
    "index_01_r",
    "index_02_r",
    "index_03_r",
    "index_04_leaf_r",
    "middle_01_r",
    "middle_02_r",
    "middle_03_r",
    "middle_04_leaf_r",
    "pinky_01_r",
    "pinky_02_r",
    "pinky_03_r",
    "pinky_04_leaf_r",
    "ring_01_r",
    "ring_02_r",
    "ring_03_r",
    "ring_04_leaf_r",
    "thumb_01_r",
    "thumb_02_r",
    "thumb_03_r",
    "thumb_04_leaf_r",
];
const LOWER_ARM_L: [&str; 22] = {
    let mut joints = ["lowerarm_l"; 22];
    joints[1] = "hand_l";
    let mut i = 0;
    while i < 20 {
        joints[i + 2] = FINGERS_L[i];
        i += 1;
    }
    joints
};
const LOWER_ARM_R: [&str; 22] = {
    let mut joints = ["lowerarm_r"; 22];
    joints[1] = "hand_r";
    let mut i = 0;
    while i < 20 {
        joints[i + 2] = FINGERS_R[i];
        i += 1;
    }
    joints
};

/// A pose's frame: its clip and seconds in, or `None` where the model has no such pose.
fn frame(kind: Kind, character: &Model, pose: HurtPose) -> Option<(&'static str, f32)> {
    let clips = kind.clips();
    let duration = |clip: &str| character.clips[clip].duration;
    let present = |clip: &&str| character.clips.contains_key(clip);
    match pose {
        HurtPose::Stand => Some((clips.idle, 0.)),
        HurtPose::Move => {
            let run = Some(clips.run).filter(present).unwrap_or(clips.walk);
            Some((run, duration(run) * 0.25))
        }
        HurtPose::Air => {
            let air = clips.jump.map(|jump| jump.airborne).filter(present)?;
            Some((air, duration(air) * 0.5))
        }
        HurtPose::JumpStrike(family) => {
            // The family's jumping strike at its touchdown, held through the flight (#900).
            (kind == Kind::Ranger).then_some(())?;
            let clip = melee_clips(family, StrikeVariant::Jumping)
                .into_iter()
                .find(present)?;
            let (_, contact) = super::blade_sweeps::contacts()
                .get(clip)
                .cloned()
                .unwrap_or_else(|| panic!("{clip} records no contact"));
            Some((clip, contact.clamp(0., duration(clip))))
        }
        HurtPose::Attack { heavy } => {
            let family = family(kind)?;
            let bites = clips.bites?;
            let attack = if heavy {
                CreatureAttack::Heavy
            } else {
                CreatureAttack::Quick
            };
            let contact = f32::from(mmorpg_core::contact_ticks(family, attack)?)
                / f32::from(mmorpg_core::TICK_HZ);
            let first = bites.attacks[usize::from(attack.code())];
            // A wind-up clip runs on into the strike clip whose contact is the zone's (#989), as a
            // flurry's claw runs on into its bite (#998).
            let next = bites
                .follow
                .map(|(next, _)| next)
                .filter(|_| contact > duration(first));
            Some(match next {
                Some(next) => (next, (contact - duration(first)).clamp(0., duration(next))),
                None => (first, contact.clamp(0., duration(first))),
            })
        }
    }
}

/// The zone's player body height in metres, which every humanoid's volumes are thousandths of.
const PLAYER_HEIGHT_METRES: f64 = 2. * mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1] as f64 / 100.;

/// From a model's space into the body frame (#1604) of the humanoid figure the presenter draws
/// at `root`, `height` metres tall, for a zone body standing on `feet` (metres) and facing
/// `yaw`: feet at the origin, that facing turned to +Z, thousandths of the zone body's height.
/// The figure's own scale and the clip's root motion stay in, so the volumes are where the
/// body is drawn.
fn figure_frame(
    character: &Model,
    root: Frame,
    height: f64,
    feet: [f64; 3],
    yaw: u16,
) -> impl Fn([f32; 3]) -> [f32; 3] + use<> {
    let m = character.placement(root, height).elements;
    let angle = f64::from(yaw) / 65_536. * std::f64::consts::TAU;
    let (s, c) = (angle.sin() as f32, angle.cos() as f32);
    let scale = (1_000. / PLAYER_HEIGHT_METRES) as f32;
    let feet = feet.map(|axis| axis as f32);
    move |p: [f32; 3]| {
        let w: [f32; 3] =
            std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);
        let d = [w[0] - feet[0], w[1] - feet[1], w[2] - feet[2]];
        [
            (d[0] * c - d[2] * s) * scale,
            d[1] * scale,
            (d[0] * s + d[2] * c) * scale,
        ]
    }
}

/// The model's vertices posed by `clip` at `time`, in the body's frame and thousandths of its
/// height, each with the joint carrying most of it. A humanoid is the figure drawn standing on
/// the origin facing +Z at the zone's height; a beast its model fitted to its own height.
fn posed(kind: Kind, character: &Model, clip: &'static str, time: f32) -> Vec<([f32; 3], String)> {
    let layers = [Layer::single(clip, time)];
    if kind == Kind::Ranger {
        let rest = Frame {
            p: [0.; 3],
            q: [0., 0., 0., 1.],
        };
        return posed_by(
            character,
            &layers,
            figure_frame(character, rest, PLAYER_HEIGHT_METRES, [0.; 3], 0),
        );
    }
    let scale = 1_000. / character.height;
    let (centre, floor) = (character.centre, character.floor);
    posed_by(character, &layers, |at| {
        [
            (at[0] - centre[0]) * scale,
            (at[1] - floor) * scale,
            (at[2] - centre[1]) * scale,
        ]
    })
}

/// The model's vertices posed by `layers` and carried by `to_body` from its space into the
/// body's frame, each with the joint carrying most of it.
fn posed_by(
    character: &Model,
    layers: &[Layer],
    to_body: impl Fn([f32; 3]) -> [f32; 3],
) -> Vec<([f32; 3], String)> {
    let globals = character.globals(layers);
    let palette = character.palette(&globals);
    let mut points = Vec::new();
    for primitive in &character.primitives {
        for (position, influences) in primitive.positions.iter().zip(&primitive.influences) {
            let mut at = [0.; 3];
            let mut total = 0.;
            for &(slot, weight) in influences {
                if weight <= 0. {
                    continue;
                }
                let m = &palette[usize::from(slot)];
                for (r, axis) in at.iter_mut().enumerate() {
                    *axis += weight
                        * (m[r] * position[0]
                            + m[4 + r] * position[1]
                            + m[8 + r] * position[2]
                            + m[12 + r]);
                }
                total += weight;
            }
            if total <= 0. {
                continue;
            }
            let Some(&(slot, _)) = influences.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
                continue;
            };
            let node = character.slots[usize::from(slot)].0;
            let Some(name) = character.names[node].clone() else {
                continue;
            };
            points.push((to_body(at.map(|axis| axis / total)), name));
        }
    }
    points
}

/// The `share` quantile of `values`.
fn quantile(values: &mut [f32], share: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    let index = ((values.len() - 1) as f32 * share).round() as usize;
    values[index]
}

/// The capsule fitted to `points`: its axis's ends and its radius.
fn fit(points: &[[f32; 3]]) -> ([[f32; 3]; 2], f32) {
    let n = points.len() as f32;
    let centre: [f32; 3] =
        std::array::from_fn(|axis| points.iter().map(|p| p[axis]).sum::<f32>() / n);
    let mut covariance = [[0f32; 3]; 3];
    for p in points {
        let d: [f32; 3] = std::array::from_fn(|axis| p[axis] - centre[axis]);
        for (row, line) in covariance.iter_mut().enumerate() {
            for (column, cell) in line.iter_mut().enumerate() {
                *cell += d[row] * d[column] / n;
            }
        }
    }
    // The principal axis by power iteration, from up.
    let mut axis = [0.05f32, 1., 0.03];
    for _ in 0..64 {
        let next: [f32; 3] = std::array::from_fn(|row| {
            (0..3)
                .map(|column| covariance[row][column] * axis[column])
                .sum()
        });
        let length = next.iter().map(|v| v * v).sum::<f32>().sqrt();
        if length < 1e-9 {
            break;
        }
        axis = next.map(|v| v / length);
    }
    let mut along = Vec::with_capacity(points.len());
    let mut away = Vec::with_capacity(points.len());
    for p in points {
        let d: [f32; 3] = std::array::from_fn(|i| p[i] - centre[i]);
        let t = d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2];
        let off: [f32; 3] = std::array::from_fn(|i| d[i] - t * axis[i]);
        along.push(t);
        away.push(off.iter().map(|v| v * v).sum::<f32>().sqrt());
    }
    let radius = quantile(&mut away, 0.75).max(1.);
    let (low, high) = (quantile(&mut along, 0.03), quantile(&mut along, 0.97));
    let (low, high) = if high - low > 2. * radius {
        (low + radius, high - radius)
    } else {
        let middle = (low + high) / 2.;
        (middle, middle)
    };
    let end = |t: f32| std::array::from_fn(|i| centre[i] + axis[i] * t);
    ([end(low), end(high)], radius)
}

/// One measured volume, rounded.
#[derive(Clone, Copy, Debug)]
struct Volume {
    part: BodyPart,
    ends: [[i32; 3]; 2],
    radius: i32,
}

/// `kind`'s volumes posed by `clip` at `time`.
fn volumes_at(kind: Kind, character: &Model, clip: &'static str, time: f32) -> Vec<Volume> {
    fitted(kind, &posed(kind, character, clip, time), clip)
}

/// `kind`'s volumes fitted to its posed `points`; `label` names the pose in a failure.
fn fitted(kind: Kind, points: &[([f32; 3], String)], label: &str) -> Vec<Volume> {
    groups(kind)
        .into_iter()
        .map(|(part, joints)| {
            let mine: Vec<[f32; 3]> = points
                .iter()
                .filter(|(_, joint)| joints.contains(&joint.as_str()))
                .map(|(p, _)| *p)
                .collect();
            assert!(
                mine.len() >= 8,
                "{kind:?} {label}: {joints:?} carry {} vertices",
                mine.len()
            );
            let (ends, radius) = fit(&mine);
            Volume {
                part,
                ends: ends.map(|end| end.map(|axis| axis.round() as i32)),
                radius: radius.round() as i32,
            }
        })
        .collect()
}

/// How far a pose's legs reach fore and aft of the body's centre.
fn stride(volumes: &[Volume]) -> i32 {
    let legs = volumes
        .iter()
        .filter(|volume| volume.part == BodyPart::Leg)
        .flat_map(|volume| volume.ends.map(|end| end[2]));
    legs.clone().max().unwrap_or(0) - legs.min().unwrap_or(0)
}

/// Frames of a run's cycle searched for its passing stride.
const STRIDE_SAMPLES: u16 = 24;

/// `kind`'s volumes in `pose` and the frame measured, if it has that pose. A run's stride is its
/// passing frame, the legs closest together, so a runner is no larger than a body standing.
fn measure(kind: Kind, pose: HurtPose) -> Option<(String, Vec<Volume>)> {
    let character = &asset(kind).model;
    let (clip, time) = frame(kind, character, pose)?;
    let (time, volumes) = if pose == HurtPose::Move {
        let duration = character.clips[clip].duration;
        (0..STRIDE_SAMPLES)
            .map(|step| {
                let time = duration * f32::from(step) / f32::from(STRIDE_SAMPLES);
                (time, volumes_at(kind, character, clip, time))
            })
            .min_by_key(|(_, volumes)| stride(volumes))
            .expect("a sample")
    } else {
        (time, volumes_at(kind, character, clip, time))
    };
    Some((format!("{clip} at {time:.3} s"), volumes))
}

/// The end of the volume reaching furthest ahead, with its radius.
fn blow(volumes: &[Volume]) -> (BodyPart, [i32; 3], i32) {
    volumes
        .iter()
        .flat_map(|volume| volume.ends.map(|end| (volume.part, end, volume.radius)))
        .max_by_key(|&(_, end, radius)| end[2] + radius)
        .expect("a volume")
}

fn volume_source(volume: &Volume) -> String {
    let [[ax, ay, az], [bx, by, bz]] = volume.ends;
    format!(
        "v({:?}, [{ax}, {ay}, {az}], [{bx}, {by}, {bz}], {})",
        volume.part, volume.radius
    )
}

fn pose_source(pose: HurtPose) -> String {
    match pose {
        HurtPose::Stand => "Stand".into(),
        HurtPose::Move => "Move".into(),
        HurtPose::Air => "Air".into(),
        HurtPose::JumpStrike(family) => format!("JumpStrike(WeaponFamily::{family:?})"),
        HurtPose::Attack { heavy } => format!("Attack {{ heavy: {heavy} }}"),
    }
}

/// The generated table.
fn table() -> String {
    let mut arms = String::new();
    let mut blows = String::new();
    for &kind in Kind::VARIANTS {
        let plan = plan(kind);
        for pose in HurtPose::ALL {
            let Some((frame, volumes)) = measure(kind, pose) else {
                continue;
            };
            let list = volumes
                .iter()
                .map(volume_source)
                .collect::<Vec<_>>()
                .join(", ");
            arms += &format!(
                "        // {frame}\n        ({plan:?}, {}) => {{ const V: &[HurtVolume] = &[{list}]; V }},\n",
                pose_source(pose)
            );
            if let HurtPose::Attack { heavy } = pose {
                let (part, [x, y, z], radius) = blow(&volumes);
                blows += &format!(
                    "        ({plan:?}, {heavy}) => BlowPoint {{ part: {part:?}, at: [{x}, {y}, {z}], radius: {radius} }},\n"
                );
            }
        }
    }
    format!(
        "//! Each body plan's hurt volumes by pose (#1539), measured from its model posed by the clip
//! both clients play for it, and where each creature's attack strikes from. Generated:
//! `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client hurt_volumes` measures the models again;
//! do not edit by hand.

use super::BodyPart::{{self, Arm, Head, Leg, Tail, Torso, Wing}};
use super::{{BlowPoint, BodyPlan, HurtPose, HurtVolume}};
use crate::melee::WeaponFamily;

const fn v(part: BodyPart, a: [i16; 3], b: [i16; 3], radius: i16) -> HurtVolume {{
    HurtVolume::new(part, [a, b], radius)
}}

/// The measured volumes of `plan` in `pose`, if its model has that pose.
#[must_use]
#[rustfmt::skip]
pub const fn measured_volumes(plan: BodyPlan, pose: HurtPose) -> Option<&'static [HurtVolume]> {{
    use BodyPlan::{{Adder, Badger, Bat, Bear, Boar, Crayfish, Humanoid, Lurker, Lynx, Ram, Rat, Spider, Stag, Toad, Wolf}};
    use HurtPose::{{Air, Attack, JumpStrike, Move, Stand}};
    Some(match (plan, pose) {{
{arms}        _ => return None,
    }})
}}

/// Where `plan`'s attack (its `heavy` one or its quick one) strikes from at its contact frame.
#[must_use]
#[rustfmt::skip]
pub const fn blow_point(plan: BodyPlan, heavy: bool) -> Option<BlowPoint> {{
    use BodyPlan::{{Adder, Badger, Bat, Bear, Boar, Crayfish, Lurker, Lynx, Ram, Rat, Spider, Stag, Toad, Wolf}};
    Some(match (plan, heavy) {{
{blows}        _ => return None,
    }})
}}
"
    )
}

// ---- The tracks (#1604): the body the shared presenter draws at each tick of an action ----

const TRACKS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/hurt/tracks.rs"
);

/// Ticks between two keys of a track.
const TRACK_STEP_TICKS: u16 = 3;

/// The driven player.
const SUBJECT: u32 = 1;

/// A flat stage: one ground box, no creatures.
fn stage() -> Arc<ZoneContent> {
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [0, 0],
            columns: 4,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [10_000, 50, 10_000],
        }],
    )
    .expect("the stage");
    Arc::new(
        ZoneContent::new(
            definition,
            ZoneAreas::default(),
            vec![],
            vec![],
            vec![],
            [0, -3_000],
        )
        .and_then(|content| content.with_creature_abilities(vec![]))
        .expect("the stage"),
    )
}

/// The weapon a body strikes `family` strikes with: the first item of that family, the maul
/// for the great weapons (whose clips the family's strikes play), none bare-handed or for a
/// Ranger's bow.
fn item_of(family: WeaponFamily) -> Option<ItemId> {
    match family {
        WeaponFamily::Unarmed | WeaponFamily::Bow => None,
        WeaponFamily::TwoHanded => Some(GreatWeapon::Maul.item()),
        _ => (1..=1_000).map(ItemId::new).find(|&item| {
            mmorpg_core::item_template(item).and_then(|template| template.weapon) == Some(family)
        }),
    }
}

/// One humanoid on the stage, driven through the zone and drawn by the shared presenter at 60
/// frames a second, as a client draws it.
struct Driver {
    zone: ZoneSimulation,
    presenter: UnitPresenter,
    sequence: u32,
}

impl Driver {
    /// A Warden (a classless body bare-handed, a Ranger for the bow: every class has a weapon
    /// family) holding a `family` weapon, at the stage's origin facing +Z with its weapon drawn.
    fn new(family: WeaponFamily) -> Self {
        let content = stage();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))
            .expect("the stage starts");
        zone.add_player(SUBJECT).expect("the subject joins");
        let mut sequence = 0;
        if family != WeaponFamily::Unarmed {
            // A bow strikes as the Ranger's own family, with no melee weapon in hand.
            let class = if family == WeaponFamily::Bow {
                PlayerClass::Ranger
            } else {
                PlayerClass::Warden
            };
            sequence += 1;
            zone.apply_command(
                SUBJECT,
                sequence,
                ZoneCommand::ChooseClass {
                    class: class.code(),
                    sex: 1,
                },
            )
            .expect("a class");
        }
        zone.advance_tick().expect("a tick");
        let mut state = zone.snapshot().expect("a snapshot");
        let player = &mut state.players[0];
        let mut slots = *player.equipment.slots();
        slots[0] = item_of(family);
        if family == WeaponFamily::TwoHanded {
            slots[1] = None;
        }
        player.equipment = Equipment::from_slots(slots).expect("the weapon fits");
        player.position =
            mmorpg_core::physics::from_units([0, mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1], 0]);
        player.velocity = [0.; 3];
        player.facing = 0;
        let zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).expect("restored");
        let scenery = Arc::new(mmorpg_scenery::Scenery::flat(content.revision()));
        let mut presenter = UnitPresenter::new(SUBJECT, content, scenery);
        presenter.model_ready(Kind::Ranger, asset(Kind::Ranger).model.clip_durations());
        presenter.model_motions(Kind::Ranger, ranger_motions());
        let mut driver = Self {
            zone,
            presenter,
            sequence,
        };
        if family != WeaponFamily::Unarmed {
            driver.command(ZoneCommand::SetWeaponDrawn(true));
        }
        for _ in 0..90 {
            driver.tick();
        }
        driver
    }

    fn command(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone
            .apply_command(SUBJECT, self.sequence, command)
            .expect("the zone takes the command");
    }

    /// One tick: the zone's track for the subject then and the body drawn, fitted.
    fn tick(&mut self) -> (Option<(HurtTrack, u32)>, Vec<Volume>, Vec<&'static str>) {
        self.zone.advance_tick().expect("a tick");
        let projection = self
            .zone
            .snapshot_for_player(SUBJECT)
            .expect("a projection");
        let seconds = projection.tick as f64 / f64::from(mmorpg_core::TICK_HZ);
        self.presenter.push(&projection, seconds);
        let units: Vec<_> = projection
            .entities
            .iter()
            .map(|record| SampledUnit {
                record: record.clone(),
                centre: self.presenter.rendered(record.position),
                yaw: (f64::from(record.facing) / 65_536. * std::f64::consts::TAU) as f32,
            })
            .collect();
        let frame = self.presenter.frame(&FrameInput {
            snapshot: &projection,
            units: &units,
            viewer: Viewer::default(),
            seconds,
            dt: 1. / f64::from(mmorpg_core::TICK_HZ),
            reduced_motion: false,
            bar_yaw: 0.,
        });
        let unit = frame
            .imported
            .iter()
            .find(|unit| unit.entity == EntityRef::Player(SUBJECT))
            .expect("the presenter draws the subject");
        let body = self
            .zone
            .hitbox_debug()
            .bodies
            .into_iter()
            .find(|body| body.entity == EntityRef::Player(SUBJECT))
            .expect("a body");
        let feet = [
            body.centre[0],
            body.centre[1] - body.half[1],
            body.centre[2],
        ]
        .map(|axis| f64::from(axis) / 100.);
        let track = self.zone.hurt_track(EntityRef::Player(SUBJECT));
        let yaw = track.map_or(0, |(_, _, yaw)| yaw);
        let character = &asset(Kind::Ranger).model;
        let to_body = figure_frame(character, unit.root, unit.height, feet, yaw);
        let points = posed_by(character, &unit.animation.layers, to_body);
        let clips = unit
            .animation
            .layers
            .iter()
            .filter(|layer| layer.weight > 0.01)
            .map(|layer| layer.clip)
            .collect();
        (
            track.map(|(track, tick, _)| (track, tick)),
            fitted(Kind::Ranger, &points, "the drawn body"),
            clips,
        )
    }
}

/// `track`'s keys: the drawn body every [`TRACK_STEP_TICKS`] ticks from the action's first,
/// while the zone follows the track and the presenter still shows the action's clip; with
/// the clip it plays.
fn measure_track(track: HurtTrack) -> (&'static str, Vec<Vec<Volume>>) {
    let character = &asset(Kind::Ranger).model;
    let has = |clip: &str| character.clips.contains_key(clip);
    let (family, clip) = match track {
        HurtTrack::Roll => (
            WeaponFamily::Sword,
            Kind::Ranger.clips().roll.expect("a roll"),
        ),
        HurtTrack::Strike(family, variant) => (
            family,
            Kind::Ranger
                .melee_strike(family, variant, has)
                .expect("a strike clip")
                .0,
        ),
    };
    let mut driver = Driver::new(family);
    let swing = ZoneCommand::Swing {
        facing: 0,
        aim: None,
    };
    // The strikes before it in the chain, each pressed once the one before has begun.
    let before = match track {
        HurtTrack::Strike(_, StrikeVariant::Second) => 1,
        HurtTrack::Strike(_, StrikeVariant::Finisher) => 2,
        _ => 0,
    };
    match track {
        HurtTrack::Roll => driver.command(ZoneCommand::Roll),
        HurtTrack::Strike(_, StrikeVariant::Running) => {
            driver.command(ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: 0,
            });
            for _ in 0..40 {
                driver.tick();
            }
            driver.command(swing);
        }
        HurtTrack::Strike(..) => driver.command(swing),
    }
    let mut pressed = 0;
    let mut samples: BTreeMap<u32, Vec<Volume>> = BTreeMap::new();
    let mut started = false;
    for _ in 0..600 {
        let (now, volumes, clips) = driver.tick();
        if matches!(track, HurtTrack::Strike(_, StrikeVariant::Running)) && samples.len() == 1 {
            driver.command(ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: 0,
            });
        }
        let current = now.filter(|&(at, _)| at == track);
        if pressed < before
            && let Some((HurtTrack::Strike(_, variant), _)) = now
            && variant.is_chain()
            && usize::from(variant.next_chain()) == pressed + 1
        {
            driver.command(swing);
            pressed += 1;
        }
        match current {
            Some((_, tick)) if !started || clips.contains(&clip) => {
                started = true;
                samples.entry(tick).or_insert(volumes);
            }
            _ if started => break,
            _ => {}
        }
    }
    let last = *samples
        .keys()
        .last()
        .unwrap_or_else(|| panic!("{track:?} never ran"));
    let keys = (0..=last / u32::from(TRACK_STEP_TICKS))
        .map(|key| {
            let tick = key * u32::from(TRACK_STEP_TICKS);
            let (_, volumes) = samples
                .iter()
                .min_by_key(|(at, _)| at.abs_diff(tick))
                .expect("a sample");
            volumes.clone()
        })
        .collect();
    (clip, keys)
}

/// Every track the zone follows.
fn tracks() -> Vec<HurtTrack> {
    let mut tracks = vec![HurtTrack::Roll];
    for family in WeaponFamily::ALL {
        for variant in [
            StrikeVariant::First,
            StrikeVariant::Second,
            StrikeVariant::Finisher,
            StrikeVariant::Running,
        ] {
            tracks.push(HurtTrack::Strike(family, variant));
        }
    }
    tracks
}

fn track_source(track: HurtTrack) -> String {
    match track {
        HurtTrack::Roll => "Roll".into(),
        HurtTrack::Strike(family, variant) => format!("Strike({family:?}, {variant:?})"),
    }
}

/// The generated tracks.
fn track_table() -> String {
    let mut arms = String::new();
    for track in tracks() {
        let (clip, keys) = measure_track(track);
        arms += &format!(
            "        // {clip}, {} keys\n        {} => {{ const K: &[&[HurtVolume]] = &[\n",
            keys.len(),
            track_source(track)
        );
        for key in keys {
            let list = key
                .iter()
                .map(|volume| {
                    let [[ax, ay, az], [bx, by, bz]] = volume.ends;
                    format!(
                        "v({:?},[{ax},{ay},{az}],[{bx},{by},{bz}],{})",
                        volume.part, volume.radius
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            arms += &format!("            &[{list}],\n");
        }
        arms += "        ]; K }\n";
    }
    format!(
        "//! The hurt tracks (#1604): a humanoid's volumes every [`TRACK_STEP_TICKS`] ticks of its dodge
//! roll and of each basic strike from its press, measured from the body the shared presenter
//! draws at that tick of the zone's action (`hurt_track`). Generated:
//! `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client hurt_volumes` measures them again; do
//! not edit by hand.

use super::BodyPart::{{self, Arm, Head, Leg, Torso}};
use super::{{HurtTrack, HurtVolume}};
use crate::melee::{{StrikeVariant, WeaponFamily}};

/// Ticks between two keys of a track.
pub const TRACK_STEP_TICKS: u16 = {TRACK_STEP_TICKS};

const fn v(part: BodyPart, a: [i16; 3], b: [i16; 3], radius: i16) -> HurtVolume {{
    HurtVolume::new(part, [a, b], radius)
}}

/// The keys of `track`, from its first tick.
#[must_use]
#[rustfmt::skip]
pub const fn track_keys(track: HurtTrack) -> &'static [&'static [HurtVolume]] {{
    use HurtTrack::{{Roll, Strike}};
    use StrikeVariant::{{Finisher, First, Running, Second}};
    use WeaponFamily::{{Bow, Dagger, Mace, Spear, Staff, Sword, TwoHanded, Unarmed}};
    match track {{
{arms}        Strike(_, StrikeVariant::Jumping) => &[],
    }}
}}
"
    )
}

#[test]
fn hurt_volumes_follow_the_models() {
    let generated = table();
    let tracks = track_table();
    if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
        std::fs::write(TABLE, generated).expect("the generated table is writable");
        std::fs::write(TRACKS, tracks).expect("the generated tracks are writable");
        return;
    }
    let committed = std::fs::read_to_string(TABLE).expect("the generated table");
    assert_eq!(
        committed, generated,
        "the models or clips moved: MMORPG_UPDATE_FIXTURES=1 re-measures {TABLE}"
    );
    let committed = std::fs::read_to_string(TRACKS).expect("the generated tracks");
    assert_eq!(
        committed, tracks,
        "the models, clips or presenter moved: MMORPG_UPDATE_FIXTURES=1 re-measures {TRACKS}"
    );
}

/// Prints how far each hit reaction the clients play (#538) carries the humanoid's volumes from
/// its standing ones at its furthest frame, for review (`--ignored`, #1604): the zone has no
/// state for a reaction, so its volumes stand through it.
#[test]
#[ignore = "a review print"]
fn print_reaction_drift() {
    let character = &asset(Kind::Ranger).model;
    let stand = measure(Kind::Ranger, HurtPose::Stand).expect("a stance").1;
    let reactions = Kind::Ranger.clips().reactions.expect("reactions");
    let mut clips = vec![
        reactions.chest,
        reactions.head,
        reactions.knockback,
        reactions.heavy,
    ];
    clips.extend(reactions.light);
    for clip in clips {
        let Some(length) = character.clips.get(clip).map(|clip| clip.duration) else {
            continue;
        };
        let (mut worst, mut at, mut part) = (0, 0., BodyPart::Torso);
        for step in 0..=30 {
            let time = length * step as f32 / 30.;
            for (posed, still) in volumes_at(Kind::Ranger, character, clip, time)
                .iter()
                .zip(&stand)
            {
                for (a, b) in posed.ends.iter().zip(&still.ends) {
                    let d = ((a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2) + (a[2] - b[2]).pow(2))
                        .isqrt();
                    if d > worst {
                        (worst, at, part) = (d, time, posed.part);
                    }
                }
            }
        }
        println!(
            "{clip} ({length:.2} s): at most {} cm, the {part:?} at {at:.2} s",
            worst * 18 / 100
        );
    }
}

/// Prints every plan's poses and its root joint's travel, for review (`--ignored`).
#[test]
#[ignore = "a review print"]
fn print_hurt_volumes() {
    for &kind in Kind::VARIANTS {
        for pose in HurtPose::ALL {
            if let Some((frame, volumes)) = measure(kind, pose) {
                println!("{kind:?} {} {frame}", pose.name());
                for volume in volumes {
                    println!("   {}", volume_source(&volume));
                }
            }
        }
    }
}
