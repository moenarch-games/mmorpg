//! The geometry-harmony checks (#1692): the generated body description and agreement held to the
//! thresholds the owner approved. Each failure names its body, clip and frame. Failures known
//! today are listed in [`KNOWN`]; that list only shrinks, so a fixed one has to leave it.
//!
//! A plan whose volumes are a joint-chain skeleton (the humanoid, #1718) is also checked in every
//! pose, track and loop key it may be placed from: the segments meeting at a joint share that
//! end exactly, and each segment keeps its standing radius. These have no known exceptions.

use super::super::bound::each_named_list;
use super::super::{BodyPlan, HurtPose, blow_point, hurt_volumes};
use super::{
    BODIES, CollisionShape, HEIGHTS, STRIKES, TEMPLATES, collision_shape, skeleton, strike_path,
};

/// The mesh outside every volume: its 95th percentile and its largest, percent of the height.
const HURT_P95_PERCENT: i32 = 5;
const HURT_MAX_PERCENT: i32 = 12;
/// No volume more than this share outside the mesh's silhouette (percent).
const VOLUME_OUTSIDE_PERCENT: i32 = 50;
/// The drawn weapon against the zone's slash frame, ticks −4 to +2 around contact (cm).
const STRIKE_CM: i32 = 10;
/// The blow point against the striking part's end at contact (cm).
const BITE_CM: i32 = 10;
/// The clip's furthest reach within this many ticks of the zone's contact, give or take
/// [`BITE_PEAK_CM`] of a reach that holds level.
const BITE_PEAK_TICKS: i32 = 3;
const BITE_PEAK_CM: i32 = 2;
/// The capsule top against the idle mesh top, and the length overhang against the accepted one
/// (percent of the height).
const COLLISION_TOP_PERCENT: i32 = 5;
const OVERHANG_PERCENT: i32 = 5;
/// The air beside the idle body, inside the capsule (percent of the height).
const AIR_PERCENT: i32 = 10;

/// The bodies wider than they are tall, which collide as a ball as wide as they are and taller
/// than they are (owner decision 2026-12-08 on #1692): their capsule's extra height is
/// accepted, and no other body's. A bat collides at its body's width without its wings.
const BALLS: &[&str] = &["Spider", "Lurker", "Adder", "Crayfish", "Toad", "Badger"];

