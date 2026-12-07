//! The geometry-harmony checks (#1692): the generated body description and agreement held to the
//! thresholds the owner approved. Each failure names its body, clip and frame. Failures known
//! today are listed in [`KNOWN`]; that list only shrinks, so a fixed one has to leave it.

use super::super::{BodyPlan, blow_point};
use super::{BODIES, CollisionShape, HEIGHTS, STRIKES, TEMPLATES, collision_shape, strike_path};

/// The mesh outside every volume: its 95th percentile and its largest, percent of the height.
const HURT_P95_PERCENT: i32 = 5;
const HURT_MAX_PERCENT: i32 = 12;
/// No volume more than this share outside the mesh's silhouette (percent).
const VOLUME_OUTSIDE_PERCENT: i32 = 50;
/// The drawn weapon against the zone's slash frame, ticks −4 to +2 around contact (cm).
const STRIKE_CM: i32 = 10;
/// The blow point against the striking part's end at contact (cm).
const BITE_CM: i32 = 10;
/// The clip's furthest reach within this many ticks of the zone's contact.
const BITE_PEAK_TICKS: i32 = 3;
/// The capsule top against the idle mesh top, and the length overhang against the accepted one
/// (percent of the height).
const COLLISION_TOP_PERCENT: i32 = 5;
const OVERHANG_PERCENT: i32 = 5;
/// The air beside the idle body, inside the capsule (percent of the height).
const AIR_PERCENT: i32 = 10;

