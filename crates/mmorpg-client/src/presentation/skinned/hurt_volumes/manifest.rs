//! The authored manifest of each body plan (#1692): the only hand-written part of its body
//! description. Everything else (the volumes, the footprint, the striking part's path, the
//! drawn blade) is measured from the shipped model and clips by the generator ([`super`]).
//!
//! - The joints whose vertices each volume fits ([`groups`]): a beast's two-joint leg is two
//!   volumes (#1692), its upper leg and its shin with the paw, so neither spans the bent joint.
//!   A monster's arm and leg are three each (#1724): its upper arm, forearm and hand, its thigh,
//!   shin and foot, so none spans a bent joint.
//! - What each attack strikes with ([`striking_part`]): the jaw, a claw, a paw, the horns or a
//!   held weapon.
//! - How the body collides ([`collision_shape`]): owner decision (Atlas 5.2.i1692), a beast's
//!   capsule radius comes from its width and its muzzle and tail overhang by an accepted amount.
//! - The joints of a held weapon ([`HELD`], #1724): no part of the body, neither struck nor
//!   collided with.
//! - Each body's one height ([`HEIGHTS`]): a creature template's, the player's and the Druid's
//!   wolf bodies'.
//! - The humanoid's joint-chain skeleton ([`HUMANOID`], #1718): which rig joints its segments
//!   run between. Its volumes are those segments, not capsules fitted part by part.
use super::*;
use mmorpg_core::hurt::body::{CollisionShape, StrikingPart};

