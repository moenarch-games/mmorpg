//! The body description generator (#1692): writes `sim-combat`'s `hurt/body/description.rs` (the
//! measured description and the manifest's values) and `hurt/body/agreement.rs` (how far the
//! zone's shapes are from the drawn body) from one run of the audit ([`super`]).
//!
//! The audit takes minutes, so the generator is `--ignored`:
//! `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client --lib body_description -- --ignored`.
//! [`body_description_is_current`] runs with the other tests and fails while the models, the
//! zone's generated tables, the manifest or the templates' heights differ from the ones the
//! committed description was measured from.
use super::*;
use mmorpg_core::hurt::body::StrikingPart;

const DESCRIPTION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/hurt/body/description.rs"
);
const AGREEMENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/hurt/body/agreement.rs"
);
/// The zone's generated tables the description depends on, and the manifest.
const SOURCES: [&str; 4] = [
    TABLE,
    TRACKS,
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../sim-combat/src/melee/traces.rs"
    ),
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/presentation/skinned/hurt_volumes/manifest.rs"
    ),
];

/// Every beast template: its plan, name and box height (cm).
fn templates() -> Vec<(BodyPlan, String, i32)> {
    let content = mmorpg_greyhaven::greyhaven_vale::content();
    content
        .creature_templates()
        .iter()
        .filter(|template| template.prop().is_none())
        .filter_map(|template| {
            let kind = Kind::of_family(template.family)?;
            Some((
                kind.body_plan(),
                template.name.clone(),
                2 * template.half_extents[1],
            ))
        })
        .collect()
}