/// Known failures, by body, clip and check. Only shrinks (#1692 slices 2–7 fix them).
#[rustfmt::skip]
const KNOWN: &[(&str, &str, &str)] = &[
    ("Druid wolf form", "-", "height"),
    ("Humanoid holding Unarmed", "strike-First", "hurt.p95"),
    ("Humanoid holding Unarmed", "strike-First", "hurt.outside"),
    ("Humanoid holding Unarmed", "strike-Second", "hurt.p95"),
    ("Humanoid holding Unarmed", "strike-Second", "hurt.outside"),
    ("Humanoid holding Unarmed", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Unarmed", "strike-Running", "hurt.p95"),
    ("Humanoid holding Unarmed", "strike-Running", "hurt.max"),
    ("Humanoid holding Unarmed", "strike-Running", "hurt.outside"),
    ("Humanoid holding Sword", "strike-First", "hurt.p95"),
    ("Humanoid holding Sword", "strike-First", "hurt.outside"),
    ("Humanoid holding Sword", "strike-Finisher", "hurt.p95"),
    ("Humanoid holding Sword", "strike-Finisher", "hurt.max"),
    ("Humanoid holding Sword", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Sword", "strike-Running", "hurt.p95"),
    ("Humanoid holding Sword", "strike-Running", "hurt.max"),
    ("Humanoid holding Sword", "roll", "hurt.p95"),
    ("Humanoid holding Sword", "roll", "hurt.max"),
    ("Humanoid holding Sword", "roll", "hurt.outside"),
    ("Humanoid holding Sword", "jump", "hurt.p95"),
    ("Humanoid holding Sword", "jump", "hurt.max"),
    ("Humanoid holding Sword", "jump", "hurt.outside"),
    ("Humanoid holding Mace", "strike-First", "hurt.p95"),
    ("Humanoid holding Mace", "strike-First", "hurt.outside"),
    ("Humanoid holding Mace", "strike-Second", "hurt.p95"),
    ("Humanoid holding Mace", "strike-Second", "hurt.outside"),
    ("Humanoid holding Mace", "strike-Running", "hurt.p95"),
    ("Humanoid holding Mace", "strike-Running", "hurt.max"),
    ("Humanoid holding Mace", "strike-Running", "hurt.outside"),
    ("Humanoid holding Dagger", "strike-First", "hurt.outside"),
    ("Humanoid holding Dagger", "strike-Second", "hurt.outside"),
    ("Humanoid holding Dagger", "strike-Running", "hurt.p95"),
    ("Humanoid holding Dagger", "strike-Running", "hurt.max"),
    ("Humanoid holding Dagger", "strike-Running", "hurt.outside"),
    ("Humanoid holding Staff", "strike-Finisher", "hurt.p95"),
    ("Humanoid holding Staff", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Staff", "strike-Running", "hurt.p95"),
    ("Humanoid holding Staff", "strike-Running", "hurt.max"),
    ("Humanoid holding Staff", "strike-Running", "hurt.outside"),
    ("Humanoid holding Spear", "strike-First", "hurt.p95"),
    ("Humanoid holding Spear", "strike-First", "hurt.max"),
    ("Humanoid holding Spear", "strike-Second", "hurt.p95"),
    ("Humanoid holding Spear", "strike-Second", "hurt.max"),
    ("Humanoid holding Spear", "strike-Finisher", "hurt.p95"),
    ("Humanoid holding Spear", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Spear", "strike-Running", "hurt.p95"),
    ("Humanoid holding Spear", "strike-Running", "hurt.max"),
    ("Humanoid holding Spear", "strike-Running", "hurt.outside"),
    ("Humanoid holding Bow", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding Bow", "strike-Running", "hurt.p95"),
    ("Humanoid holding Bow", "strike-Running", "hurt.max"),
    ("Humanoid holding Bow", "strike-Running", "hurt.outside"),
    ("Humanoid holding TwoHanded", "strike-Second", "hurt.p95"),
    ("Humanoid holding TwoHanded", "strike-Second", "hurt.outside"),
    ("Humanoid holding TwoHanded", "strike-Finisher", "hurt.p95"),
    ("Humanoid holding TwoHanded", "strike-Finisher", "hurt.outside"),
    ("Humanoid holding TwoHanded", "strike-Running", "hurt.p95"),
    ("Humanoid holding TwoHanded", "strike-Running", "hurt.outside"),
    ("Wolf", "idle", "hurt.p95"),
    ("Wolf", "walk", "hurt.p95"),
    ("Wolf", "walk", "hurt.max"),
    ("Wolf", "walk", "hurt.outside"),
    ("Wolf", "run", "hurt.p95"),
    ("Wolf", "run", "hurt.max"),
    ("Wolf", "run", "hurt.outside"),
    ("Wolf", "bite-quick", "hurt.p95"),
    ("Wolf", "bite-quick", "hurt.max"),
    ("Wolf", "bite-heavy", "hurt.p95"),
    ("Wolf", "bite-heavy", "hurt.max"),
    ("Wolf", "react-FlinchLeft", "hurt.p95"),
    ("Wolf", "react-FlinchRight", "hurt.p95"),
    ("Wolf", "react-Stagger", "hurt.p95"),
    ("Wolf", "react-Knockback", "hurt.p95"),
    ("Wolf", "react-Shove", "hurt.p95"),
    ("Rat", "idle", "hurt.p95"),
    ("Rat", "idle", "hurt.max"),
    ("Rat", "idle", "hurt.outside"),
    ("Rat", "walk", "hurt.p95"),
    ("Rat", "walk", "hurt.max"),
    ("Rat", "walk", "hurt.outside"),
    ("Rat", "run", "hurt.p95"),
    ("Rat", "run", "hurt.max"),
    ("Rat", "run", "hurt.outside"),
    ("Rat", "bite-quick", "hurt.p95"),
    ("Rat", "bite-quick", "hurt.max"),
    ("Rat", "bite-quick", "hurt.outside"),
    ("Rat", "bite-heavy", "hurt.p95"),
    ("Rat", "bite-heavy", "hurt.max"),
    ("Rat", "react-FlinchLeft", "hurt.p95"),
    ("Rat", "react-FlinchLeft", "hurt.max"),
    ("Rat", "react-FlinchLeft", "hurt.outside"),
    ("Rat", "react-FlinchRight", "hurt.p95"),
    ("Rat", "react-FlinchRight", "hurt.max"),
    ("Rat", "react-FlinchRight", "hurt.outside"),
    ("Rat", "react-Stagger", "hurt.p95"),
    ("Rat", "react-Stagger", "hurt.max"),
    ("Rat", "react-Stagger", "hurt.outside"),
    ("Rat", "react-Knockback", "hurt.p95"),
    ("Rat", "react-Knockback", "hurt.max"),
    ("Rat", "react-Shove", "hurt.p95"),
    ("Rat", "react-Shove", "hurt.max"),
    ("Boar", "idle", "hurt.p95"),
    ("Boar", "walk", "hurt.p95"),
    ("Boar", "walk", "hurt.max"),
    ("Boar", "walk", "hurt.outside"),
    ("Boar", "run", "hurt.p95"),
    ("Boar", "run", "hurt.max"),
    ("Boar", "run", "hurt.outside"),
    ("Boar", "bite-quick", "hurt.p95"),
    ("Boar", "bite-quick", "hurt.max"),
    ("Boar", "bite-heavy", "hurt.p95"),
    ("Boar", "bite-heavy", "hurt.max"),
    ("Bear", "idle", "hurt.p95"),
    ("Bear", "walk", "hurt.p95"),
    ("Bear", "walk", "hurt.max"),
    ("Bear", "run", "hurt.p95"),
    ("Bear", "run", "hurt.max"),
    ("Bear", "run", "hurt.outside"),
    ("Bear", "bite-quick", "hurt.p95"),
    ("Bear", "bite-quick", "hurt.max"),
    ("Bear", "bite-heavy", "hurt.p95"),
    ("Bear", "react-FlinchLeft", "hurt.p95"),
    ("Bear", "react-FlinchRight", "hurt.p95"),
    ("Bear", "react-Stagger", "hurt.p95"),
    ("Bear", "react-Knockback", "hurt.p95"),
    ("Bear", "react-Shove", "hurt.p95"),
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
    ("Lynx", "walk", "hurt.p95"),
    ("Lynx", "walk", "hurt.max"),
    ("Lynx", "walk", "hurt.outside"),
    ("Lynx", "run", "hurt.p95"),
    ("Lynx", "run", "hurt.max"),
    ("Lynx", "run", "hurt.outside"),
    ("Lynx", "bite-quick", "hurt.max"),
    ("Lynx", "bite-quick", "hurt.outside"),
    ("Lynx", "bite-heavy", "hurt.max"),
    ("Lynx", "bite-heavy", "hurt.outside"),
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
    ("Stag", "idle", "hurt.p95"),
    ("Stag", "idle", "hurt.max"),
    ("Stag", "idle", "hurt.outside"),
    ("Stag", "walk", "hurt.p95"),
    ("Stag", "walk", "hurt.max"),
    ("Stag", "walk", "hurt.outside"),
    ("Stag", "run", "hurt.p95"),
    ("Stag", "run", "hurt.max"),
    ("Stag", "run", "hurt.outside"),
    ("Stag", "bite-quick", "hurt.p95"),
    ("Stag", "bite-quick", "hurt.max"),
    ("Stag", "bite-quick", "hurt.outside"),
    ("Stag", "bite-heavy", "hurt.p95"),
    ("Stag", "bite-heavy", "hurt.max"),
    ("Stag", "bite-heavy", "hurt.outside"),
    ("Badger", "idle", "hurt.p95"),
    ("Badger", "idle", "hurt.max"),
    ("Badger", "walk", "hurt.p95"),
    ("Badger", "walk", "hurt.max"),
    ("Badger", "run", "hurt.p95"),
    ("Badger", "run", "hurt.max"),
    ("Badger", "bite-quick", "hurt.p95"),
    ("Badger", "bite-quick", "hurt.max"),
    ("Badger", "bite-heavy", "hurt.p95"),
    ("Badger", "bite-heavy", "hurt.max"),
    ("Ram", "idle", "hurt.p95"),
    ("Ram", "idle", "hurt.max"),
    ("Ram", "walk", "hurt.p95"),
    ("Ram", "walk", "hurt.max"),
    ("Ram", "walk", "hurt.outside"),
    ("Ram", "run", "hurt.p95"),
    ("Ram", "run", "hurt.max"),
    ("Ram", "run", "hurt.outside"),
    ("Ram", "bite-quick", "hurt.p95"),
    ("Ram", "bite-quick", "hurt.max"),
    ("Ram", "bite-heavy", "hurt.p95"),
    ("Ram", "bite-heavy", "hurt.max"),
    ("Toad", "idle", "hurt.p95"),
    ("Toad", "idle", "hurt.max"),
    ("Toad", "walk", "hurt.p95"),
    ("Toad", "walk", "hurt.max"),
    ("Toad", "walk", "hurt.outside"),
    ("Toad", "run", "hurt.p95"),
    ("Toad", "run", "hurt.max"),
    ("Toad", "run", "hurt.outside"),
    ("Toad", "bite-quick", "hurt.p95"),
    ("Toad", "bite-quick", "hurt.max"),
    ("Toad", "bite-quick", "hurt.outside"),
    ("Toad", "bite-heavy", "hurt.p95"),
    ("Toad", "bite-heavy", "hurt.max"),
    ("Toad", "bite-heavy", "hurt.outside"),
    ("Druid wolf form", "idle", "hurt.p95"),
    ("Druid wolf form", "idle", "hurt.max"),
    ("Druid wolf form", "idle", "hurt.outside"),
    ("Druid wolf form", "walk", "hurt.p95"),
    ("Druid wolf form", "walk", "hurt.max"),
    ("Druid wolf form", "walk", "hurt.outside"),
    ("Druid wolf form", "run", "hurt.p95"),
    ("Druid wolf form", "run", "hurt.max"),
    ("Druid wolf form", "run", "hurt.outside"),
    ("Druid wolf form", "bite-quick", "hurt.p95"),
    ("Druid wolf form", "bite-quick", "hurt.max"),
    ("Druid wolf form", "bite-quick", "hurt.outside"),
    ("Druid wolf form", "bite-heavy", "hurt.p95"),
    ("Druid wolf form", "bite-heavy", "hurt.max"),
    ("Druid wolf form", "bite-heavy", "hurt.outside"),
    ("Druid wolf form", "react-FlinchLeft", "hurt.p95"),
    ("Druid wolf form", "react-FlinchLeft", "hurt.max"),
    ("Druid wolf form", "react-FlinchLeft", "hurt.outside"),
    ("Druid wolf form", "react-FlinchRight", "hurt.p95"),
    ("Druid wolf form", "react-FlinchRight", "hurt.max"),
    ("Druid wolf form", "react-FlinchRight", "hurt.outside"),
    ("Druid wolf form", "react-Stagger", "hurt.p95"),
    ("Druid wolf form", "react-Stagger", "hurt.max"),
    ("Druid wolf form", "react-Stagger", "hurt.outside"),
    ("Druid wolf form", "react-Knockback", "hurt.p95"),
    ("Druid wolf form", "react-Knockback", "hurt.max"),
    ("Druid wolf form", "react-Knockback", "hurt.outside"),
    ("Druid wolf form", "react-Shove", "hurt.p95"),
    ("Druid wolf form", "react-Shove", "hurt.max"),
    ("Druid wolf form", "react-Shove", "hurt.outside"),
    ("Druid companion wolf", "idle", "hurt.p95"),
    ("Druid companion wolf", "walk", "hurt.p95"),
    ("Druid companion wolf", "walk", "hurt.max"),
    ("Druid companion wolf", "walk", "hurt.outside"),
    ("Druid companion wolf", "run", "hurt.p95"),
    ("Druid companion wolf", "run", "hurt.max"),
    ("Druid companion wolf", "run", "hurt.outside"),
    ("Druid companion wolf", "bite-quick", "hurt.p95"),
    ("Druid companion wolf", "bite-quick", "hurt.max"),
    ("Druid companion wolf", "bite-heavy", "hurt.p95"),
    ("Druid companion wolf", "bite-heavy", "hurt.max"),
    ("Druid companion wolf", "react-FlinchLeft", "hurt.p95"),
    ("Druid companion wolf", "react-FlinchRight", "hurt.p95"),
    ("Druid companion wolf", "react-Stagger", "hurt.p95"),
    ("Druid companion wolf", "react-Knockback", "hurt.p95"),
    ("Druid companion wolf", "react-Shove", "hurt.p95"),
    ("Humanoid holding Sword", "strike-First", "strike"),
    ("Humanoid holding Sword", "strike-Second", "strike"),
    ("Humanoid holding Sword", "strike-Finisher", "strike"),
    ("Humanoid holding Mace", "strike-First", "strike"),
    ("Humanoid holding Mace", "strike-Second", "strike"),
    ("Humanoid holding Mace", "strike-Finisher", "strike"),
    ("Humanoid holding Staff", "strike-Second", "strike"),
    ("Humanoid holding Staff", "strike-Finisher", "strike"),
    ("Humanoid holding Spear", "strike-Finisher", "strike"),
    ("Wolf", "bite-quick", "bite.peak"),
    ("Boar", "bite-quick", "bite.peak"),
    ("Rat", "bite-heavy", "bite.peak"),
    ("Bear", "bite-quick", "bite.part"),
    ("Bear", "bite-quick", "bite.peak"),
    ("Bear", "bite-heavy", "bite.peak"),
    ("Spider", "bite-quick", "bite.part"),
    ("Spider", "bite-heavy", "bite.part"),
    ("Lurker", "bite-heavy", "bite.peak"),
    ("Bat", "bite-quick", "bite.part"),
    ("Bat", "bite-quick", "bite.peak"),
    ("Bat", "bite-heavy", "bite.part"),
    ("Bat", "bite-heavy", "bite.peak"),
    ("Badger", "bite-heavy", "bite.peak"),
    ("Humanoid holding TwoHanded", "idle", "collision.overhang"),
    ("Wolf", "idle", "collision.air"),
    ("Wolf", "idle", "collision.overhang"),
    ("Rat", "idle", "collision.air"),
    ("Rat", "idle", "collision.overhang"),
    ("Boar", "idle", "collision.air"),
    ("Boar", "idle", "collision.overhang"),
    ("Bear", "idle", "collision.overhang"),
    ("Spider", "idle", "collision.overhang"),
    ("Lurker", "idle", "collision.overhang"),
    ("Lynx", "idle", "collision.air"),
    ("Lynx", "idle", "collision.overhang"),
    ("Adder", "idle", "collision.overhang"),
    ("Bat", "idle", "collision.overhang"),
    ("Crayfish", "idle", "collision.overhang"),
    ("Ram", "idle", "collision.air"),
    ("Ram", "idle", "collision.overhang"),
    ("Toad", "idle", "collision.overhang"),
    ("Druid wolf form", "idle", "collision.top"),
    ("Druid wolf form", "idle", "collision.air"),
    ("Druid wolf form", "idle", "collision.overhang"),
    ("Druid companion wolf", "idle", "collision.air"),
    ("Druid companion wolf", "idle", "collision.overhang"),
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
            let peak = path
                .ends
                .iter()
                .enumerate()
                .max_by_key(|&(tick, end)| (end[2], std::cmp::Reverse(tick)))
                .map_or(0, |(tick, _)| tick);
            let off = peak as i32 - contact as i32;
            if off.abs() > BITE_PEAK_TICKS {
                let what = format!(
                    "its {:?} reaches furthest at t{peak}, {off:+} ticks from contact t{contact}",
                    path.part
                );
                fail(&name, clip, "bite.peak", what);
            }
        }
    }
    // Collision at idle.
    for body in BODIES {
        let h = body.drawn_cm;
        let [radius, top] = body.capsule.map(i32::from);
        let [mesh_top, half_width, half_length] = body.idle.map(i32::from);
        let limit = percent(h, COLLISION_TOP_PERCENT);
        if (top - mesh_top).abs() as f32 > limit {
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