/// What `plan`'s quick or `heavy` attack strikes with.
pub(super) const fn striking_part(plan: BodyPlan, heavy: bool) -> Option<StrikingPart> {
    use StrikingPart::{Claw, Horns, Jaw, Paw, Weapon};
    Some(match plan {
        BodyPlan::Humanoid | BodyPlan::Dummy | BodyPlan::Skeleton => return None,
        // The bear's quick attack is a swipe (its jaw sweeps across, its paw leads, #1692) and
        // the badger's flurry opens with its claw (#998); their heavy attacks bite.
        BodyPlan::Bear | BodyPlan::Badger if !heavy => Paw,
        // The Mirefin rakes with its claw and bites (#1704); the ogre backhands with its free
        // hand and brings its club down (#1724: the club's head, not its arm).
        BodyPlan::Mirefin if heavy => Jaw,
        BodyPlan::Ogre if heavy => Weapon,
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

/// How `plan`'s bodies collide. The Mirefin's tail overhangs like a beast's (#1724), so it takes
/// its radius from its width as they do.
pub(super) const fn collision_shape(plan: BodyPlan) -> CollisionShape {
    match plan {
        BodyPlan::Humanoid | BodyPlan::Dummy | BodyPlan::Ogre | BodyPlan::Skeleton => {
            CollisionShape::Upright
        }
        _ => CollisionShape::RadiusFromWidth,
    }
}

/// The monsters kit's held-weapon joints (#1704): the ogre's club and the skeleton's sword. A
/// weapon is no part of the body (#1724): no volume lists it, the body's footprint and reach
/// leave it out, and a blow it strikes is measured at it ([`StrikingPart::Weapon`]).
pub(super) const HELD: [&str; 2] = ["Weapon", "WeaponTip"];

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

/// A joint of a body's skeleton (#1718).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Joint {
    /// A rig bone's origin.
    Bone(&'static str),
    /// The middle of a bone's vertices, carried with the bone: the head's ball.
    Centre(&'static str),
    /// Where a bone with no joint after it in the chain ends: as far along it, from its origin
    /// through its vertices' middle, as 97 % of its vertices reach. A paw's toes, a shin's foot.
    Tip(&'static str),
}

impl Joint {
    /// Its name in the generated description.
    pub(super) fn name(self) -> String {
        match self {
            Self::Bone(bone) => bone.to_owned(),
            Self::Centre(bone) => format!("{bone} centre"),
            Self::Tip(bone) => format!("{bone} tip"),
        }
    }
}

/// One segment of a joint-chain skeleton (#1718): a capsule from one joint to the next, so two
/// segments meeting at a joint share that end exactly, as thick as most vertices of its bones
/// lie from it.
pub(super) struct Segment {
    pub part: BodyPart,
    pub ends: [Joint; 2],
    /// The bones whose vertices it covers.
    pub joints: &'static [&'static str],
}

/// The humanoid's skeleton (#1718, owner decision 2026-12-08: a pictogram stick figure, hidden
/// behind the drawn art), in the order of its volumes: the trunk from the pelvis to the chest
/// and on to the neck, the neck up to the head's ball, then each arm from the neck across the
/// collarbone to the shoulder, elbow, wrist and fingers, and each leg from the hip to the knee,
/// ankle and toes. Each limb segment runs joint to joint; the hips sit inside the pelvis's end.
pub(super) const HUMANOID: [Segment; 18] = {
    use BodyPart::{Arm, Head, Leg, Torso};
    use Joint::{Bone, Centre};
    const NECK: Joint = Bone("neck_01");
    [
        Segment {
            part: Torso,
            ends: [Bone("pelvis"), Bone("spine_03")],
            joints: &["pelvis", "spine_01", "spine_02"],
        },
        Segment {
            part: Torso,
            ends: [Bone("spine_03"), NECK],
            joints: &["spine_03"],
        },
        Segment {
            part: Head,
            ends: [NECK, Centre("Head")],
            joints: &["neck_01"],
        },
        Segment {
            part: Head,
            ends: [Centre("Head"), Centre("Head")],
            joints: &["Head"],
        },
        Segment {
            part: Torso,
            ends: [NECK, Bone("upperarm_l")],
            joints: &["clavicle_l"],
        },
        Segment {
            part: Arm,
            ends: [Bone("upperarm_l"), Bone("lowerarm_l")],
            joints: &["upperarm_l"],
        },
        Segment {
            part: Arm,
            ends: [Bone("lowerarm_l"), Bone("hand_l")],
            joints: &["lowerarm_l"],
        },
        Segment {
            part: Arm,
            ends: [Bone("hand_l"), Bone("middle_03_l")],
            joints: &HAND_L,
        },
        Segment {
            part: Torso,
            ends: [NECK, Bone("upperarm_r")],
            joints: &["clavicle_r"],
        },
        Segment {
            part: Arm,
            ends: [Bone("upperarm_r"), Bone("lowerarm_r")],
            joints: &["upperarm_r"],
        },
        Segment {
            part: Arm,
            ends: [Bone("lowerarm_r"), Bone("hand_r")],
            joints: &["lowerarm_r"],
        },
        Segment {
            part: Arm,
            ends: [Bone("hand_r"), Bone("middle_03_r")],
            joints: &HAND_R,
        },
        Segment {
            part: Leg,
            ends: [Bone("thigh_l"), Bone("calf_l")],
            joints: &["thigh_l"],
        },
        Segment {
            part: Leg,
            ends: [Bone("calf_l"), Bone("foot_l")],
            joints: &["calf_l"],
        },
        Segment {
            part: Leg,
            ends: [Bone("foot_l"), Bone("ball_leaf_l")],
            joints: &["foot_l", "ball_l", "ball_leaf_l"],
        },
        Segment {
            part: Leg,
            ends: [Bone("thigh_r"), Bone("calf_r")],
            joints: &["thigh_r"],
        },
        Segment {
            part: Leg,
            ends: [Bone("calf_r"), Bone("foot_r")],
            joints: &["calf_r"],
        },
        Segment {
            part: Leg,
            ends: [Bone("foot_r"), Bone("ball_leaf_r")],
            joints: &["foot_r", "ball_r", "ball_leaf_r"],
        },
    ]
};

/// Whether `kind`'s legs are split in two (#1692): each leg two [`groups`] in a row, its upper
/// leg then its lower. A monster's three are kept apart (#1724).
const fn split_legs(kind: Kind) -> bool {
    !matches!(
        kind,
        Kind::Ranger
            | Kind::Adder
            | Kind::Bat
            | Kind::Crayfish
            | Kind::Mirefin
            | Kind::Ogre
            | Kind::Skeleton
    )
}

/// `kind`'s [`groups`] with each split leg one volume again (#1692), as a creature's blow is
/// measured until it strikes from its declared part.
pub(super) fn whole_legs(kind: Kind) -> Vec<(BodyPart, Vec<&'static str>)> {
    let mut whole: Vec<(BodyPart, Vec<&'static str>)> = Vec::new();
    let mut upper = true;
    for (part, joints) in fitted_groups(kind) {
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

/// The volumes of `kind`, in order: its joint-chain skeleton's segments (#1718), or, for a body
/// without one, its volumes fitted part by part ([`fitted_groups`]).
pub(super) fn groups(kind: Kind) -> Vec<Group> {
    match skeleton(kind) {
        Some(segments) => segments
            .iter()
            .map(|segment| (segment.part, segment.joints))
            .collect(),
        None => fitted_groups(kind),
    }
}

/// The volumes of `kind` fitted part by part (#1539, #1692), in order: the head and torso first,
/// then the limbs left before right. A body with a joint-chain skeleton keeps these for its
/// blow, measured from whole legs ([`whole_legs`]).
pub(super) fn fitted_groups(kind: Kind) -> Vec<Group> {
    use BodyPart::{Arm, Head, Leg, Tail, Torso, Wing};
    // A two-joint leg is two volumes (#1692): its upper leg, then its shin and paw.
    const QUADRUPED: [Group; 10] = [
        (Head, &["Head", "Jaw", "Neck", "EarL", "EarR"]),
        (
            Torso,
            &[
                "Body",
                "Hips",
                "Spine",
                "Chest",
                "ShoulderFL",
                "ShoulderFR",
                "ShoulderHL",
                "ShoulderHR",
            ],
        ),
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
        Kind::Ranger => HUMANOID
            .iter()
            .map(|segment| (segment.part, segment.joints))
            .collect(),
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
        // The monsters kit's upright rigs (#1704): a club or sword ([`HELD`]) is no part of the
        // body a blow may land on. Each arm is its upper arm, forearm and clawed hand and each leg
        // its thigh, shin and foot (#1724), so no capsule spans a bent elbow, wrist, knee or
        // ankle.
        Kind::Mirefin | Kind::Ogre | Kind::Skeleton => {
            let mut groups = vec![
                (Head, &["Neck", "Head", "Jaw"][..]),
                (
                    Torso,
                    &["Hips", "Spine", "Chest", "Shoulder.L", "Shoulder.R"],
                ),
                (Arm, &["UpperArm.L"]),
                (Arm, &["Forearm.L"]),
                (Arm, &["Hand.L", "Fingers.L"]),
                (Arm, &["UpperArm.R"]),
                (Arm, &["Forearm.R"]),
                (Arm, &["Hand.R", "Fingers.R"]),
                (Leg, &["Thigh.L"]),
                (Leg, &["Shin.L"]),
                (Leg, &["Foot.L", "Toe.L"]),
                (Leg, &["Thigh.R"]),
                (Leg, &["Shin.R"]),
                (Leg, &["Foot.R", "Toe.R"]),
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
const HAND_L: [&str; 21] = {
    let mut joints = ["hand_l"; 21];
    let mut i = 0;
    while i < 20 {
        joints[i + 1] = FINGERS_L[i];
        i += 1;
    }
    joints
};
const HAND_R: [&str; 21] = {
    let mut joints = ["hand_r"; 21];
    let mut i = 0;
    while i < 20 {
        joints[i + 1] = FINGERS_R[i];
        i += 1;
    }
    joints
};

/// A segment from joint `a` to joint `b` of `part`, as thick as the vertices of `joints` lie.
const fn seg(part: BodyPart, a: Joint, b: Joint, joints: &'static [&'static str]) -> Segment {
    Segment {
        part,
        ends: [a, b],
        joints,
    }
}

/// `kind`'s joint-chain skeleton (#1718), if its body is one: the humanoid's (slice 1) and the
/// beasts' (slice 3).
pub(super) fn skeleton(kind: Kind) -> Option<&'static [Segment]> {
    Some(match kind {
        Kind::Ranger => &HUMANOID,
        Kind::Wolf | Kind::Stag => &RUNNER_SKELETON,
        Kind::Bear | Kind::Boar => &BEAR_SKELETON,
        Kind::Ram => &RAM_SKELETON,
        Kind::Badger => &BADGER_SKELETON,
        Kind::Lynx => &LYNX_SKELETON,
        Kind::Lurker => &LURKER_SKELETON,
        Kind::Rat => &RAT_SKELETON,
        Kind::Spider => &SPIDER_SKELETON,
        Kind::Adder => &ADDER_SKELETON,
        Kind::Bat => &BAT_SKELETON,
        Kind::Crayfish => &CRAYFISH_SKELETON,
        Kind::Toad => &TOAD_SKELETON,
        _ => return None,
    })
}

use BodyPart::{Arm as A, Head as H, Leg as L, Tail as T, Torso as B, Wing as W};
use Joint::{Bone, Tip};

/// The wolf's and the stag's (#1718 slice 3): the spine from the back to the chest and on to
/// the neck, the neck to the skull's joint and the head to the muzzle (its rounded end at the
/// skull the head's ball), each foreleg shoulder–elbow–wrist and each hind leg hip–knee–hock,
/// as the legs' own bones end, and each paw on its IK foot joint to its toes. The tail holds no
/// volume.
const RUNNER_SKELETON: [Segment; 18] = [
    seg(
        B,
        Bone("Back"),
        Bone("Torso2"),
        &["Body", "Back", "Torso", "BackShoulder.L", "BackShoulder.R"],
    ),
    seg(
        B,
        Bone("Torso2"),
        Bone("Neck1"),
        &["Torso2", "Torso3", "FrontShoulder.L", "FrontShoulder.R"],
    ),
    seg(H, Bone("Neck1"), Bone("Head"), &["Neck1", "Neck2", "Neck3"]),
    seg(
        H,
        Bone("Head"),
        Tip("Head"),
        &[
            "Head", "Ear1.L", "Ear2.L", "Ear3.L", "Ear4.L", "Ear1.R", "Ear2.R", "Ear3.R", "Ear4.R",
        ],
    ),
    seg(
        L,
        Bone("FrontUpperLeg.L"),
        Bone("FrontLowerLeg.L"),
        &["FrontUpperLeg.L"],
    ),
    seg(
        L,
        Bone("FrontLowerLeg.L"),
        Tip("FrontLowerLeg.L"),
        &["FrontLowerLeg.L"],
    ),
    seg(
        L,
        Bone("IKFrontLeg.L"),
        Tip("FF.L"),
        &["IKFrontLeg.L", "FF.L"],
    ),
    seg(
        L,
        Bone("FrontUpperLeg.R"),
        Bone("FrontLowerLeg.R"),
        &["FrontUpperLeg.R"],
    ),
    seg(
        L,
        Bone("FrontLowerLeg.R"),
        Tip("FrontLowerLeg.R"),
        &["FrontLowerLeg.R"],
    ),
    seg(
        L,
        Bone("IKFrontLeg.R"),
        Tip("FF.R"),
        &["IKFrontLeg.R", "FF.R"],
    ),
    seg(L, Bone("BackLeg.L"), Bone("BackUpperLeg.L"), &["BackLeg.L"]),
    seg(
        L,
        Bone("BackUpperLeg.L"),
        Bone("BackLowerLeg.L"),
        &["BackUpperLeg.L"],
    ),
    seg(
        L,
        Bone("BackLowerLeg.L"),
        Tip("BackLowerLeg.L"),
        &["BackLowerLeg.L"],
    ),
    seg(
        L,
        Bone("IKBackLeg.L"),
        Tip("FFB.L"),
        &["IKBackLeg.L", "FFB.L"],
    ),
    seg(L, Bone("BackLeg.R"), Bone("BackUpperLeg.R"), &["BackLeg.R"]),
    seg(
        L,
        Bone("BackUpperLeg.R"),
        Bone("BackLowerLeg.R"),
        &["BackUpperLeg.R"],
    ),
    seg(
        L,
        Bone("BackLowerLeg.R"),
        Tip("BackLowerLeg.R"),
        &["BackLowerLeg.R"],
    ),
    seg(
        L,
        Bone("IKBackLeg.R"),
        Tip("FFB.R"),
        &["IKBackLeg.R", "FFB.R"],
    ),
];

/// The bear's and the boar's (#1979, their shared rig of asset-tooling #961): the spine from the
/// hips to the chest and on to the skull's joint, from there the head to the muzzle and the jaw to
/// its own tip, each leg hip–knee–paw–toes. The shoulders' skin counts to the trunk they hang
/// from, the bear's six neck vertices to the chest; the tail holds no volume.
const BEAR_SKELETON: [Segment; 16] = [
    seg(
        B,
        Bone("Body"),
        Bone("Chest"),
        &["Body", "Spine", "ShoulderHL", "ShoulderHR"],
    ),
    seg(
        B,
        Bone("Chest"),
        Bone("Head"),
        &["Chest", "ShoulderFL", "ShoulderFR", "Neck"],
    ),
    seg(H, Bone("Head"), Tip("Head"), &["Head", "EarL", "EarR"]),
    seg(H, Bone("Head"), Tip("Jaw"), &["Jaw"]),
    seg(L, Bone("LegFL"), Bone("ShinFL"), &["LegFL"]),
    seg(L, Bone("ShinFL"), Bone("PawFL"), &["ShinFL"]),
    seg(L, Bone("PawFL"), Tip("PawFL"), &["PawFL"]),
    seg(L, Bone("LegFR"), Bone("ShinFR"), &["LegFR"]),
    seg(L, Bone("ShinFR"), Bone("PawFR"), &["ShinFR"]),
    seg(L, Bone("PawFR"), Tip("PawFR"), &["PawFR"]),
    seg(L, Bone("LegHL"), Bone("ShinHL"), &["LegHL"]),
    seg(L, Bone("ShinHL"), Bone("PawHL"), &["ShinHL"]),
    seg(L, Bone("PawHL"), Tip("PawHL"), &["PawHL"]),
    seg(L, Bone("LegHR"), Bone("ShinHR"), &["LegHR"]),
    seg(L, Bone("ShinHR"), Bone("PawHR"), &["ShinHR"]),
    seg(L, Bone("PawHR"), Tip("PawHR"), &["PawHR"]),
];

/// The ram's (#1718 slice 3, on its rig of asset-tooling #1298): the spine from the hips to the
/// chest and the neck, from there one segment through the skull to the muzzle (its curled horns
/// widen it, so a ball about the skull alone would be half air), each ear from the skull to its
/// tip, each leg hip–knee–ankle–hoof. The shoulders' skin counts to the trunk they hang from; the
/// tail holds no volume.
const RAM_SKELETON: [Segment; 17] = [
    seg(
        B,
        Bone("Body"),
        Bone("Chest"),
        &["Body", "Spine", "ShoulderHL", "ShoulderHR"],
    ),
    seg(
        B,
        Bone("Chest"),
        Bone("Neck"),
        &["Chest", "ShoulderFL", "ShoulderFR"],
    ),
    seg(H, Bone("Neck"), Tip("Head"), &["Neck", "Head", "Jaw"]),
    seg(H, Bone("Head"), Tip("EarL"), &["EarL"]),
    seg(H, Bone("Head"), Tip("EarR"), &["EarR"]),
    seg(L, Bone("LegFL"), Bone("ShinFL"), &["LegFL"]),
    seg(L, Bone("ShinFL"), Bone("PawFL"), &["ShinFL"]),
    seg(L, Bone("PawFL"), Tip("PawFL"), &["PawFL"]),
    seg(L, Bone("LegFR"), Bone("ShinFR"), &["LegFR"]),
    seg(L, Bone("ShinFR"), Bone("PawFR"), &["ShinFR"]),
    seg(L, Bone("PawFR"), Tip("PawFR"), &["PawFR"]),
    seg(L, Bone("LegHL"), Bone("ShinHL"), &["LegHL"]),
    seg(L, Bone("ShinHL"), Bone("PawHL"), &["ShinHL"]),
    seg(L, Bone("PawHL"), Tip("PawHL"), &["PawHL"]),
    seg(L, Bone("LegHR"), Bone("ShinHR"), &["LegHR"]),
    seg(L, Bone("ShinHR"), Bone("PawHR"), &["ShinHR"]),
    seg(L, Bone("PawHR"), Tip("PawHR"), &["PawHR"]),
];

/// The badger's (#1718 slice 3, on its rig of asset-tooling #1298): the spine from the hips to the
/// chest and on to the skull's joint, from there the head to the muzzle, and each leg
/// knee–paw–claws. Its short upper legs lie inside the trunk and carry almost no skin, which counts
/// to the trunk; the tail holds no volume.
const BADGER_SKELETON: [Segment; 11] = [
    seg(
        B,
        Bone("Body"),
        Bone("Chest"),
        &[
            "Body",
            "Spine",
            "ShoulderHL",
            "ShoulderHR",
            "LegHL",
            "LegHR",
        ],
    ),
    seg(
        B,
        Bone("Chest"),
        Bone("Head"),
        &[
            "Chest",
            "ShoulderFL",
            "ShoulderFR",
            "LegFL",
            "LegFR",
            "Neck",
        ],
    ),
    seg(
        H,
        Bone("Head"),
        Tip("Head"),
        &["Head", "Jaw", "EarL", "EarR"],
    ),
    seg(L, Bone("ShinFL"), Bone("PawFL"), &["ShinFL"]),
    seg(L, Bone("PawFL"), Tip("PawFL"), &["PawFL"]),
    seg(L, Bone("ShinFR"), Bone("PawFR"), &["ShinFR"]),
    seg(L, Bone("PawFR"), Tip("PawFR"), &["PawFR"]),
    seg(L, Bone("ShinHL"), Bone("PawHL"), &["ShinHL"]),
    seg(L, Bone("PawHL"), Tip("PawHL"), &["PawHL"]),
    seg(L, Bone("ShinHR"), Bone("PawHR"), &["ShinHR"]),
    seg(L, Bone("PawHR"), Tip("PawHR"), &["PawHR"]),
];

/// The lynx's (#1718 slice 3, on its rig of asset-tooling #1298): the spine from the hips to the
/// chest and the neck, the neck to the skull's joint, from there the head to the muzzle and each
/// tall ear to its centre, each leg hip–knee–paw–toes. The shoulders' skin counts to the trunk they
/// hang from; the tail holds no volume.
const LYNX_SKELETON: [Segment; 18] = [
    seg(
        B,
        Bone("Hips"),
        Bone("Chest"),
        &["Hips", "Spine", "ShoulderHL", "ShoulderHR"],
    ),
    seg(
        B,
        Bone("Chest"),
        Bone("Neck"),
        &["Chest", "ShoulderFL", "ShoulderFR"],
    ),
    seg(H, Bone("Neck"), Bone("Head"), &["Neck"]),
    seg(H, Bone("Head"), Tip("Head"), &["Head", "Jaw"]),
    seg(H, Bone("Head"), Joint::Centre("EarL"), &["EarL"]),
    seg(H, Bone("Head"), Joint::Centre("EarR"), &["EarR"]),
    seg(L, Bone("LegFL"), Bone("ShinFL"), &["LegFL"]),
    seg(L, Bone("ShinFL"), Bone("PawFL"), &["ShinFL"]),
    seg(L, Bone("PawFL"), Tip("PawFL"), &["PawFL"]),
    seg(L, Bone("LegFR"), Bone("ShinFR"), &["LegFR"]),
    seg(L, Bone("ShinFR"), Bone("PawFR"), &["ShinFR"]),
    seg(L, Bone("PawFR"), Tip("PawFR"), &["PawFR"]),
    seg(L, Bone("LegHL"), Bone("ShinHL"), &["LegHL"]),
    seg(L, Bone("ShinHL"), Bone("PawHL"), &["ShinHL"]),
    seg(L, Bone("PawHL"), Tip("PawHL"), &["PawHL"]),
    seg(L, Bone("LegHR"), Bone("ShinHR"), &["LegHR"]),
    seg(L, Bone("ShinHR"), Bone("PawHR"), &["ShinHR"]),
    seg(L, Bone("PawHR"), Tip("PawHR"), &["PawHR"]),
];

/// The marsh lurker's (#1718 slice 3): the body to the skull's joint and the head on to the
/// snout, each sprawled leg hip–knee–foot and the tail from its root to its tip.
const LURKER_SKELETON: [Segment; 13] = [
    seg(B, Bone("Body"), Bone("Head"), &["Body"]),
    seg(H, Bone("Head"), Tip("Head"), &["Head", "Jaw"]),
    seg(L, Bone("LegFL"), Bone("ShinFL"), &["LegFL"]),
    seg(L, Bone("ShinFL"), Tip("ShinFL"), &["ShinFL"]),
    seg(L, Bone("LegFR"), Bone("ShinFR"), &["LegFR"]),
    seg(L, Bone("ShinFR"), Tip("ShinFR"), &["ShinFR"]),
    seg(L, Bone("LegHL"), Bone("ShinHL"), &["LegHL"]),
    seg(L, Bone("ShinHL"), Tip("ShinHL"), &["ShinHL"]),
    seg(L, Bone("LegHR"), Bone("ShinHR"), &["LegHR"]),
    seg(L, Bone("ShinHR"), Tip("ShinHR"), &["ShinHR"]),
    seg(T, Bone("Tail1"), Bone("Tail2"), &["Tail1"]),
    seg(T, Bone("Tail2"), Bone("Tail3"), &["Tail2"]),
    seg(T, Bone("Tail3"), Tip("Tail3"), &["Tail3"]),
];

/// The rat's (#1718 slice 3): the spine from the hips to the torso and the shoulders, the neck
/// to the skull's joint and the head to the snout, each leg shoulder or hip–knee–foot–toes. The
/// tail holds no volume.
const RAT_SKELETON: [Segment; 16] = [
    seg(B, Bone("Hips"), Bone("Torso"), &["Hips", "Body", "Back"]),
    seg(B, Bone("Torso"), Bone("Shoulders"), &["Torso"]),
    seg(H, Bone("Shoulders"), Bone("Head"), &["Shoulders", "Neck"]),
    seg(H, Bone("Head"), Tip("Head"), &["Head"]),
    seg(
        L,
        Bone("FrontUpLeg.L"),
        Bone("FrontLowLeg.L"),
        &["FrontLeg.L", "FrontUpLeg.L"],
    ),
    seg(
        L,
        Bone("FrontLowLeg.L"),
        Bone("FrontFoot.L"),
        &["FrontLowLeg.L"],
    ),
    seg(L, Bone("FrontFoot.L"), Tip("FrontFoot.L"), &["FrontFoot.L"]),
    seg(
        L,
        Bone("FrontUpLeg.R"),
        Bone("FrontLowLeg.R"),
        &["FrontLeg.R", "FrontUpLeg.R"],
    ),
    seg(
        L,
        Bone("FrontLowLeg.R"),
        Bone("FrontFoot.R"),
        &["FrontLowLeg.R"],
    ),
    seg(L, Bone("FrontFoot.R"), Tip("FrontFoot.R"), &["FrontFoot.R"]),
    seg(
        L,
        Bone("BackUpLeg.L"),
        Bone("BackLowLeg.L"),
        &["BackLeg.L", "BackUpLeg.L"],
    ),
    seg(
        L,
        Bone("BackLowLeg.L"),
        Bone("BackFoot.L"),
        &["BackLowLeg.L"],
    ),
    seg(L, Bone("BackFoot.L"), Tip("BackFoot.L"), &["BackFoot.L"]),
    seg(
        L,
        Bone("BackUpLeg.R"),
        Bone("BackLowLeg.R"),
        &["BackLeg.R", "BackUpLeg.R"],
    ),
    seg(
        L,
        Bone("BackLowLeg.R"),
        Bone("BackFoot.R"),
        &["BackLowLeg.R"],
    ),
    seg(L, Bone("BackFoot.R"), Tip("BackFoot.R"), &["BackFoot.R"]),
];

/// The cave spider's (#1718 slice 3): the body to the abdomen's joint and the abdomen on to its
/// tip, each fang from its root to its point, and each of the eight legs hip–knee–tip (20).
const SPIDER_SKELETON: [Segment; 20] = [
    seg(B, Bone("Body"), Bone("Abdomen"), &["Body"]),
    seg(B, Bone("Abdomen"), Tip("Abdomen"), &["Abdomen"]),
    seg(H, Bone("FangL"), Tip("FangL"), &["FangL"]),
    seg(H, Bone("FangR"), Tip("FangR"), &["FangR"]),
    seg(L, Bone("LegL1"), Bone("ShinL1"), &["LegL1"]),
    seg(L, Bone("ShinL1"), Tip("ShinL1"), &["ShinL1"]),
    seg(L, Bone("LegL2"), Bone("ShinL2"), &["LegL2"]),
    seg(L, Bone("ShinL2"), Tip("ShinL2"), &["ShinL2"]),
    seg(L, Bone("LegL3"), Bone("ShinL3"), &["LegL3"]),
    seg(L, Bone("ShinL3"), Tip("ShinL3"), &["ShinL3"]),
    seg(L, Bone("LegL4"), Bone("ShinL4"), &["LegL4"]),
    seg(L, Bone("ShinL4"), Tip("ShinL4"), &["ShinL4"]),
    seg(L, Bone("LegR1"), Bone("ShinR1"), &["LegR1"]),
    seg(L, Bone("ShinR1"), Tip("ShinR1"), &["ShinR1"]),
    seg(L, Bone("LegR2"), Bone("ShinR2"), &["LegR2"]),
    seg(L, Bone("ShinR2"), Tip("ShinR2"), &["ShinR2"]),
    seg(L, Bone("LegR3"), Bone("ShinR3"), &["LegR3"]),
    seg(L, Bone("ShinR3"), Tip("ShinR3"), &["ShinR3"]),
    seg(L, Bone("LegR4"), Bone("ShinR4"), &["LegR4"]),
    seg(L, Bone("ShinR4"), Tip("ShinR4"), &["ShinR4"]),
];

/// The adder's (#1718 slice 3): the head from the skull's joint to the snout, and the spine in
/// two-bone segments from the neck to the tail's tip, its first two the torso.
const ADDER_SKELETON: [Segment; 8] = [
    seg(H, Bone("Head"), Tip("Head"), &["Head", "Jaw", "Tongue"]),
    seg(B, Bone("Spine1"), Bone("Spine3"), &["Spine1", "Spine2"]),
    seg(B, Bone("Spine3"), Bone("Spine5"), &["Spine3", "Spine4"]),
    seg(T, Bone("Spine5"), Bone("Spine7"), &["Spine5", "Spine6"]),
    seg(T, Bone("Spine7"), Bone("Spine9"), &["Spine7", "Spine8"]),
    seg(T, Bone("Spine9"), Bone("Spine11"), &["Spine9", "Spine10"]),
    seg(T, Bone("Spine11"), Bone("Spine13"), &["Spine11", "Spine12"]),
    seg(T, Bone("Spine13"), Tip("Spine14"), &["Spine13", "Spine14"]),
];

/// The cave bat's (#1718 slice 3): the body to the skull's joint and the head on to the snout,
/// each leg and the tail from the body (the torso's, as fitted), and each wing shoulder–elbow–
/// wrist with its three fingers from the wrist, the membranes' few vertices measured with the
/// forearm.
const BAT_SKELETON: [Segment; 15] = [
    seg(B, Bone("Body"), Bone("Head"), &["Body"]),
    seg(
        H,
        Bone("Head"),
        Tip("Head"),
        &["Head", "EarL", "EarR", "Jaw"],
    ),
    seg(B, Bone("LegL"), Tip("LegL"), &["LegL"]),
    seg(B, Bone("LegR"), Tip("LegR"), &["LegR"]),
    seg(B, Bone("Tail"), Tip("Tail"), &["Tail"]),
    seg(W, Bone("ArmL"), Bone("ForeL"), &["ArmL"]),
    seg(
        W,
        Bone("ForeL"),
        Tip("ForeL"),
        &["ForeL", "Mem1L", "Mem2L", "Mem3L", "Mem4L"],
    ),
    seg(W, Bone("Dig3L"), Tip("Dig3L"), &["Dig3L"]),
    seg(W, Bone("Dig4L"), Tip("Dig4L"), &["Dig4L"]),
    seg(W, Bone("Dig5L"), Tip("Dig5L"), &["Dig5L"]),
    seg(W, Bone("ArmR"), Bone("ForeR"), &["ArmR"]),
    seg(
        W,
        Bone("ForeR"),
        Tip("ForeR"),
        &["ForeR", "Mem1R", "Mem2R", "Mem3R", "Mem4R"],
    ),
    seg(W, Bone("Dig3R"), Tip("Dig3R"), &["Dig3R"]),
    seg(W, Bone("Dig4R"), Tip("Dig4R"), &["Dig4R"]),
    seg(W, Bone("Dig5R"), Tip("Dig5R"), &["Dig5R"]),
];

/// The crayfish's (#1718 slice 3): the body to the tail's root, each antenna, each claw
/// shoulder–wrist–pincer, each of the eight legs one segment from the hip to its tip (a leg's
/// two bones are 3 cm, and two segments each would take the body past 20 volumes), and the tail
/// in three segments to the fan's tip (18).
const CRAYFISH_SKELETON: [Segment; 18] = [
    seg(B, Bone("Body"), Bone("Tail1"), &["Body"]),
    seg(B, Bone("AntennaL"), Tip("AntennaL"), &["AntennaL"]),
    seg(B, Bone("AntennaR"), Tip("AntennaR"), &["AntennaR"]),
    seg(A, Bone("ArmL"), Bone("HandL"), &["ArmL"]),
    seg(A, Bone("HandL"), Tip("HandL"), &["HandL", "FingerL"]),
    seg(A, Bone("ArmR"), Bone("HandR"), &["ArmR"]),
    seg(A, Bone("HandR"), Tip("HandR"), &["HandR", "FingerR"]),
    seg(L, Bone("LegL1"), Tip("ShinL1"), &["LegL1", "ShinL1"]),
    seg(L, Bone("LegL2"), Tip("ShinL2"), &["LegL2", "ShinL2"]),
    seg(L, Bone("LegL3"), Tip("ShinL3"), &["LegL3", "ShinL3"]),
    seg(L, Bone("LegL4"), Tip("ShinL4"), &["LegL4", "ShinL4"]),
    seg(L, Bone("LegR1"), Tip("ShinR1"), &["LegR1", "ShinR1"]),
    seg(L, Bone("LegR2"), Tip("ShinR2"), &["LegR2", "ShinR2"]),
    seg(L, Bone("LegR3"), Tip("ShinR3"), &["LegR3", "ShinR3"]),
    seg(L, Bone("LegR4"), Tip("ShinR4"), &["LegR4", "ShinR4"]),
    seg(T, Bone("Tail1"), Bone("Tail2"), &["Tail1"]),
    seg(T, Bone("Tail2"), Bone("Tail3"), &["Tail2"]),
    seg(T, Bone("Tail3"), Tip("Fan"), &["Tail3", "Fan"]),
];

/// The marsh toad's (#1718 slice 3): the body to the skull's joint and the head on to the snout
/// with its jaw and throat, each foreleg shoulder–wrist–fingers and each hind leg hip–knee–
/// ankle–toes (12).
const TOAD_SKELETON: [Segment; 12] = [
    seg(B, Bone("Body"), Bone("Head"), &["Body"]),
    seg(H, Bone("Head"), Tip("Head"), &["Head", "Jaw", "Throat"]),
    seg(A, Bone("ArmFL"), Bone("HandFL"), &["ArmFL"]),
    seg(A, Bone("HandFL"), Tip("HandFL"), &["HandFL"]),
    seg(A, Bone("ArmFR"), Bone("HandFR"), &["ArmFR"]),
    seg(A, Bone("HandFR"), Tip("HandFR"), &["HandFR"]),
    seg(L, Bone("ThighHL"), Bone("ShinHL"), &["ThighHL"]),
    seg(L, Bone("ShinHL"), Bone("FootHL"), &["ShinHL"]),
    seg(L, Bone("FootHL"), Tip("FootHL"), &["FootHL"]),
    seg(L, Bone("ThighHR"), Bone("ShinHR"), &["ThighHR"]),
    seg(L, Bone("ShinHR"), Bone("FootHR"), &["ShinHR"]),
    seg(L, Bone("FootHR"), Tip("FootHR"), &["FootHR"]),
];