/// The fingerprint of what the description is measured from: every model and the humanoid's
/// clips and sockets, the zone's hurt and trace tables, the manifest, the templates' heights and
/// the collision boxes.
fn inputs() -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut add = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    for &kind in Kind::VARIANTS {
        add(&source(kind, 0));
    }
    for family in ranger_bundle::CLIP_FAMILIES {
        add(ranger_file(family.1));
    }
    add(ranger_file(ranger_bundle::SOCKETS));
    for path in SOURCES {
        // Line endings aside, so a checkout's conversion does not move it.
        let text = std::fs::read_to_string(path)
            .expect("a generated table")
            .replace('\r', "");
        add(text.as_bytes());
    }
    add(format!("{:?}", templates()).as_bytes());
    // The collision boxes the agreement measures (#1692 slice 6): every template's, the wolf
    // form's trim and the companion's box.
    let content = mmorpg_greyhaven::greyhaven_vale::content();
    let boxes: Vec<[i32; 3]> = content
        .creature_templates()
        .iter()
        .filter(|template| template.prop().is_none())
        .map(|template| template.half_extents)
        .collect();
    let wolves = (
        mmorpg_core::WOLF_FORM_TRIM,
        mmorpg_core::COMPANION_HALF_EXTENTS_UNITS,
    );
    add(format!("{boxes:?} {wolves:?}").as_bytes());
    hash.finalize()[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `kind`'s `heavy` or quick attack: its striking part, the zone's contact tick and the part's
/// end reaching furthest ahead each tick from the attack's first through its clips (thousandths
/// of the body's height, its frame).
fn measured_path(kind: Kind, heavy: bool) -> Option<(StrikingPart, u16, Vec<[i32; 3]>)> {
    let plan = kind.body_plan();
    let striking = super::super::manifest::striking_part(plan, heavy)?;
    let (family, bites) = (family(kind)?, kind.clips().bites?);
    let attack = if heavy {
        CreatureAttack::Heavy
    } else {
        CreatureAttack::Quick
    };
    let contact = mmorpg_core::contact_ticks(family, attack)?;
    let character = &asset(kind).model;
    let mut timeline = vec![bites.attacks[usize::from(attack.code())]];
    if let Some((next, _)) = bites.follow {
        timeline.push(next);
    }
    // A monster's path is the tip its kit records the strike at (#1724), where its blow is
    // ([`recorded_strike`]), carried by its striking joint through the clips; that joint has to
    // be the declared part's, or its held weapon's.
    let struck = super::super::frame(kind, character, HurtPose::Attack { heavy })
        .map(|(clip, _)| clip)
        .filter(|&clip| strike_joint(kind, clip).is_some());
    let joint = struck.and_then(|clip| strike_joint(kind, clip));
    if let Some(joint) = &joint {
        let declared = if striking == StrikingPart::Weapon {
            super::super::manifest::HELD.contains(&joint.as_str())
        } else {
            groups(kind)
                .iter()
                .any(|(part, joints)| *part == striking.part() && joints.contains(&joint.as_str()))
        };
        assert!(
            declared,
            "{kind:?}'s {attack:?} attack strikes with its {joint}, not its declared {striking:?}"
        );
    }
    let total: f32 = timeline
        .iter()
        .map(|clip| character.clips[*clip].duration)
        .sum();
    let ticks = (total * 60.).round() as u64;
    let path = (0..=ticks)
        .map(|tick| {
            let (clip, time) = at_time(character, &timeline, tick as f32 / 60.);
            if let Some(struck) = struck {
                return strike_tip_at(kind, character, struck, clip, time)
                    .expect("a recorded strike")
                    .map(|axis| axis.round() as i32);
            }
            // The fitted whole-leg volumes the blow is measured from (#1692), not the
            // joint-chain skeleton's (#1718): the path and the blow agree on the part.
            super::super::fitted_to(
                kind,
                &posed(kind, character, clip, time),
                clip,
                super::super::manifest::whole_legs(kind),
            )
            .iter()
            .filter(|volume| volume.part == striking.part())
            .flat_map(|volume| volume.ends.map(|end| (end, volume.radius)))
            .max_by_key(|&(end, radius)| end[2] + radius)
            .map(|(end, _)| end)
            .unwrap_or_else(|| panic!("{kind:?} has no {:?} volume", striking.part()))
        })
        .collect();
    Some((striking, contact, path))
}

fn cm(value: f32) -> i32 {
    value.round() as i32
}

/// A value and its frame as a `Worst`.
fn worst_source(worst: &Worst, key: &str) -> String {
    let (value, at) = worst.get(key).cloned().unwrap_or_default();
    format!("Worst {{ value: {}, at: {at:?} }}", cm(value))
}

/// The plan's bound reach less the furthest any living frame of `audited` reaches (cm).
fn bound_margin(audited: &Audited) -> Option<i32> {
    let bound = hurt::plan_bound(audited.plan);
    let reach = audited
        .clips
        .iter()
        .filter(|(clip, _)| clip != "death")
        .filter_map(|(_, worst)| worst.get("mesh.reach").map(|(v, _)| *v))
        .fold(f32::NAN, f32::max);
    (bound.reach > 0 && reach.is_finite())
        .then(|| cm(bound.reach as f32 * audited.sizes[1] / 1_000. - reach))
}

fn body_source(audited: &Audited) -> String {
    let mut fits = String::new();
    for (clip, worst) in &audited.clips {
        let Some((outside, at, part)) = worst.empty.clone().filter(|_| worst.hurt_frames > 0)
        else {
            continue;
        };
        let _ = write!(
            fits,
            "\n        ClipFit {{ clip: {clip:?}, p95: {}, max: {}, outside: Worst {{ value: {}, at: {at:?} }}, part: BodyPart::{part:?} }},",
            worst_source(worst, "body.p95"),
            worst_source(worst, "body.max"),
            cm(outside),
        );
    }
    let idle = audited
        .clips
        .iter()
        .find(|(clip, _)| clip == "idle")
        .and_then(|(_, worst)| worst.first)
        .expect("an idle clip");
    let [drawn, hurt, boxed] = audited.sizes.map(cm);
    let c = audited.collider;
    format!(
        "    BodyAgreement {{\n        body: {:?},\n        plan: BodyPlan::{:?},\n        height_of: {:?},\n        drawn_cm: {drawn},\n        hurt_cm: {hurt},\n        box_cm: {boxed},\n        capsule: [{}, {}],\n        idle: [{}, {}, {}],\n        bound_margin_cm: {:?},\n        fits: &[{fits}\n        ],\n    }},\n",
        audited.body,
        audited.plan,
        audited.height_of,
        cm(c.r),
        cm(c.top),
        cm(idle[0]),
        cm(idle[1]),
        cm(idle[2]),
        bound_margin(audited),
    )
}

fn agreement(all: &All, inputs: &str) -> String {
    let templates = templates()
        .iter()
        .map(|(plan, name, cm)| format!("    (BodyPlan::{plan:?}, {name:?}, {cm}),\n"))
        .collect::<String>();
    let bodies = all.bodies.iter().map(body_source).collect::<String>();
    let mut strikes = String::new();
    for row in &all.strikes {
        let gaps = row
            .gaps
            .iter()
            .map(|gap| gap.map_or_else(|| "None".into(), |gap| format!("Some({})", cm(gap))))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            strikes,
            "    StrikeAgreement {{ family: WeaponFamily::{:?}, variant: StrikeVariant::{:?}, clip: {:?}, gaps: [{gaps}] }},",
            row.family, row.variant, row.clip
        );
    }
    format!(
        "//! How far the zone's shapes are from the body both clients draw (#1692), per body and clip:
//! the measured agreement the checks hold to their thresholds. Generated with the body
//! description: `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client --lib body_description --
//! --ignored`; do not edit by hand.

use super::super::{{BodyPart, BodyPlan}};
use super::{{BodyAgreement, ClipFit, StrikeAgreement, Worst}};
use crate::melee::{{StrikeVariant, WeaponFamily}};

/// The fingerprint of the models, clips, tables, manifest and heights this was measured from.
pub const INPUTS: &str = {inputs:?};

/// Every beast template: its plan, name and box height (cm).
#[rustfmt::skip]
pub const TEMPLATES: &[(BodyPlan, &str, u16)] = &[
{templates}];

/// Every body audited.
#[rustfmt::skip]
pub const BODIES: &[BodyAgreement] = &[
{bodies}];

/// Every basic strike the clients draw a weapon for.
#[rustfmt::skip]
pub const STRIKES: &[StrikeAgreement] = &[
{strikes}];
"
    )
}

