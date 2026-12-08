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
//! - The humanoid's joint-chain skeleton ([`HUMANOID`], #1718): which rig joints its segments
//!   run between. Its volumes are those segments, not capsules fitted part by part.
use super::*;
use mmorpg_core::hurt::body::{CollisionShape, StrikingPart};

/// What `plan`'s quick or `heavy` attack strikes with.
pub(super) const fn striking_part(plan: BodyPlan, heavy: bool) -> Option<StrikingPart> {
    use StrikingPart::{Claw, Horns, Jaw, Paw};
    Some(match plan {
        BodyPlan::Humanoid | BodyPlan::Dummy | BodyPlan::Skeleton => return None,
        // The bear's quick attack is a swipe (its jaw sweeps across, its paw leads, #1692) and
        // the badger's flurry opens with its claw (#998); their heavy attacks bite.
        BodyPlan::Bear | BodyPlan::Badger if !heavy => Paw,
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
/// four-legged beasts' (slice 3).
pub(super) fn skeleton(kind: Kind) -> Option<&'static [Segment]> {
    Some(match kind {
        Kind::Ranger => &HUMANOID,
        Kind::Wolf | Kind::Stag => &RUNNER_SKELETON,
        Kind::Bear | Kind::Boar => &HOOFED_SKELETON,
        Kind::Ram => &RAM_SKELETON,
        Kind::Badger => &BADGER_SKELETON,
        Kind::Lynx => &LYNX_SKELETON,
        Kind::Lurker => &LURKER_SKELETON,
        Kind::Rat => &RAT_SKELETON,
        _ => return None,
    })
}

use BodyPart::{Head as H, Leg as L, Tail as T, Torso as B};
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

/// The bear's and the boar's (#1718 slice 3): the body from the hips to the skull's joint, the
/// head on to the muzzle, and each leg hip–knee–hoof, the shin ending at its tip (no paw bone).
/// The tail holds no volume.
const HOOFED_SKELETON: [Segment; 10] = [
    seg(B, Bone("Body"), Bone("Head"), &["Body"]),
    seg(
        H,
        Bone("Head"),
        Tip("Head"),
        &["Head", "Jaw", "EarL", "EarR"],
    ),
    seg(L, Bone("LegFL"), Bone("ShinFL"), &["LegFL"]),
    seg(L, Bone("ShinFL"), Tip("ShinFL"), &["ShinFL"]),
    seg(L, Bone("LegFR"), Bone("ShinFR"), &["LegFR"]),
    seg(L, Bone("ShinFR"), Tip("ShinFR"), &["ShinFR"]),
    seg(L, Bone("LegHL"), Bone("ShinHL"), &["LegHL"]),
    seg(L, Bone("ShinHL"), Tip("ShinHL"), &["ShinHL"]),
    seg(L, Bone("LegHR"), Bone("ShinHR"), &["LegHR"]),
    seg(L, Bone("ShinHR"), Tip("ShinHR"), &["ShinHR"]),
];

/// The ram's (#1718 slice 3): as [`HOOFED_SKELETON`], the body to the neck and the neck to the
/// skull's joint.
const RAM_SKELETON: [Segment; 11] = [
    seg(B, Bone("Body"), Bone("Neck"), &["Body"]),
    seg(H, Bone("Neck"), Bone("Head"), &["Neck"]),
    seg(H, Bone("Head"), Tip("Head"), &["Head", "EarL", "EarR"]),
    seg(L, Bone("LegFL"), Bone("ShinFL"), &["LegFL"]),
    seg(L, Bone("ShinFL"), Tip("ShinFL"), &["ShinFL"]),
    seg(L, Bone("LegFR"), Bone("ShinFR"), &["LegFR"]),
    seg(L, Bone("ShinFR"), Tip("ShinFR"), &["ShinFR"]),
    seg(L, Bone("LegHL"), Bone("ShinHL"), &["LegHL"]),
    seg(L, Bone("ShinHL"), Tip("ShinHL"), &["ShinHL"]),
    seg(L, Bone("LegHR"), Bone("ShinHR"), &["LegHR"]),
    seg(L, Bone("ShinHR"), Tip("ShinHR"), &["ShinHR"]),
];

/// The badger's (#1718 slice 3): as [`HOOFED_SKELETON`], each leg hip–knee–paw–claws.
const BADGER_SKELETON: [Segment; 14] = [
    seg(B, Bone("Body"), Bone("Head"), &["Body"]),
    seg(H, Bone("Head"), Tip("Head"), &["Head", "Jaw"]),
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

/// The lynx's (#1718 slice 3): the spine from the hips to the chest and the neck, the neck to
/// the skull's joint and the head to the muzzle, each leg hip–knee–paw–toes. The tail holds no
/// volume.
const LYNX_SKELETON: [Segment; 16] = [
    seg(B, Bone("Hips"), Bone("Chest"), &["Hips"]),
    seg(B, Bone("Chest"), Bone("Neck"), &["Chest"]),
    seg(H, Bone("Neck"), Bone("Head"), &["Neck"]),
    seg(
        H,
        Bone("Head"),
        Tip("Head"),
        &["Head", "Jaw", "EarL", "EarR"],
    ),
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
