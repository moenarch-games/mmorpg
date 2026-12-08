//! The authored manifest of each body plan (#1692): the only hand-written part of its body
//! description. Everything else (the volumes, the footprint, the striking part's path, the
//! drawn blade) is measured from the shipped model and clips by the generator ([`super`]).
//!
//! - The joints whose vertices each volume fits ([`groups`]): a beast's two-joint leg is two
//!   volumes (#1692), its upper leg and its shin with the paw, so neither spans the bent joint.
//! - What each attack strikes with ([`striking_part`]): the jaw, a claw, a paw or the horns.
//! - How the body collides ([`collision_shape`]): owner decision (Atlas 5.2.i1692), a beast's
//!   capsule radius comes from its width and its muzzle and tail overhang by an accepted amount.
//! - Each body's one height ([`HEIGHTS`]): a creature template's, the player's and the Druid's
//!   wolf bodies'.
use super::*;
use mmorpg_core::hurt::body::{CollisionShape, StrikingPart};

/// What `plan`'s quick or `heavy` attack strikes with.
pub(super) const fn striking_part(plan: BodyPlan, heavy: bool) -> Option<StrikingPart> {
    use StrikingPart::{Claw, Horns, Jaw};
    Some(match plan {
        BodyPlan::Humanoid | BodyPlan::Dummy | BodyPlan::Skeleton => return None,
        // The Mirefin rakes with its claw and bites (#1704); the ogre backhands with its free
        // hand and brings its club down, both from its arms.
        BodyPlan::Mirefin if heavy => Jaw,
        BodyPlan::Mirefin | BodyPlan::Ogre => Claw,
        BodyPlan::Crayfish => Claw,
        BodyPlan::Stag | BodyPlan::Ram => Horns,
        BodyPlan::Wolf
        | BodyPlan::Boar
        | BodyPlan::Rat
        | BodyPlan::Bear
        | BodyPlan::Spider
        | BodyPlan::Lurker
        | BodyPlan::Lynx
        | BodyPlan::Adder
        | BodyPlan::Bat
        | BodyPlan::Badger
        | BodyPlan::Toad => Jaw,
    })
}

/// How `plan`'s bodies collide.
pub(super) const fn collision_shape(plan: BodyPlan) -> CollisionShape {
    match plan {
        BodyPlan::Humanoid
        | BodyPlan::Dummy
        | BodyPlan::Mirefin
        | BodyPlan::Ogre
        | BodyPlan::Skeleton => CollisionShape::Upright,
        _ => CollisionShape::RadiusFromWidth,
    }
}

/// Each body's one height in centimetres: drawn, struck and collided at it.
pub(super) const HEIGHTS: &[(BodyPlan, &str, u16)] = &[
    (BodyPlan::Humanoid, "Player", 180),
    (BodyPlan::Wolf, "Timber Wolf", 90),
    (BodyPlan::Wolf, "Druid wolf form", 90),
    (BodyPlan::Wolf, "Druid companion wolf", 80),
    (BodyPlan::Rat, "Grain Rat", 30),
    (BodyPlan::Boar, "Young Boar", 90),
    (BodyPlan::Boar, "Ironback", 120),
    (BodyPlan::Bear, "Brown Bear", 130),
    (BodyPlan::Bear, "Old Scarback", 156),
    (BodyPlan::Spider, "Cave Spider", 46),
    (BodyPlan::Lurker, "Marsh Lurker", 30),
    (BodyPlan::Lynx, "Forest Lynx", 80),
    (BodyPlan::Adder, "Marsh Adder", 20),
    (BodyPlan::Bat, "Cave Bat", 38),
    (BodyPlan::Crayfish, "River Crayfish", 32),
    (BodyPlan::Stag, "Southwood Stag", 200),
    (BodyPlan::Badger, "Millbrook Badger", 36),
    (BodyPlan::Ram, "Highland Ram", 100),
    (BodyPlan::Toad, "Bog Toad", 36),
    (BodyPlan::Mirefin, "Mirefin Lurker", 160),
    (BodyPlan::Mirefin, "Old Tarnjaw", 220),
    (BodyPlan::Ogre, "Hill Ogre", 280),
    (BodyPlan::Ogre, "Shrine Warden", 280),
    (BodyPlan::Skeleton, "Raised skeleton", 160),
];

/// One volume: its part and the joints whose vertices it fits.
pub(super) type Group = (BodyPart, &'static [&'static str]);

/// Whether `kind`'s legs are split in two (#1692): each leg two [`groups`] in a row, its upper
/// leg then its lower.
const fn split_legs(kind: Kind) -> bool {
    !matches!(
        kind,
        Kind::Ranger | Kind::Adder | Kind::Bat | Kind::Crayfish
    )
}

