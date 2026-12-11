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
//!
//! Both are timed as the clients play the clip (#1692): its wind-up fitted to the zone's contact
//! tick ([`Fit`], #900) and its follow-through at authored speed, so each 1/120 s of a slash is
//! the blade drawn then, at any fitted rate. A jumping strike plays at authored speed. And each
//! family's height band (`sim-combat`'s `family_band`) is its slashes' span at every pitch the aim
//! allows, thickness included: derived, not tuned.
//!
//! And it writes each directed strike's slash (#1802, `sim-combat`'s `directed_trace`): the clip
//! the strike table names for the cell with the sword in hand, timed as a timed swing plays it in
//! the arena's timing. The zone traces directed strikes by it, the trail draws it, and the strike
//! table's test checks its cut against the row's declared direction.
use super::*;
use mmorpg_core::{StrikeVariant, WeaponFamily, WeaponLook};
use mmorpg_presentation::units::imported::{Fit, GreatWeapon, melee_clips};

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
/// The trace's active frames, in 1/120 s steps either side of the contact (#1315): the frames
/// `sim-combat` times its slash by (#1603).
#[allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation)]
const TRACE_STEPS: [i32; 2] = [
    mmorpg_core::trace::CONTACT_FRAME as i32,
    mmorpg_core::trace::FOLLOW_THROUGH_FRAMES as i32,
];
/// The traces' generated table.
const TRACES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/melee/traces.rs"
);
/// The directed strikes' generated table (#1802).
const DIRECTED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/melee/directed.rs"
);
/// The weapon looks' generated table (#1378).
const LOOKS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../mmorpg-core/src/weapon_look/looks.rs"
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
        // The Ranger's bash strikes with the longbow, in hand while its weapon is drawn
        // (#1378).
        WeaponFamily::Bow => Some(Loadout::BowAndQuiver),
        WeaponFamily::Unarmed => None,
    }
}

/// The loadout a weapon look is drawn with (#1378).
fn look_loadout(look: WeaponLook) -> Loadout {
    match look {
        WeaponLook::Maul => Loadout::Maul,
        WeaponLook::GreatHammer => Loadout::GreatHammer,
        WeaponLook::GreatAxe => Loadout::GreatAxe,
        WeaponLook::GarricksCleaver => Loadout::GarricksCleaver,
        WeaponLook::HollowpineHunter => Loadout::HollowpineSpear,
    }
}

/// The clip both clients play for `family`'s `variant` drawn with `loadout`: a great weapon's own
/// running strike (#1073), else the family's.
fn strike_clip(
    character: &Model,
    family: WeaponFamily,
    variant: StrikeVariant,
    loadout: Option<Loadout>,
) -> &'static str {
    loadout
        .and_then(Loadout::great_weapon)
        .filter(|_| variant == StrikeVariant::Running)
        .map(GreatWeapon::run_strike)
        .filter(|clip| character.clips.contains_key(clip))
        .or_else(|| {
            melee_clips(family, variant)
                .into_iter()
                .find(|&clip| character.clips.contains_key(clip))
        })
        .unwrap_or_else(|| panic!("no clip for {family:?} {variant:?}"))
}

/// The recorded contact of every clip that has one: its striking joint and seconds in.
pub(super) fn contacts() -> BTreeMap<String, (String, f32)> {
    let clips: serde_json::Value =
        serde_json::from_slice(ranger_file(ranger_bundle::MOTIONS)).expect("clips JSON");
    clips["clips"]
        .as_array()
        .expect("a clip list")
        .iter()
        .filter_map(|clip| {
            let contact = &clip["contact"];
            let joint = contact["joint"].as_str()?.to_owned();
            // The frame both clients fit to the zone's contact (#900, `traversal::Motions`): the
            // authored strike contact, else the measured one (#1378).
            let seconds = clip["strike"]["contactSeconds"]
                .as_f64()
                .or_else(|| contact["seconds"].as_f64())? as f32;
            Some((clip["name"].as_str()?.to_owned(), (joint, seconds)))
        })
        .collect()
}

/// The clip time both clients draw `offset` seconds from the zone's contact of `family`'s
/// `variant`, its clip's contact frame `contact` seconds in (#1692): the wind-up fitted to the
/// contact tick as the presenter fits it, authored speed after it and through a jumping strike,
/// which holds its touchdown instead.
fn played(family: WeaponFamily, variant: StrikeVariant, contact: f32) -> impl Fn(f32) -> f32 {
    let zone = f32::from(
        mmorpg_core::FamilyMelee::of(family)
            .strike(variant)
            .contact_ticks,
    ) / f32::from(mmorpg_core::TICK_HZ);
    let fit = (variant != StrikeVariant::Jumping).then(|| Fit::new(contact, zone));
    move |offset| fit.map_or(contact + offset, |fit| fit.at(zone + offset))
}

