//! Where each basic strike's clip carries the weapon (#1249): the blade sweeps `sim-combat`
//! places every strike's reach, arc and height band by, measured here from the shipped clips
//! so the zone hits where the weapon is drawn.
//!
//! A strike is the clip both clients play for it ([`melee_clips`]) on the Ranger figure at a
//! player's drawn height, facing +Z, striking with the joint its clip records for its contact:
//! the weapon that hand holds in its family's loadout, else the fist, else the joint itself.
//! The sweep covers the clip from 0.1 s before that contact to 0.05 s after: the farthest the
//! striking end gets from the body's vertical axis, how far it turns from the facing while
//! ahead and past half that distance, and its lowest and highest point above the feet.
//!
//! It also writes each strike's slash (#1315, `sim-combat`'s `strike_trace`): the striking
//! weapon's segment (grip end to far end, the knuckles to a fist's reach, or one joint) every
//! 1/120 s over the active frames (4 ticks before the contact to 2 after, a narrower window than
//! the sweep's, so a wind-up held overhead is no hitbox), its family's thickness, and the upper
//! body's pivot (`spine_01`) and the tip at the contact frame.
use super::*;
use mmorpg_core::{StrikeVariant, WeaponFamily};
use mmorpg_presentation::units::imported::melee_clips;

const TABLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/melee/sweeps.rs"
);
/// A player's drawn height, in metres (`PLAYER_HALF_EXTENTS_UNITS` up, twice).
const HEIGHT: f32 = 1.8;
/// How far past the knuckles an empty fist strikes, in metres.
const FIST: f32 = 0.08;
/// The measured window around the contact, in seconds.
const BEFORE: f32 = 0.1;
const AFTER: f32 = 0.05;
/// The trace's active frames, in 1/120 s steps either side of the contact (#1315).
const TRACE_STEPS: [i32; 2] = [8, 4];
/// The traces' generated table.
const TRACES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/melee/traces.rs"
);

/// A slash's thickness in metres for `family` (#1315): forgiving, a hand's breadth either side
/// of the blade; a joint striking with itself (a shoulder charge) is a body's width.
fn radius(family: WeaponFamily, joint_only: bool) -> f32 {
    if joint_only {
        return 0.3;
    }
    match family {
        WeaponFamily::Dagger => 0.14,
        WeaponFamily::Unarmed | WeaponFamily::Bow => 0.2,
        WeaponFamily::TwoHanded => 0.2,
        _ => 0.17,
    }
}

/// One strike's measured slash: its pivot and tip at contact (height, ahead), its thickness and
/// its segments (grip end, then far end).
struct Trace {
    pivot: [i32; 2],
    focus: [i32; 2],
    radius: i32,
    segments: Vec<[i32; 6]>,
}

/// A joint striking with itself.
const IDENTITY: M4 = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

/// The loadout whose weapons `family` strikes with; `None` strikes with fists and the body.
fn loadout(family: WeaponFamily) -> Option<Loadout> {
    match family {
        WeaponFamily::Sword => Some(Loadout::SwordAndShield),
        WeaponFamily::Mace => Some(Loadout::FlangedMace),
        WeaponFamily::Dagger => Some(Loadout::TwinDaggers),
        WeaponFamily::Staff => Some(Loadout::GnarledStaff),
        WeaponFamily::Spear => Some(Loadout::Spear),
        WeaponFamily::TwoHanded => Some(Loadout::Greatsword),
        // The Ranger's bow rests on its back through a bash; it strikes as a fist does.
        WeaponFamily::Unarmed | WeaponFamily::Bow => None,
    }
}

/// The recorded contact of every clip that has one: its striking joint and seconds in.
fn contacts() -> BTreeMap<String, (String, f32)> {
    let clips: serde_json::Value =
        serde_json::from_slice(ranger_file(ranger_bundle::MOTIONS)).expect("clips JSON");
    clips["clips"]
        .as_array()
        .expect("a clip list")
        .iter()
        .filter_map(|clip| {
            let contact = &clip["contact"];
            let joint = contact["joint"].as_str()?.to_owned();
            let seconds = contact["seconds"].as_f64()? as f32;
            Some((clip["name"].as_str()?.to_owned(), (joint, seconds)))
        })
        .collect()
}