/// Known failures, by body, clip and check. Only shrinks (#1692 slices 2–7 fix them).
#[rustfmt::skip]
const KNOWN: &[(&str, &str, &str)] = &[
    // #1718 makes the humanoid a joint-chain skeleton: its forearm and hand are two thin
    // segments (5 cm) where one fitted capsule held both, so a strike key three ticks from
    // the drawn arm leaves more of them outside the mesh (the strikes' existing exceptions).
    ("Humanoid holding Mace", "strike-First", "hurt.outside"),
    ("Humanoid holding Staff", "strike-First", "hurt.outside"),
    ("Humanoid holding Spear", "strike-First", "hurt.outside"),
    ("Humanoid holding Spear", "strike-Second", "hurt.outside"),
    ("Humanoid holding TwoHanded", "strike-First", "hurt.p95"),
    ("Humanoid holding TwoHanded", "strike-First", "hurt.outside"),
    ("Humanoid holding Unarmed", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Sword", "strike-First", "hurt.outside"),
    ("Humanoid holding Sword", "strike-Finisher", "hurt.p95"),
    ("Humanoid holding Sword", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Mace", "strike-Second", "hurt.outside"),
    ("Humanoid holding Dagger", "strike-First", "hurt.outside"),
    ("Humanoid holding Dagger", "strike-Second", "hurt.outside"),
    ("Humanoid holding Staff", "strike-Finisher", "hurt.p95"),
    ("Humanoid holding Staff", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Bow", "strike-Finisher", "hurt.outside"),
    // #1718 slice 2a holds the spear's haft with the off hand: late in the finisher's recovery the
    // fitted forearm moves faster than the strike track's keys three ticks apart follow.
    ("Humanoid holding Spear", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding TwoHanded", "strike-Second", "hurt.p95"),
    ("Humanoid holding TwoHanded", "strike-Second", "hurt.outside"),
    ("Humanoid holding TwoHanded", "strike-Finisher", "hurt.p95"),
    ("Humanoid holding TwoHanded", "strike-Finisher", "hurt.outside"),
    ("Rat", "walk", "hurt.outside"),
    ("Rat", "run", "hurt.max"),
    ("Rat", "run", "hurt.outside"),
    ("Boar", "idle", "hurt.p95"),
    ("Spider", "idle", "hurt.p95"),
    ("Spider", "idle", "hurt.max"),
    ("Spider", "idle", "hurt.outside"),
    ("Spider", "walk", "hurt.p95"),
    ("Spider", "walk", "hurt.max"),
    ("Spider", "walk", "hurt.outside"),
    ("Spider", "run", "hurt.p95"),
    ("Spider", "run", "hurt.max"),
    ("Spider", "run", "hurt.outside"),
    ("Spider", "bite-quick", "hurt.p95"),
    ("Spider", "bite-quick", "hurt.max"),
    ("Spider", "bite-quick", "hurt.outside"),
    ("Spider", "bite-heavy", "hurt.p95"),
    ("Spider", "bite-heavy", "hurt.max"),
    ("Spider", "bite-heavy", "hurt.outside"),
    ("Spider", "react-FlinchLeft", "hurt.p95"),
    ("Spider", "react-FlinchLeft", "hurt.max"),
    ("Spider", "react-FlinchLeft", "hurt.outside"),
    ("Spider", "react-FlinchRight", "hurt.p95"),
    ("Spider", "react-FlinchRight", "hurt.max"),
    ("Spider", "react-FlinchRight", "hurt.outside"),
    ("Spider", "react-Stagger", "hurt.p95"),
    ("Spider", "react-Stagger", "hurt.max"),
    ("Spider", "react-Stagger", "hurt.outside"),
    ("Spider", "react-Knockback", "hurt.p95"),
    ("Spider", "react-Knockback", "hurt.max"),
    ("Spider", "react-Knockback", "hurt.outside"),
    ("Spider", "react-Shove", "hurt.p95"),
    ("Spider", "react-Shove", "hurt.max"),
    ("Spider", "react-Shove", "hurt.outside"),
    ("Lurker", "idle", "hurt.p95"),
    ("Lurker", "idle", "hurt.max"),
    ("Lurker", "idle", "hurt.outside"),
    ("Lurker", "walk", "hurt.p95"),
    ("Lurker", "walk", "hurt.max"),
    ("Lurker", "walk", "hurt.outside"),
    ("Lurker", "run", "hurt.p95"),
    ("Lurker", "run", "hurt.max"),
    ("Lurker", "run", "hurt.outside"),
    ("Lurker", "bite-quick", "hurt.p95"),
    ("Lurker", "bite-quick", "hurt.max"),
    ("Lurker", "bite-quick", "hurt.outside"),
    ("Lurker", "bite-heavy", "hurt.p95"),
    ("Lurker", "bite-heavy", "hurt.max"),
    ("Lurker", "bite-heavy", "hurt.outside"),
    ("Lurker", "react-FlinchLeft", "hurt.p95"),
    ("Lurker", "react-FlinchLeft", "hurt.max"),
    ("Lurker", "react-FlinchLeft", "hurt.outside"),
    ("Lurker", "react-FlinchRight", "hurt.p95"),
    ("Lurker", "react-FlinchRight", "hurt.max"),
    ("Lurker", "react-FlinchRight", "hurt.outside"),
    ("Lurker", "react-Stagger", "hurt.p95"),
    ("Lurker", "react-Stagger", "hurt.max"),
    ("Lurker", "react-Stagger", "hurt.outside"),
    ("Lurker", "react-Knockback", "hurt.p95"),
    ("Lurker", "react-Knockback", "hurt.max"),
    ("Lurker", "react-Knockback", "hurt.outside"),
    ("Lurker", "react-Shove", "hurt.p95"),
    ("Lurker", "react-Shove", "hurt.max"),
    ("Lurker", "react-Shove", "hurt.outside"),
    ("Lynx", "bite-quick", "hurt.max"),
    ("Lynx", "bite-heavy", "hurt.max"),
    ("Adder", "idle", "hurt.p95"),
    ("Adder", "idle", "hurt.max"),
    ("Adder", "idle", "hurt.outside"),
    ("Adder", "run", "hurt.p95"),
    ("Adder", "run", "hurt.max"),
    ("Adder", "run", "hurt.outside"),
    ("Adder", "bite-quick", "hurt.p95"),
    ("Adder", "bite-quick", "hurt.max"),
    ("Adder", "bite-quick", "hurt.outside"),
    ("Adder", "bite-heavy", "hurt.p95"),
    ("Adder", "bite-heavy", "hurt.max"),
    ("Adder", "bite-heavy", "hurt.outside"),
    ("Bat", "idle", "hurt.p95"),
    ("Bat", "idle", "hurt.max"),
    ("Bat", "idle", "hurt.outside"),
    ("Bat", "run", "hurt.p95"),
    ("Bat", "run", "hurt.max"),
    ("Bat", "run", "hurt.outside"),
    ("Bat", "bite-quick", "hurt.p95"),
    ("Bat", "bite-quick", "hurt.max"),
    ("Bat", "bite-quick", "hurt.outside"),
    ("Bat", "bite-heavy", "hurt.p95"),
    ("Bat", "bite-heavy", "hurt.max"),
    ("Bat", "bite-heavy", "hurt.outside"),
    ("Crayfish", "idle", "hurt.p95"),
    ("Crayfish", "idle", "hurt.max"),
    ("Crayfish", "idle", "hurt.outside"),
    ("Crayfish", "walk", "hurt.p95"),
    ("Crayfish", "walk", "hurt.max"),
    ("Crayfish", "walk", "hurt.outside"),
    ("Crayfish", "run", "hurt.p95"),
    ("Crayfish", "run", "hurt.max"),
    ("Crayfish", "run", "hurt.outside"),
    ("Crayfish", "bite-quick", "hurt.p95"),
    ("Crayfish", "bite-quick", "hurt.max"),
    ("Crayfish", "bite-quick", "hurt.outside"),
    ("Crayfish", "bite-heavy", "hurt.p95"),
    ("Crayfish", "bite-heavy", "hurt.max"),
    ("Crayfish", "bite-heavy", "hurt.outside"),
    ("Stag", "idle", "hurt.outside"),
    ("Stag", "walk", "hurt.outside"),
    ("Stag", "run", "hurt.outside"),
    ("Stag", "bite-quick", "hurt.outside"),
    ("Stag", "bite-heavy", "hurt.outside"),
    ("Badger", "idle", "hurt.p95"),
    ("Badger", "idle", "hurt.max"),
    ("Badger", "walk", "hurt.max"),
    ("Badger", "run", "hurt.max"),
    ("Badger", "bite-quick", "hurt.p95"),
    ("Badger", "bite-quick", "hurt.max"),
    ("Badger", "bite-heavy", "hurt.p95"),
    ("Badger", "bite-heavy", "hurt.max"),
    ("Toad", "idle", "hurt.p95"),
    ("Toad", "idle", "hurt.max"),
    ("Toad", "walk", "hurt.p95"),
    ("Toad", "walk", "hurt.max"),
    ("Toad", "run", "hurt.p95"),
    ("Toad", "run", "hurt.max"),
    ("Toad", "run", "hurt.outside"),
    ("Toad", "bite-quick", "hurt.p95"),
    ("Toad", "bite-quick", "hurt.max"),
    ("Toad", "bite-heavy", "hurt.p95"),
    ("Toad", "bite-heavy", "hurt.max"),
    // Their furthest reach ahead is not their blow (#1692 slice 5), so their contact stays the
    // clip's authored one: the rat rears and strikes down (it reaches furthest back in its rest
    // pose), the lurker sweeps its head aside (furthest at its start) and the badger's flurry
    // lunges with its claw before it bites (furthest at the claw, 50 ticks before).
    ("Rat", "bite-heavy", "bite.peak"),
    ("Lurker", "bite-heavy", "bite.peak"),
    ("Badger", "bite-heavy", "bite.peak"),
    // The monsters (#1704) enter with the beasts' fixed move pose and their own weapons: the
    // ogre's club over its head and down 1.3 m past its arm, the skeleton's sword ahead.
    ("Mirefin", "idle", "hurt.outside"),
    ("Mirefin", "walk", "hurt.p95"),
    ("Mirefin", "walk", "hurt.max"),
    ("Mirefin", "walk", "hurt.outside"),
    ("Mirefin", "run", "hurt.p95"),
    ("Mirefin", "run", "hurt.max"),
    ("Mirefin", "run", "hurt.outside"),
    ("Mirefin", "bite-quick", "hurt.outside"),
    ("Mirefin", "bite-heavy", "hurt.outside"),
    ("Mirefin", "react-FlinchLeft", "hurt.outside"),
    ("Mirefin", "react-FlinchRight", "hurt.outside"),
    ("Mirefin", "react-Stagger", "hurt.outside"),
    ("Mirefin", "react-Knockback", "hurt.outside"),
    ("Mirefin", "react-Shove", "hurt.outside"),
    ("Raised skeleton", "idle", "hurt.outside"),
    ("Raised skeleton", "walk", "hurt.p95"),
    ("Raised skeleton", "walk", "hurt.max"),
    ("Raised skeleton", "walk", "hurt.outside"),
    ("Raised skeleton", "run", "hurt.p95"),
    ("Raised skeleton", "run", "hurt.max"),
    ("Raised skeleton", "run", "hurt.outside"),
    ("Raised skeleton", "react-FlinchLeft", "hurt.outside"),
    ("Raised skeleton", "react-FlinchRight", "hurt.outside"),
    ("Raised skeleton", "react-Stagger", "hurt.outside"),
    ("Raised skeleton", "react-Knockback", "hurt.outside"),
    ("Raised skeleton", "react-Shove", "hurt.outside"),
    ("Mirefin", "bite-heavy", "bite.part"),
    ("Ogre", "bite-heavy", "bite.part"),
    ("Mirefin", "idle", "collision.overhang"),
    ("Ogre", "idle", "collision.top"),
    ("Raised skeleton", "idle", "collision.overhang"),
    // #1718 slice 3 chains the quadrupeds from their own bones, each segment as thick as the
    // skin weighted to it along it. The wolf's thigh skin is weighted to the bone below its
    // knee, so that long hind segment swells past the thin drawn shank; the rat's legs are
    // millimetre-thin sticks a capsule rounds out; the lynx's head leaves its ears uncovered.
    ("Wolf", "idle", "hurt.outside"),
    ("Wolf", "walk", "hurt.outside"),
    ("Wolf", "run", "hurt.outside"),
    ("Wolf", "bite-quick", "hurt.outside"),
    ("Wolf", "bite-heavy", "hurt.outside"),
    ("Wolf", "react-FlinchLeft", "hurt.outside"),
    ("Wolf", "react-FlinchRight", "hurt.outside"),
    ("Wolf", "react-Stagger", "hurt.outside"),
    ("Wolf", "react-Knockback", "hurt.outside"),
    ("Wolf", "react-Shove", "hurt.outside"),
    ("Druid wolf form", "idle", "hurt.outside"),
    ("Druid wolf form", "walk", "hurt.outside"),
    ("Druid wolf form", "run", "hurt.outside"),
    ("Druid wolf form", "bite-quick", "hurt.outside"),
    ("Druid wolf form", "bite-heavy", "hurt.outside"),
    ("Druid wolf form", "react-FlinchLeft", "hurt.outside"),
    ("Druid wolf form", "react-FlinchRight", "hurt.outside"),
    ("Druid wolf form", "react-Stagger", "hurt.outside"),
    ("Druid wolf form", "react-Knockback", "hurt.outside"),
    ("Druid wolf form", "react-Shove", "hurt.outside"),
    ("Druid companion wolf", "idle", "hurt.outside"),
    ("Druid companion wolf", "walk", "hurt.outside"),
    ("Druid companion wolf", "run", "hurt.outside"),
    ("Druid companion wolf", "bite-quick", "hurt.outside"),
    ("Druid companion wolf", "bite-heavy", "hurt.outside"),
    ("Druid companion wolf", "react-FlinchLeft", "hurt.outside"),
    ("Druid companion wolf", "react-FlinchRight", "hurt.outside"),
    ("Druid companion wolf", "react-Stagger", "hurt.outside"),
    ("Druid companion wolf", "react-Knockback", "hurt.outside"),
    ("Druid companion wolf", "react-Shove", "hurt.outside"),
    ("Rat", "idle", "hurt.outside"),
    ("Rat", "bite-quick", "hurt.outside"),
    ("Rat", "bite-heavy", "hurt.outside"),
    ("Rat", "react-FlinchLeft", "hurt.outside"),
    ("Rat", "react-FlinchRight", "hurt.outside"),
    ("Rat", "react-Stagger", "hurt.outside"),
    ("Rat", "react-Knockback", "hurt.outside"),
    ("Rat", "react-Shove", "hurt.outside"),
    ("Lynx", "idle", "hurt.max"),
    ("Lynx", "walk", "hurt.max"),
    // A segment ending at a bone's tip (#1718 slice 3) ends its radius short of it, so its
    // rounded end reaches the drawn tip rather than a radius past it: the stag's antlers spread
    // beyond its head's ball, and the wolf's, boar's, badger's and ram's ears and paws stand
    // up to a centimetre past their limits.
    ("Wolf", "idle", "hurt.p95"),
    ("Wolf", "walk", "hurt.p95"),
    ("Wolf", "run", "hurt.p95"),
    ("Wolf", "bite-quick", "hurt.p95"),
    ("Wolf", "bite-heavy", "hurt.p95"),
    ("Wolf", "react-FlinchLeft", "hurt.p95"),
    ("Wolf", "react-FlinchRight", "hurt.p95"),
    ("Wolf", "react-Stagger", "hurt.p95"),
    ("Wolf", "react-Knockback", "hurt.p95"),
    ("Wolf", "react-Shove", "hurt.p95"),
    ("Boar", "idle", "hurt.max"),
    ("Stag", "idle", "hurt.p95"),
    ("Stag", "idle", "hurt.max"),
    ("Stag", "walk", "hurt.p95"),
    ("Stag", "walk", "hurt.max"),
    ("Stag", "run", "hurt.p95"),
    ("Stag", "run", "hurt.max"),
    ("Stag", "bite-quick", "hurt.p95"),
    ("Stag", "bite-quick", "hurt.max"),
    ("Stag", "bite-heavy", "hurt.p95"),
    ("Stag", "bite-heavy", "hurt.max"),
    ("Badger", "walk", "hurt.p95"),
    ("Badger", "run", "hurt.p95"),
    ("Ram", "idle", "hurt.p95"),
    ("Druid wolf form", "idle", "hurt.p95"),
    ("Druid wolf form", "walk", "hurt.p95"),
    ("Druid wolf form", "run", "hurt.p95"),
    ("Druid wolf form", "bite-quick", "hurt.p95"),
    ("Druid wolf form", "bite-heavy", "hurt.p95"),
    ("Druid wolf form", "react-FlinchLeft", "hurt.p95"),
    ("Druid wolf form", "react-FlinchRight", "hurt.p95"),
    ("Druid wolf form", "react-Stagger", "hurt.p95"),
    ("Druid wolf form", "react-Knockback", "hurt.p95"),
    ("Druid wolf form", "react-Shove", "hurt.p95"),
    ("Druid companion wolf", "run", "hurt.p95"),
];

/// One failed check.
struct Failure {
    body: String,
    clip: String,
    check: &'static str,
    what: String,
}

fn percent(cm: u16, share: i32) -> f32 {
    f32::from(cm) * share as f32 / 100.
}

fn failures() -> Vec<Failure> {
    let mut found = Vec::new();
    let mut fail = |body: &str, clip: &str, check: &'static str, what: String| {
        found.push(Failure {
            body: body.to_owned(),
            clip: clip.to_owned(),
            check,
            what,
        });
    };
    // Heights: every template has its one height, and every body is drawn, struck and boxed at
    // its own.
    for &(plan, name, cm) in TEMPLATES {
        match HEIGHTS.iter().find(|h| h.plan == plan && h.body == name) {
            Some(height) if height.cm == cm => {}
            Some(height) => fail(
                name,
                "-",
                "height",
                format!("its box is {cm} cm, the manifest says {} cm", height.cm),
            ),
            None => fail(name, "-", "height", "the manifest lists no height".into()),
        }
    }
    for body in BODIES {
        let declared = HEIGHTS.iter().find(|h| h.body == body.height_of);
        let Some(declared) = declared else {
            fail(
                body.body,
                "-",
                "height",
                format!("no height {}", body.height_of),
            );
            continue;
        };
        if [body.drawn_cm, body.hurt_cm, body.box_cm] != [declared.cm; 3] {
            fail(
                body.body,
                "-",
                "height",
                format!(
                    "drawn {} cm, hurt {} cm, box {} cm; its height is {} cm",
                    body.drawn_cm, body.hurt_cm, body.box_cm, declared.cm
                ),
            );
        }
    }
    // Hurt against the mesh.
    for body in BODIES {
        let h = body.drawn_cm;
        for fit in body.fits {
            let p95 = percent(h, HURT_P95_PERCENT);
            if f32::from(fit.p95.value) > p95 {
                let what = format!("p95 {} cm > {p95} cm at {}", fit.p95.value, fit.p95.at);
                fail(body.body, fit.clip, "hurt.p95", what);
            }
            let max = percent(h, HURT_MAX_PERCENT);
            if f32::from(fit.max.value) > max {
                let what = format!("max {} cm > {max} cm at {}", fit.max.value, fit.max.at);
                fail(body.body, fit.clip, "hurt.max", what);
            }
            if i32::from(fit.outside.value) > VOLUME_OUTSIDE_PERCENT {
                let what = format!(
                    "a {:?} volume {} % outside the mesh at {}",
                    fit.part, fit.outside.value, fit.outside.at
                );
                fail(body.body, fit.clip, "hurt.outside", what);
            }
        }
    }
    // Strikes: the drawn weapon against the frame the zone tests.
    for strike in STRIKES {
        let body = format!("Humanoid holding {:?}", strike.family);
        let clip = format!("strike-{:?}", strike.variant);
        let worst = (-4..=2)
            .zip(strike.gaps)
            .filter_map(|(tick, gap)| Some((tick, gap?)))
            .filter(|&(_, gap)| i32::from(gap) > STRIKE_CM)
            .max_by_key(|&(_, gap)| gap);
        if let Some((tick, gap)) = worst {
            let what = format!(
                "{} drawn {gap} cm from the zone's frame at tick {tick:+}",
                strike.clip
            );
            fail(&body, &clip, "strike", what);
        }
    }
    // Bites: the blow point at the striking part, and the clip's reach peaking at contact.
    for &plan in <BodyPlan as strum::VariantArray>::VARIANTS {
        let Some(body) = BODIES.iter().find(|body| body.plan == plan) else {
            continue;
        };
        let height = i32::from(body.hurt_cm);
        for heavy in [false, true] {
            let (Some(path), Some(blow)) = (strike_path(plan, heavy), blow_point(plan, heavy))
            else {
                continue;
            };
            let clip = if heavy { "bite-heavy" } else { "bite-quick" };
            let name = format!("{plan:?}");
            let contact = usize::from(path.contact).min(path.ends.len().saturating_sub(1));
            if let Some(end) = path.ends.get(contact) {
                let d2: i32 = (0..3)
                    .map(|axis| (i32::from(end[axis]) - i32::from(blow.at[axis])).pow(2))
                    .sum();
                let cm = d2.isqrt() * height / 1_000;
                if cm > BITE_CM {
                    let what = format!(
                        "blows from its {:?} {cm} cm from its {:?} at t{contact}",
                        blow.part, path.part
                    );
                    fail(&name, clip, "bite.part", what);
                }
            }
            // The clip's peak, its furthest reach ahead, falls near the contact: some tick
            // within BITE_PEAK_TICKS of it reaches within BITE_PEAK_CM of the furthest, so a
            // reach that holds level (a plateau, a dive whose whole body travels) counts as at
            // its peak through the hold (#1692 slice 5).
            let reach = |end: &[i16; 3]| i32::from(end[2]);
            let (peak, furthest) = path
                .ends
                .iter()
                .enumerate()
                .max_by_key(|&(tick, end)| (reach(end), std::cmp::Reverse(tick)))
                .map_or((0, 0), |(tick, end)| (tick, reach(end)));
            let window = contact.saturating_sub(BITE_PEAK_TICKS as usize)
                ..=(contact + BITE_PEAK_TICKS as usize).min(path.ends.len().saturating_sub(1));
            let near = path.ends[window].iter().map(reach).max().unwrap_or(0);
            let short = (furthest - near) * height / 1_000;
            if short > BITE_PEAK_CM {
                let off = peak as i32 - contact as i32;
                let what = format!(
                    "its {:?} reaches furthest at t{peak}, {off:+} ticks from contact t{contact}, \
                     {short} cm past its reach near the contact",
                    path.part
                );
                fail(&name, clip, "bite.peak", what);
            }
        }
    }
    // The skeleton (#1718): in every list a plan may be placed from, the segments meeting at a
    // joint share that end exactly, and each segment keeps its standing radius.
    for &plan in <BodyPlan as strum::VariantArray>::VARIANTS {
        let Some(skeleton) = skeleton(plan) else {
            continue;
        };
        let name = format!("{plan:?}");
        let standing = hurt_volumes(plan, HurtPose::Stand);
        let mut failed: Vec<(String, &'static str)> = Vec::new();
        each_named_list(plan, |of, key, volumes| {
            let clip = format!("{of:?}");
            let mut once = |check: &'static str, what: String| {
                if !failed.iter().any(|(c, k)| *c == clip && *k == check) {
                    failed.push((clip.clone(), check));
                    fail(&name, &clip, check, what);
                }
            };
            if volumes.len() != skeleton.segments.len() {
                let what = format!(
                    "{} volumes at key {key}, the skeleton has {} segments",
                    volumes.len(),
                    skeleton.segments.len()
                );
                once("skeleton.segments", what);
                return;
            }
            for (joint, joint_name) in skeleton.joints.iter().enumerate() {
                let mut ends = volumes
                    .iter()
                    .zip(skeleton.segments)
                    .flat_map(|(volume, segment)| volume.ends.iter().zip(segment))
                    .filter(|&(_, &of_joint)| usize::from(of_joint) == joint)
                    .map(|(end, _)| *end);
                let first = ends.next();
                if let Some(apart) = ends.find(|end| Some(*end) != first) {
                    let what =
                        format!("its {joint_name} is at {first:?} and {apart:?} at key {key}");
                    once("skeleton.joint", what);
                }
            }
            for ((volume, still), segment) in volumes.iter().zip(standing).zip(skeleton.segments) {
                if volume.radius != still.radius {
                    let what = format!(
                        "its {}–{} segment is {} thick at key {key}, {} standing",
                        skeleton.joints[usize::from(segment[0])],
                        skeleton.joints[usize::from(segment[1])],
                        volume.radius,
                        still.radius
                    );
                    once("skeleton.radius", what);
                }
            }
        });
    }
    // Collision at idle.
    for body in BODIES {
        let h = body.drawn_cm;
        let [radius, top] = body.capsule.map(i32::from);
        let [mesh_top, half_width, half_length] = body.idle.map(i32::from);
        let limit = percent(h, COLLISION_TOP_PERCENT);
        // A body wider than tall collides as a ball as wide as it (owner decision 2026-12-08):
        // its top is the ball's, above the body, for exactly the bodies `BALLS` names.
        let ball = 2 * radius > i32::from(h);
        if ball != BALLS.contains(&body.body) {
            let what = if ball {
                format!("a {radius} cm ball on a {h} cm body, not named in BALLS")
            } else {
                format!("named in BALLS, but its {radius} cm radius fits its {h} cm height")
            };
            fail(body.body, "idle", "collision.ball", what);
        }
        if ball {
            if top != 2 * radius {
                let what = format!("ball top {top} cm, its diameter {} cm", 2 * radius);
                fail(body.body, "idle", "collision.top", what);
            }
        } else if (top - mesh_top).abs() as f32 > limit {
            let what = format!("capsule top {top} cm, idle mesh top {mesh_top} cm (±{limit})");
            fail(body.body, "idle", "collision.top", what);
        }
        let air = radius - half_width;
        let limit = percent(h, AIR_PERCENT);
        if air as f32 > limit {
            let what = format!(
                "{air} cm of air beside the body > {limit} cm (radius {radius} cm, half width {half_width} cm)"
            );
            fail(body.body, "idle", "collision.air", what);
        }
        let overhang = half_length - radius;
        let accepted = match collision_shape(body.plan) {
            CollisionShape::Upright => 0,
            CollisionShape::RadiusFromWidth => (half_length - half_width).max(0),
        };
        let limit = percent(h, OVERHANG_PERCENT);
        let off = match collision_shape(body.plan) {
            CollisionShape::Upright => overhang - accepted,
            CollisionShape::RadiusFromWidth => (overhang - accepted).abs(),
        };
        if off as f32 > limit {
            let what = format!(
                "overhangs its capsule {overhang} cm fore and aft; {accepted} cm accepted (±{limit})"
            );
            fail(body.body, "idle", "collision.overhang", what);
        }
    }
    found
}

#[test]
fn bodies_agree_with_their_shapes() {
    let failures = failures();
    let known = |failure: &Failure| {
        KNOWN.iter().any(|&(body, clip, check)| {
            failure.body == body && failure.clip == clip && failure.check == check
        })
    };
    let new: Vec<String> = failures
        .iter()
        .filter(|failure| !known(failure))
        .map(|f| format!("{} / {} / {}: {}", f.body, f.clip, f.check, f.what))
        .collect();
    let fixed: Vec<String> = KNOWN
        .iter()
        .filter(|&&(body, clip, check)| {
            !failures
                .iter()
                .any(|f| f.body == body && f.clip == clip && f.check == check)
        })
        .map(|(body, clip, check)| format!("({body:?}, {clip:?}, {check:?}),"))
        .collect();
    // Reported, not failed: the whole-body bounds against the mesh.
    for body in BODIES {
        if let Some(margin) = body.bound_margin_cm {
            println!("{}: bound reach less mesh reach {margin:+} cm", body.body);
        }
    }
    assert!(
        new.is_empty(),
        "{} geometry checks fail that are not known exceptions (#1692):\n{}\nPaste-ready:\n{}",
        new.len(),
        new.join("\n"),
        failures
            .iter()
            .filter(|failure| !known(failure))
            .map(|f| format!("    ({:?}, {:?}, {:?}),", f.body, f.clip, f.check))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        fixed.is_empty(),
        "known exceptions that pass now; remove them from KNOWN (the list only shrinks):\n{}",
        fixed.join("\n")
    );
}