/// `family`'s `variant`: the clip measured and its sweep's tip, half arc, low and high.
fn measure(
    family: WeaponFamily,
    variant: StrikeVariant,
    loadout: Option<Loadout>,
    contacts: &BTreeMap<String, (String, f32)>,
) -> (&'static str, [i32; 4], Trace) {
    let character = &asset(Kind::Ranger).model;
    let clip = strike_clip(character, family, variant, loadout);
    let (striker, contact) = contacts
        .get(clip)
        .cloned()
        .unwrap_or_else(|| panic!("{clip} records no contact"));
    let played = played(family, variant, contact);
    measure_clip(clip, family, loadout, (&striker, contact), played)
}

/// The directed strike toward `cell` (#1802): the clip the strike table names for it, the sword
/// in hand, timed as both clients play a timed swing in the arena's timing: its contact frame
/// (the stand-in's row contact, which records only its hand's fastest frame) fitted to the
/// swing's contact tick, authored speed after it.
fn measure_directed(
    cell: mmorpg_core::StrikeCell,
    contacts: &BTreeMap<String, (String, f32)>,
) -> (&'static str, [i32; 4], Trace) {
    let character = &asset(Kind::Ranger).model;
    let row = mmorpg_core::sword_strike(mmorpg_core::StrikeId::Directed(cell));
    let clip = row
        .clips
        .into_iter()
        .find(|clip| character.clips.contains_key(clip))
        .unwrap_or_else(|| panic!("no clip for {cell:?}"));
    let (striker, recorded) = contacts
        .get(clip)
        .cloned()
        .unwrap_or_else(|| panic!("{clip} records no contact"));
    let contact = row
        .stand_in_contact_seconds
        .filter(|_| clip == row.clips[1])
        .unwrap_or(recorded);
    let timing = mmorpg_core::TimedCombat::ARENA.swing;
    let zone = f32::from(mmorpg_core::swing_contact_ticks(
        mmorpg_core::ticks_from_ms(timing.startup_ms),
        mmorpg_core::ticks_from_ms(timing.active_ms),
    )) / f32::from(mmorpg_core::TICK_HZ);
    let fit = Fit::new(contact, zone);
    measure_clip(
        clip,
        WeaponFamily::Sword,
        loadout(WeaponFamily::Sword),
        (&striker, contact),
        move |offset| fit.at(zone + offset),
    )
}