/// `family`'s `variant`: the clip measured and its sweep's tip, half arc, low and high.
fn measure(
    family: WeaponFamily,
    variant: StrikeVariant,
    contacts: &BTreeMap<String, (String, f32)>,
) -> (&'static str, [i32; 4], Trace) {
    let character = &asset(Kind::Ranger).model;
    let clip = melee_clips(family, variant)
        .into_iter()
        .find(|&clip| character.clips.contains_key(clip))
        .unwrap_or_else(|| panic!("no clip for {family:?} {variant:?}"));
    let duration = character.clips[clip].duration;
    let (striker, contact) = contacts
        .get(clip)
        .cloned()
        .unwrap_or_else(|| panic!("{clip} records no contact"));
    // What strikes, as a joint's frame and two ends along it: the weapon the contact's hand
    // holds, else that hand's fist, else the joint itself (a shoulder charge).
    let descriptor: serde_json::Value =
        serde_json::from_slice(ranger_file(ranger_bundle::SOCKETS)).expect("sockets");
    let item = loadout(family).and_then(|loadout| {
        Equipment::loadout(loadout)
            .items
            .iter()
            .find(|(_, joint, _)| *joint == striker)
    });
    let (joint, frame, ends): (&str, M4, [f32; 2]) = match (item, striker.as_str()) {
        (Some((item, joint, socket)), _) => (
            joint,
            socket.elements,
            [item.floor, item.floor + item.height],
        ),
        (None, "hand_r" | "hand_l") => {
            let (joint, socket) = socket(&descriptor, &format!("{striker}.weapon"));
            (joint, socket.elements, [0., FIST])
        }
        (None, _) => (striker.as_str(), IDENTITY, [0., 0.]),
    };
    let scale = HEIGHT / character.height;
    let placed = |m: &M4| {
        [
            (m[12] - character.centre[0]) * scale,
            (m[13] - character.floor) * scale,
            (m[14] - character.centre[1]) * scale,
        ]
    };
    let units = |metres: f32| (metres * 100.).round() as i32;
    let joint_only = ends[0] == ends[1];
    let mut segments = Vec::new();
    let mut tips = Vec::new();
    let steps = ((BEFORE + AFTER) * 120.).round() as u16;
    let at_contact = (BEFORE * 120.).round() as u16;
    let mut focus = [0.; 3];
    for step in 0..=steps {
        let time = (contact - BEFORE + f32::from(step) / 120.).clamp(0., duration);
        let pose = [Layer::single(clip, time)];
        let held = mul(
            &character
                .joint(joint, &pose)
                .expect("the striking joint")
                .elements,
            &frame,
        );
        let tip = ends
            .map(|y| placed(&mul(&held, &trs([0., y, 0.], [0., 0., 0., 1.], [1.; 3]))))
            .into_iter()
            .max_by(|a, b| a[0].hypot(a[2]).total_cmp(&b[0].hypot(b[2])))
            .expect("two ends");
        tips.push(tip);
        if step == at_contact {
            focus = tip;
        }
        let from_contact = i32::from(step) - i32::from(at_contact);
        if (-TRACE_STEPS[0]..=TRACE_STEPS[1]).contains(&from_contact) {
            let [grip, far] =
                ends.map(|y| placed(&mul(&held, &trs([0., y, 0.], [0., 0., 0., 1.], [1.; 3]))));
            // Grip first: the end nearer the body's axis.
            let [grip, far] = if grip[0].hypot(grip[2]) <= far[0].hypot(far[2]) {
                [grip, far]
            } else {
                [far, grip]
            };
            segments.push([grip[0], grip[1], grip[2], far[0], far[1], far[2]].map(units));
        }
    }
    let contact_pose = [Layer::single(clip, contact.clamp(0., duration))];
    let pivot = placed(
        &character
            .joint(UPPER_BODY_ROOT, &contact_pose)
            .expect("the upper body's root")
            .elements,
    );
    let trace = Trace {
        pivot: [units(pivot[1]), units(pivot[2])],
        focus: [units(focus[1]), units(focus[2])],
        radius: units(radius(family, joint_only)),
        segments,
    };
    let reach = tips.iter().map(|t| t[0].hypot(t[2])).fold(0., f32::max);
    let arc = tips
        .iter()
        .filter(|t| t[2] > 0. && t[0].hypot(t[2]) >= reach / 2.)
        .map(|t| t[0].atan2(t[2]).to_degrees().abs())
        .fold(0., f32::max);
    let low = tips.iter().map(|t| t[1]).fold(f32::MAX, f32::min);
    let high = tips.iter().map(|t| t[1]).fold(f32::MIN, f32::max);
    (
        clip,
        [units(reach), arc.round() as i32, units(low), units(high)],
        trace,
    )
}