fn point(p: [i32; 3]) -> String {
    format!("[{}, {}, {}]", p[0], p[1], p[2])
}

/// Thousandths of the player's height of a point in centimetres.
fn thousandths(p: [f32; 3]) -> [i32; 3] {
    p.map(|v| (v * 1_000. / PLAYER_CM).round() as i32)
}

fn description(all: &All) -> String {
    let heights = super::super::manifest::HEIGHTS
        .iter()
        .map(|(plan, body, cm)| {
            format!("    BodyHeight {{ plan: BodyPlan::{plan:?}, body: {body:?}, cm: {cm} }},\n")
        })
        .collect::<String>();
    let mut shapes = String::new();
    let mut parts = String::new();
    for &plan in BodyPlan::VARIANTS {
        let shape = super::super::manifest::collision_shape(plan);
        let _ = writeln!(
            shapes,
            "        BodyPlan::{plan:?} => CollisionShape::{shape:?},"
        );
        for heavy in [false, true] {
            if let Some(part) = super::super::manifest::striking_part(plan, heavy) {
                let _ = writeln!(
                    parts,
                    "        (BodyPlan::{plan:?}, {heavy}) => StrikingPart::{part:?},"
                );
            }
        }
    }
    // Each body with a joint-chain skeleton (#1718): the humanoid's and the four-legged beasts'.
    let mut skeleton = String::new();
    for &kind in Kind::VARIANTS {
        let Some(segments) = super::super::manifest::skeleton(kind) else {
            continue;
        };
        let joints = super::super::skeleton_joints(kind);
        let index = |joint| {
            joints
                .iter()
                .position(|&of| of == joint)
                .expect("a skeleton joint")
        };
        let names = joints
            .iter()
            .map(|joint| format!("{:?}", joint.name()))
            .collect::<Vec<_>>()
            .join(", ");
        let limits = super::super::joint_limits_source(kind);
        let segments = segments
            .iter()
            .map(|segment| format!("[{}, {}]", index(segment.ends[0]), index(segment.ends[1])))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            skeleton,
            "        BodyPlan::{:?} => Skeleton {{ joints: &[{names}], segments: &[{segments}], limits: &[{limits}] }},",
            kind.body_plan()
        );
    }
    let mut footprints = String::new();
    for &plan in BodyPlan::VARIANTS {
        let Some(audited) = all.bodies.iter().find(|audited| audited.plan == plan) else {
            continue;
        };
        let idle = audited
            .clips
            .iter()
            .find(|(clip, _)| clip == "idle")
            .and_then(|(_, worst)| worst.first)
            .expect("an idle clip");
        let k = 1_000. / audited.sizes[0];
        let _ = writeln!(
            footprints,
            "        BodyPlan::{plan:?} => Footprint {{ width: {}, length: {}, height: {} }},",
            cm(2. * idle[1] * k),
            cm(2. * idle[2] * k),
            cm(idle[0] * k),
        );
    }
    let mut paths = String::new();
    for kind in BEASTS {
        for heavy in [false, true] {
            let Some((part, contact, path)) = measured_path(kind, heavy) else {
                continue;
            };
            let ends = path.into_iter().map(point).collect::<Vec<_>>().join(", ");
            let _ = writeln!(
                paths,
                "        (BodyPlan::{:?}, {heavy}) => {{ const E: &[[i16; 3]] = &[{ends}]; StrikePath {{ part: StrikingPart::{part:?}, contact: {contact}, ends: E }} }},",
                kind.body_plan()
            );
        }
    }
    let mut blades = String::new();
    for row in &all.strikes {
        let Some(blade) = &row.blade else {
            continue;
        };
        let frames = blade
            .iter()
            .map(|[grip, far]| {
                format!(
                    "[{}, {}]",
                    point(thousandths(*grip)),
                    point(thousandths(*far))
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            blades,
            "        (WeaponFamily::{:?}, StrikeVariant::{:?}) => {{ const F: &[[[i16; 3]; 2]] = &[{frames}]; BladeTrack {{ contact: {}, frames: F }} }},",
            row.family, row.variant, row.contact
        );
    }
    format!(
        "//! Each body plan's description (#1692), measured from the model and clips both clients draw
//! for it, with its authored manifest's values (`mmorpg-client`'s `hurt_volumes/manifest.rs`).
//! Generated: `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client --lib body_description --
//! --ignored` measures the models again; do not edit by hand.

use super::super::BodyPlan;
use super::{{
    BladeTrack, BodyHeight, CollisionShape, Footprint, JointKind, JointLimit, Skeleton, StrikePath,
    StrikingPart,
}};
use crate::melee::{{StrikeVariant, WeaponFamily}};

/// Each body's one height (manifest).
#[rustfmt::skip]
pub const HEIGHTS: &[BodyHeight] = &[
{heights}];

/// How `plan`'s bodies collide (manifest).
#[must_use]
#[rustfmt::skip]
pub const fn collision_shape(plan: BodyPlan) -> CollisionShape {{
    match plan {{
{shapes}    }}
}}

/// What `plan`'s quick or `heavy` attack strikes with (manifest).
#[must_use]
#[rustfmt::skip]
pub const fn striking_part(plan: BodyPlan, heavy: bool) -> Option<StrikingPart> {{
    Some(match (plan, heavy) {{
{parts}        _ => return None,
    }})
}}

/// `plan`'s joint-chain skeleton (manifest, #1718), if its volumes are one.
#[must_use]
#[rustfmt::skip]
pub const fn skeleton(plan: BodyPlan) -> Option<Skeleton> {{
    Some(match plan {{
{skeleton}        _ => return None,
    }})
}}

/// `plan`'s idle footprint, if its model is measured.
#[must_use]
#[rustfmt::skip]
pub const fn footprint(plan: BodyPlan) -> Option<Footprint> {{
    Some(match plan {{
{footprints}        _ => return None,
    }})
}}

/// Where `plan`'s quick or `heavy` attack's striking part is each tick through its clips.
#[must_use]
#[rustfmt::skip]
pub const fn strike_path(plan: BodyPlan, heavy: bool) -> Option<StrikePath> {{
    Some(match (plan, heavy) {{
{paths}        _ => return None,
    }})
}}

/// The drawn weapon each tick the clients play `family`'s `variant` strike, if it holds one.
#[must_use]
#[rustfmt::skip]
pub const fn blade_track(family: WeaponFamily, variant: StrikeVariant) -> Option<BladeTrack> {{
    Some(match (family, variant) {{
{blades}        _ => return None,
    }})
}}
"
    )
}

#[test]
#[ignore = "measures every body (minutes): MMORPG_UPDATE_FIXTURES=1 regenerates (#1692)"]
fn body_description_follows_the_models() {
    mmorpg_greyhaven::install();
    let all = audit_all(None);
    let inputs = inputs();
    let generated = [
        (DESCRIPTION, description(&all)),
        (AGREEMENT, agreement(&all, &inputs)),
    ];
    for (path, text) in generated {
        if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
            std::fs::write(path, text).expect("the generated description is writable");
            continue;
        }
        let committed = std::fs::read_to_string(path).expect("the generated description");
        assert_eq!(
            committed, text,
            "the models, clips or tables moved: MMORPG_UPDATE_FIXTURES=1 re-measures {path}"
        );
    }
}

#[test]
fn body_description_is_current() {
    assert_eq!(
        mmorpg_core::hurt::body::INPUTS,
        inputs(),
        "the models, the zone's hurt or trace tables, the body manifest or the templates' heights or \
         collision boxes moved since the body description was measured (#1692): \
         MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client --lib body_description -- --ignored"
    );
}