/// `clip` measured as `family`'s strike with `loadout`, struck by the joint `striker` whose
/// contact frame is `contact` seconds in, each offset from the contact played at `played`.
fn measure_clip(
    clip: &'static str,
    family: WeaponFamily,
    loadout: Option<Loadout>,
    (striker, contact): (&str, f32),
    played: impl Fn(f32) -> f32,
) -> (&'static str, [i32; 4], Trace) {
    let character = &asset(Kind::Ranger).model;
    let duration = character.clips[clip].duration;
    // What strikes, as a joint's frame and two ends along it: the weapon the contact's hand
    // holds, else that hand's fist, else the joint itself (a shoulder charge). The longbow rides
    // its hand socket while drawn.
    let descriptor: serde_json::Value =
        serde_json::from_slice(ranger_file(ranger_bundle::SOCKETS)).expect("sockets");
    let item = loadout.and_then(|loadout| {
        let items = &Equipment::loadout(loadout).items;
        if loadout == Loadout::BowAndQuiver {
            let (joint, socket) = socket(&descriptor, BOW_HAND_SOCKET);
            return (joint == striker).then(|| (&items[0].0, joint, socket));
        }
        items
            .iter()
            .find(|(_, joint, _)| *joint == striker)
            .map(|(item, joint, socket)| (item, *joint, *socket))
    });
    let (joint, frame, ends): (&str, M4, [f32; 2]) = match (item, striker) {
        (Some((item, joint, socket)), _) => (
            joint,
            socket.elements,
            [item.floor, item.floor + item.height],
        ),
        (None, "hand_r" | "hand_l") => {
            let (joint, socket) = socket(&descriptor, &format!("{striker}.weapon"));
            (joint, socket.elements, [0., FIST])
        }
        (None, _) => (striker, IDENTITY, [0., 0.]),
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
        let time = played(f32::from(step) / 120. - BEFORE).clamp(0., duration);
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

/// One measured strike's trace as a `StrikeTrace::new(…)` expression, indented by `pad`.
fn trace_source(trace: &Trace, pad: &str) -> String {
    let segments = trace
        .segments
        .iter()
        .map(|[gx, gy, gz, fx, fy, fz]| format!("[{gx}, {gy}, {gz}, {fx}, {fy}, {fz}]"))
        .collect::<Vec<_>>()
        .join(", ");
    let radius = trace.radius;
    let ([pivot_y, pivot_z], [focus_y, focus_z]) = (trace.pivot, trace.focus);
    format!(
        "StrikeTrace::new(\n{pad}    [{pivot_y}, {pivot_z}],\n{pad}    [{focus_y}, {focus_z}],\n{pad}    {radius},\n{pad}    &[{segments}],\n{pad})"
    )
}

/// The heights above the feet `trace`'s slash covers at every pitch the aim allows, its
/// thickness included (#1692): `sim-combat`'s bound of all its frames.
fn slash_heights(trace: &Trace) -> [i32; 2] {
    use mmorpg_core::trace::{SLASH_FRAMES, StrikeTrace, TraceScale, pitch_range, slash_bound};
    let narrow = |value: i32| i16::try_from(value).expect("a slash fits in i16 units");
    let segments: &'static [[i16; 6]] = Box::leak(
        trace
            .segments
            .iter()
            .map(|segment| segment.map(narrow))
            .collect::<Box<[_]>>(),
    );
    let trace = StrikeTrace::new(
        trace.pivot.map(narrow),
        trace.focus.map(narrow),
        narrow(trace.radius),
        segments,
    );
    slash_bound(&trace, 0..SLASH_FRAMES, pitch_range(None), TraceScale::ONE)
        .expect("a slash has frames")
        .y
}

/// The generated tables: `sim-combat`'s sweeps, bands and traces of every family's reference
/// weapon, and `mmorpg-core`'s of every weapon look (#1378).
fn tables() -> (String, String, String, String) {
    let contacts = contacts();
    let mut cells = String::new();
    for cell in mmorpg_core::StrikeCell::ALL {
        let (clip, _, trace) = measure_directed(cell, &contacts);
        let trace = trace_source(&trace, "        ");
        // The highest height and the right side close the match: a cell never holds more.
        let wild = |code: u8| {
            if code == 2 {
                "_".to_owned()
            } else {
                code.to_string()
            }
        };
        let (height, side) = (wild(cell.height), wild(cell.side));
        cells += &format!("        // {clip}\n        ({height}, {side}) => {trace},\n");
    }
    let directed = format!(
        "//! Each directed strike's slash (#1802): the sword's segment each 1/120 s over its active frames
//! around its contact, measured from the clip the strike table names for the cell, timed as a timed
//! swing plays it. Generated: `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client blade_sweeps`
//! measures the clips again; do not edit by hand.

use super::strike_table::Cell;
use crate::trace::StrikeTrace;

/// The trace of the directed strike toward `cell`.
#[must_use]
#[rustfmt::skip]
pub const fn directed_trace(cell: Cell) -> StrikeTrace {{
    match (cell.height, cell.side) {{
{cells}    }}
}}
"
    );
    let mut arms = String::new();
    let mut bands = String::new();
    let mut traces = String::new();
    for family in WeaponFamily::ALL {
        let mut band = [i32::MAX, i32::MIN];
        for variant in StrikeVariant::ALL {
            let (clip, [tip, arc, low, high], trace) =
                measure(family, variant, loadout(family), &contacts);
            arms += &format!(
                "        // {clip}\n        ({family:?}, {variant:?}) => BladeSweep::new({tip}, {arc}, {low}, {high}),\n"
            );
            let [bottom, top] = slash_heights(&trace);
            band = [band[0].min(bottom), band[1].max(top)];
            let trace = trace_source(&trace, "        ");
            traces +=
                &format!("        // {clip}\n        ({family:?}, {variant:?}) => {trace},\n");
        }
        let [bottom, top] = band;
        bands += &format!("        {family:?} => [{bottom}, {top}],\n");
    }
    let mut looks = String::new();
    for look in WeaponLook::ALL {
        for variant in StrikeVariant::ALL {
            let (clip, [tip, arc, low, high], trace) =
                measure(look.family(), variant, Some(look_loadout(look)), &contacts);
            let trace = trace_source(&trace, "            ");
            looks += &format!(
                "        // {clip}\n        ({look:?}, {variant:?}) => (\n            BladeSweep::new({tip}, {arc}, {low}, {high}),\n            {trace},\n        ),\n"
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
//! family's weapon as the clients play it, and each family's height band (#1692). Generated:
//! `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client blade_sweeps` measures the clips again;
//! do not edit by hand.

use super::{{BladeSweep, StrikeVariant, WeaponFamily}};

/// The sweep of `family`'s `variant`.
#[must_use]
pub const fn blade_sweep(family: WeaponFamily, variant: StrikeVariant) -> BladeSweep {{
    use StrikeVariant::{{Finisher, First, Jumping, Running, Second}};
    use WeaponFamily::{{Bow, Dagger, Mace, Spear, Staff, Sword, TwoHanded, Unarmed}};
    match (family, variant) {{
{arms}    }}
}}

/// The inclusive height band above the striker's feet `family`'s strikes cover, in units
/// (#1692): every frame of its slashes at every pitch the aim allows, thickness included
/// ([`crate::trace::slash_bound`]).
#[must_use]
pub const fn family_band(family: WeaponFamily) -> [i32; 2] {{
    use WeaponFamily::{{Bow, Dagger, Mace, Spear, Staff, Sword, TwoHanded, Unarmed}};
    match family {{
{bands}    }}
}}
"
    );
    let looks = format!(
        "//! Each weapon look's strikes (#1378): the blade sweep and slash of the clip both clients play
//! with that look's own model in hand. Generated: `MMORPG_UPDATE_FIXTURES=1 cargo test -p
//! mmorpg-client blade_sweeps` measures the clips again; do not edit by hand.

use super::WeaponLook;
use crate::StrikeVariant;
use sim_combat::melee::BladeSweep;
use sim_combat::trace::StrikeTrace;

/// The sweep and slash of `look`'s `variant`.
#[must_use]
#[rustfmt::skip]
pub const fn look_strike(look: WeaponLook, variant: StrikeVariant) -> (BladeSweep, StrikeTrace) {{
    use StrikeVariant::{{Finisher, First, Jumping, Running, Second}};
    use WeaponLook::{{GarricksCleaver, GreatAxe, GreatHammer, HollowpineHunter, Maul}};
    match (look, variant) {{
{looks}    }}
}}
"
    );
    (sweeps, traces, looks, directed)
}

#[test]
fn blade_sweeps_follow_the_strike_clips() {
    let (sweeps, traces, looks, directed) = tables();
    let tables = [
        (TABLE, sweeps),
        (TRACES, traces),
        (LOOKS, looks),
        (DIRECTED, directed),
    ];
    if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
        for (path, generated) in tables {
            std::fs::write(path, generated).expect("the generated table is writable");
        }
        return;
    }
    for (path, generated) in tables {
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

/// Every strike is drawn where it hits (#1378): each class striking with each family it may
/// wield, and each named and great weapon, posed as both clients draw it (the loadout the
/// shared presenter carries, the clip it plays, upper body over the idle legs where it plays
/// only that), holds its weapon at the clip's contact frame within 5 cm of the zone's slash
/// segment at the contact tick, its look's own where it has one.
#[test]
fn every_strike_is_drawn_where_it_hits() {
    use mmorpg_core::{GreatWeapon as CoreGreat, NamedWeapon, PlayerClass};
    use mmorpg_presentation::units::imported::Region;
    let character = &asset(Kind::Ranger).model;
    let contacts = contacts();
    let descriptor: serde_json::Value =
        serde_json::from_slice(ranger_file(ranger_bundle::SOCKETS)).expect("sockets");
    let scale = HEIGHT / character.height;
    let placed = |m: &M4| {
        [
            (m[12] - character.centre[0]) * scale,
            (m[13] - character.floor) * scale,
            (m[14] - character.centre[1]) * scale,
        ]
    };
    let distance = |p: [f32; 3], q: [f32; 3]| {
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    };
    let idle = Kind::Ranger.clips().idle;
    // Bare hands hold no weapon to draw (#1884).
    let mut looks: Vec<(WeaponFamily, Option<NamedWeapon>, Option<CoreGreat>)> = WeaponFamily::ALL
        .into_iter()
        .filter(|&family| family != WeaponFamily::Unarmed && family != WeaponFamily::TwoHanded)
        .map(|family| (family, None, None))
        .collect();
    looks.extend(
        CoreGreat::VARIANTS
            .iter()
            .map(|&great| (WeaponFamily::TwoHanded, None, Some(great))),
    );
    looks.push((
        WeaponFamily::Sword,
        Some(NamedWeapon::GarricksCleaver),
        None,
    ));
    looks.push((
        WeaponFamily::Spear,
        Some(NamedWeapon::HollowpineHunter),
        None,
    ));
    let mut misses = Vec::new();
    for &class in PlayerClass::VARIANTS {
        for &(family, named, great) in &looks {
            if !family.wielded_by(Some(class)) {
                continue;
            }
            let loadout = Loadout::of_class(class)
                .holding(Some(family), named, great, true)
                .expect("a weapon in hand");
            for variant in StrikeVariant::ALL {
                let clip = strike_clip(character, family, variant, Some(loadout));
                let standing = !matches!(variant, StrikeVariant::Running | StrikeVariant::Jumping);
                let (_, region) = Kind::Ranger
                    .melee_strike(family, variant, |clip| character.clips.contains_key(clip))
                    .expect("authored strikes");
                let upper = standing && region == Region::Upper;
                let (striker, contact) = contacts[clip].clone();
                let items = &Equipment::loadout(loadout).items;
                // The longbow is in hand while a bow-only loadout's weapon is drawn.
                let item = if loadout == Loadout::BowAndQuiver {
                    let (joint, socket) = socket(&descriptor, BOW_HAND_SOCKET);
                    (joint == striker).then(|| (&items[0].0, joint, socket))
                } else {
                    items
                        .iter()
                        .find(|(_, joint, _)| *joint == striker)
                        .map(|(item, joint, socket)| (item, *joint, *socket))
                };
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
                let time = contact.clamp(0., character.clips[clip].duration);
                let pose = if upper {
                    vec![
                        Layer {
                            clip: idle,
                            time: 0.,
                            weight: 1.,
                            mask: Mask::Lower,
                        },
                        Layer {
                            clip,
                            time,
                            weight: 1.,
                            mask: Mask::Upper,
                        },
                    ]
                } else {
                    vec![Layer::single(clip, time)]
                };
                let held = mul(
                    &character
                        .joint(joint, &pose)
                        .expect("the striking joint")
                        .elements,
                    &frame,
                );
                let [a, b] =
                    ends.map(|y| placed(&mul(&held, &trs([0., y, 0.], [0., 0., 0., 1.], [1.; 3]))));
                let (_, trace) =
                    mmorpg_core::strike_geometry(family, variant, WeaponLook::of(named, great));
                let [gx, gy, gz, fx, fy, fz] = trace.segments[TRACE_STEPS[0] as usize];
                let metres = |x: i16, y: i16, z: i16| [x, y, z].map(|v| f32::from(v) / 100.);
                let (grip, far) = (metres(gx, gy, gz), metres(fx, fy, fz));
                // The segment's worse end, the drawn ends paired either way.
                let gap = distance(a, grip)
                    .max(distance(b, far))
                    .min(distance(a, far).max(distance(b, grip)));
                if gap > 0.05 {
                    misses.push(format!(
                        "{class:?} {family:?} {named:?} {great:?} {variant:?} ({clip}, {loadout:?}): {:.0} cm",
                        gap * 100.
                    ));
                }
            }
        }
    }
    assert!(
        misses.is_empty(),
        "drawn away from the zone's slash:\n{}",
        misses.join("\n")
    );
}

/// Every strike's contact frame lands on the zone's contact tick (#1378, #900): its clip's
/// recorded contact is reached from the clip's start at a fitted rate within `FIT_RATES` over
/// the family row's wind-up, so the presenter never holds early nor skips its wind-up. A
/// jumping strike lands on touchdown instead.
#[test]
fn every_strike_clip_contacts_on_the_zones_tick() {
    use mmorpg_presentation::units::imported::FIT_RATES;
    let character = &asset(Kind::Ranger).model;
    let contacts = contacts();
    let mut loadouts: Vec<Option<Loadout>> = WeaponFamily::ALL.map(loadout).to_vec();
    loadouts.extend(WeaponLook::ALL.map(|look| Some(look_loadout(look))));
    for family in WeaponFamily::ALL {
        for variant in StrikeVariant::ALL {
            if variant == StrikeVariant::Jumping {
                continue;
            }
            let zone = f32::from(
                mmorpg_core::FamilyMelee::of(family)
                    .strike(variant)
                    .contact_ticks,
            ) / f32::from(mmorpg_core::TICK_HZ);
            for &loadout in &loadouts {
                if loadout.is_some_and(|loadout| loadout.family() != Some(family)) {
                    continue;
                }
                let clip = strike_clip(character, family, variant, loadout);
                let rate = contacts[clip].1 / zone;
                assert!(
                    (FIT_RATES[0]..=FIT_RATES[1]).contains(&rate),
                    "{family:?} {variant:?} {clip}: {rate:.2}"
                );
            }
        }
    }
}