/// The generated `sim-combat` tables: the sweeps and the traces.
fn tables() -> (String, String) {
    let contacts = contacts();
    let mut arms = String::new();
    let mut traces = String::new();
    for family in WeaponFamily::ALL {
        for variant in StrikeVariant::ALL {
            let (clip, [tip, arc, low, high], trace) = measure(family, variant, &contacts);
            arms += &format!(
                "        // {clip}\n        ({family:?}, {variant:?}) => BladeSweep::new({tip}, {arc}, {low}, {high}),\n"
            );
            let segments = trace
                .segments
                .iter()
                .map(|[gx, gy, gz, fx, fy, fz]| format!("[{gx}, {gy}, {gz}, {fx}, {fy}, {fz}]"))
                .collect::<Vec<_>>()
                .join(", ");
            let radius = trace.radius;
            let ([pivot_y, pivot_z], [focus_y, focus_z]) = (trace.pivot, trace.focus);
            traces += &format!(
                "        // {clip}\n        ({family:?}, {variant:?}) => StrikeTrace::new(\n            [{pivot_y}, {pivot_z}],\n            [{focus_y}, {focus_z}],\n            {radius},\n            &[{segments}],\n        ),\n"
            );
        }
    }
    let traces = format!(
        "//! Each basic strike's slash (#1315): the weapon's segment each 1/120 s over its active
//! frames around its contact, measured from the clip with its family's weapon. Generated: `MMORPG_UPDATE_FIXTURES=1
//! cargo test -p mmorpg-client blade_sweeps` measures the clips again; do not edit by hand.

use super::{{StrikeVariant, WeaponFamily}};
use crate::trace::StrikeTrace;

/// The trace of `family`'s `variant`.
#[must_use]
#[rustfmt::skip]
pub const fn strike_trace(family: WeaponFamily, variant: StrikeVariant) -> StrikeTrace {{
    use StrikeVariant::{{Finisher, First, Jumping, Running, Second}};
    use WeaponFamily::{{Bow, Dagger, Mace, Spear, Staff, Sword, TwoHanded, Unarmed}};
    match (family, variant) {{
{traces}    }}
}}
"
    );
    let sweeps = format!(
        "//! Each basic strike's blade sweep (#1249), measured from the clip that shows it with its
//! family's weapon. Generated: `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client
//! blade_sweeps` measures the clips again; do not edit by hand.

use super::{{BladeSweep, StrikeVariant, WeaponFamily}};

/// The sweep of `family`'s `variant`.
#[must_use]
pub const fn blade_sweep(family: WeaponFamily, variant: StrikeVariant) -> BladeSweep {{
    use StrikeVariant::{{Finisher, First, Jumping, Running, Second}};
    use WeaponFamily::{{Bow, Dagger, Mace, Spear, Staff, Sword, TwoHanded, Unarmed}};
    match (family, variant) {{
{arms}    }}
}}
"
    );
    (sweeps, traces)
}

#[test]
fn blade_sweeps_follow_the_strike_clips() {
    let (sweeps, traces) = tables();
    if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
        std::fs::write(TABLE, &sweeps).expect("the sweep table is writable");
        std::fs::write(TRACES, &traces).expect("the trace table is writable");
        return;
    }
    for (path, generated) in [(TABLE, sweeps), (TRACES, traces)] {
        let committed = std::fs::read_to_string(path).expect("the generated table");
        assert_eq!(
            committed, generated,
            "the strike clips moved: MMORPG_UPDATE_FIXTURES=1 re-measures {path}"
        );
    }
}

#[test]
fn a_strike_bend_turns_the_upper_body_about_the_model_x_axis() {
    // A downward aim (#1315) lowers the striking hand ahead of the body and leaves the feet,
    // as the browser's `bendUpperBody` does.
    let character = &asset(Kind::Ranger).model;
    let clip = melee_clips(WeaponFamily::Sword, StrikeVariant::First)
        .into_iter()
        .find(|&clip| character.clips.contains_key(clip))
        .expect("a sword clip");
    let pose = [Layer::single(clip, 0.4)];
    let bent = [Layer::single(clip, 0.4), Layer::bend(-0.6)];
    let at = |joint: &str, pose: &[Layer]| {
        let m = character.joint(joint, pose).expect("joint").elements;
        [m[12], m[13], m[14]]
    };
    let (hand, lowered) = (at("hand_r", &pose), at("hand_r", &bent));
    assert!(
        lowered[1] < hand[1] - 0.05 * character.height / HEIGHT,
        "{hand:?} {lowered:?}"
    );
    assert_eq!(at("foot_l", &pose), at("foot_l", &bent));
    let raised = at("hand_r", &[Layer::single(clip, 0.4), Layer::bend(0.4)]);
    assert!(raised[1] > hand[1], "{hand:?} {raised:?}");
}
