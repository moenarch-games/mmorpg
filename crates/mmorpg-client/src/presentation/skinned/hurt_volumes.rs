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
use mmorpg_core::hurt::{BodyPart, BodyPlan, HurtPose};
use mmorpg_core::{CreatureAttack, CreatureFamily, WeaponFamily};
use mmorpg_presentation::units::imported::melee_clips;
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
        HurtPose::Roll => {
            let roll = clips.roll.filter(present)?;
            Some((roll, duration(roll) * 0.5))
        }
        HurtPose::Air => {
            let air = clips.jump.map(|jump| jump.airborne).filter(present)?;
            Some((air, duration(air) * 0.5))
        }
        HurtPose::Strike(variant) => {
            (kind == Kind::Ranger).then_some(())?;
            let clip = melee_clips(WeaponFamily::Sword, variant)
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

/// The model's vertices posed by `clip` at `time`, in the body's frame and thousandths of its
/// height, each with the joint carrying most of it.
fn posed(character: &Model, clip: &'static str, time: f32) -> Vec<([f32; 3], String)> {
    let globals = character.globals(&[Layer::single(clip, time)]);
    let palette = character.palette(&globals);
    let scale = 1_000. / character.height;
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
            let at = at.map(|axis| axis / total);
            points.push((
                [
                    (at[0] - character.centre[0]) * scale,
                    (at[1] - character.floor) * scale,
                    (at[2] - character.centre[1]) * scale,
                ],
                name,
            ));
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
    let points = posed(character, clip, time);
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
                "{kind:?} {clip}: {joints:?} carry {} vertices",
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
        HurtPose::Roll => "Roll".into(),
        HurtPose::Air => "Air".into(),
        HurtPose::Strike(variant) => format!("Strike({variant:?})"),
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
use crate::melee::StrikeVariant;

const fn v(part: BodyPart, a: [i16; 3], b: [i16; 3], radius: i16) -> HurtVolume {{
    HurtVolume::new(part, [a, b], radius)
}}

/// The measured volumes of `plan` in `pose`, if its model has that pose.
#[must_use]
#[rustfmt::skip]
pub const fn measured_volumes(plan: BodyPlan, pose: HurtPose) -> Option<&'static [HurtVolume]> {{
    use BodyPlan::{{Adder, Badger, Bat, Bear, Boar, Crayfish, Humanoid, Lurker, Lynx, Ram, Rat, Spider, Stag, Toad, Wolf}};
    use HurtPose::{{Air, Attack, Move, Roll, Stand, Strike}};
    use StrikeVariant::{{Finisher, First, Jumping, Running, Second}};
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

#[test]
fn hurt_volumes_follow_the_models() {
    let generated = table();
    if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
        std::fs::write(TABLE, generated).expect("the generated table is writable");
        return;
    }
    let committed = std::fs::read_to_string(TABLE).expect("the generated table");
    assert_eq!(
        committed, generated,
        "the models or clips moved: MMORPG_UPDATE_FIXTURES=1 re-measures {TABLE}"
    );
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