/// `kind`'s [`groups`] with each split leg one volume again (#1692), as a creature's blow is
/// measured until it strikes from its declared part.
pub(super) fn whole_legs(kind: Kind) -> Vec<(BodyPart, Vec<&'static str>)> {
    let mut whole: Vec<(BodyPart, Vec<&'static str>)> = Vec::new();
    let mut upper = true;
    for (part, joints) in groups(kind) {
        if part == BodyPart::Leg && split_legs(kind) {
            if !upper && let Some((_, leg)) = whole.last_mut() {
                leg.extend_from_slice(joints);
                upper = true;
                continue;
            }
            upper = false;
        }
        whole.push((part, joints.to_vec()));
    }
    whole
}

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
pub(super) fn groups(kind: Kind) -> Vec<Group> {
    use BodyPart::{Arm, Head, Leg, Tail, Torso, Wing};
    // A two-joint leg is two volumes (#1692): its upper leg, then its shin and paw.
    const QUADRUPED: [Group; 10] = [
        (Head, &["Head", "Jaw", "Neck", "EarL", "EarR"]),
        (Torso, &["Body", "Hips", "Chest"]),
        (Leg, &["LegFL"]),
        (Leg, &["ShinFL", "PawFL"]),
        (Leg, &["LegFR"]),
        (Leg, &["ShinFR", "PawFR"]),
        (Leg, &["LegHL"]),
        (Leg, &["ShinHL", "PawHL"]),
        (Leg, &["LegHR"]),
        (Leg, &["ShinHR", "PawHR"]),
    ];
    // The paws ride IK foot joints, which hold no volume.
    const RUNNER: [Group; 10] = [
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
        (Leg, &["FrontUpperLeg.L"]),
        (Leg, &["FrontLowerLeg.L"]),
        (Leg, &["FrontUpperLeg.R"]),
        (Leg, &["FrontLowerLeg.R"]),
        (Leg, &["BackLeg.L", "BackUpperLeg.L"]),
        (Leg, &["BackLowerLeg.L"]),
        (Leg, &["BackLeg.R", "BackUpperLeg.R"]),
        (Leg, &["BackLowerLeg.R"]),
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
            (Leg, &["FrontLeg.L", "FrontUpLeg.L", "FrontLowLeg.L"]),
            (Leg, &["FrontFoot.L"]),
            (Leg, &["FrontLeg.R", "FrontUpLeg.R", "FrontLowLeg.R"]),
            (Leg, &["FrontFoot.R"]),
            (Leg, &["BackLeg.L", "BackUpLeg.L", "BackLowLeg.L"]),
            (Leg, &["BackFoot.L"]),
            (Leg, &["BackLeg.R", "BackUpLeg.R", "BackLowLeg.R"]),
            (Leg, &["BackFoot.R"]),
        ],
        Kind::Boar | Kind::Bear | Kind::Ram | Kind::Badger => QUADRUPED.to_vec(),
        Kind::Lynx => {
            let mut groups = QUADRUPED.to_vec();
            groups[6] = (Leg, &["LegHL", "ShinHL"]);
            groups[7] = (Leg, &["PawHL"]);
            groups[8] = (Leg, &["LegHR", "ShinHR"]);
            groups[9] = (Leg, &["PawHR"]);
            groups
        }
        Kind::Lurker => {
            let mut groups = QUADRUPED.to_vec();
            groups.push((Tail, &["Tail1", "Tail2", "Tail3"]));
            groups
        }
        Kind::Spider => vec![
            (Head, &["FangL", "FangR"]),
            (Torso, &["Body"]),
            (Torso, &["Abdomen"]),
            (Leg, &["LegL1"]),
            (Leg, &["ShinL1"]),
            (Leg, &["LegL2"]),
            (Leg, &["ShinL2"]),
            (Leg, &["LegL3"]),
            (Leg, &["ShinL3"]),
            (Leg, &["LegL4"]),
            (Leg, &["ShinL4"]),
            (Leg, &["LegR1"]),
            (Leg, &["ShinR1"]),
            (Leg, &["LegR2"]),
            (Leg, &["ShinR2"]),
            (Leg, &["LegR3"]),
            (Leg, &["ShinR3"]),
            (Leg, &["LegR4"]),
            (Leg, &["ShinR4"]),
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
        // The monsters kit's upright rigs (#1704): a club or sword (`Weapon`, `WeaponTip`) is
        // no part of the body a blow may land on.
        Kind::Mirefin | Kind::Ogre | Kind::Skeleton => {
            let mut groups = vec![
                (Head, &["Neck", "Head", "Jaw"][..]),
                (
                    Torso,
                    &["Hips", "Spine", "Chest", "Shoulder.L", "Shoulder.R"],
                ),
                (Arm, &["UpperArm.L"]),
                (Arm, &["Forearm.L", "Hand.L", "Fingers.L"]),
                (Arm, &["UpperArm.R"]),
                (Arm, &["Forearm.R", "Hand.R", "Fingers.R"]),
                (Leg, &["Thigh.L"]),
                (Leg, &["Shin.L", "Foot.L", "Toe.L"]),
                (Leg, &["Thigh.R"]),
                (Leg, &["Shin.R", "Foot.R", "Toe.R"]),
            ];
            if kind == Kind::Mirefin {
                groups.push((Tail, &["Tail", "Tail2"]));
            }
            groups
        }
        Kind::Toad => vec![
            (Head, &["Head", "Jaw", "Throat"]),
            (Torso, &["Body"]),
            (Arm, &["ArmFL", "HandFL"]),
            (Arm, &["ArmFR", "HandFR"]),
            (Leg, &["ThighHL", "ShinHL"]),
            (Leg, &["FootHL"]),
            (Leg, &["ThighHR", "ShinHR"]),
            (Leg, &["FootHR"]),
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
