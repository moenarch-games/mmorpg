//! Prints what the fight rules give for the foes of the repository's data (#1916), as JSON, in
//! the shape of the approved demo's own dump of its enemies: each humanoid foe's attack timings
//! and skeleton at every tick, and scripted attacks on a fighter tick by tick, the wolf's
//! capsules among them. Held against that dump, it shows the two play alike.
//!
//! ```sh
//! cargo run -p sim-fight --example foe_parity > rust.json
//! ```
//!
//! The demo's side is `foe-parity.mjs` beside the lab (the lab itself is read only), and
//! `foe-parity-compare.mjs` holds the two together. Positions are compared from the foe's feet,
//! since where the body is belongs to the host; where the feet went is listed, not held.

#[path = "../tests/host/mod.rs"]
mod host;

use serde_json::{Value, json};
use sim_fight::figure::V;
use sim_fight::foe::{FoeAct, Way};
use sim_fight::{Foe, FoeEvent, FoeFacts, FoeKind, Foes, Stand};

fn foes(rules: &sim_fight::Rules) -> Foes {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/fight/foes.json");
    let text = std::fs::read_to_string(path).expect("content/fight/foes.json");
    Foes::from_json(rules, &text).expect("the foes compile")
}

fn from(point: V, feet: V) -> [f32; 3] {
    [point[0] - feet[0], point[1] - feet[1], point[2] - feet[2]]
}

/// The skeleton at every whole tick of each motion of `kind`, on a body at rest at the origin
/// facing -Z.
fn poses(kind: &FoeKind) -> Value {
    let stand = Foe::stand(kind, [0.0; 3], [0.0, -1.0]);
    let mut out = serde_json::Map::new();
    for (index, attack) in kind.attacks.iter().enumerate() {
        let Way::Motion(motion) = &attack.way else {
            continue;
        };
        let cut = motion.cut.expect("a foe's motion cuts");
        let rows: Vec<Value> = (0..=motion.ticks)
            .map(|tick| {
                let foe = Foe {
                    act: Some(FoeAct {
                        attack: u8::try_from(index).unwrap(),
                        tick,
                        from_pose: None,
                        struck: None,
                        ring: None,
                    }),
                    ..Foe::default()
                };
                let sim_fight::foe::FoeFigure::Humanoid(parts) = foe.figure(kind, &stand) else {
                    unreachable!("a motion is a humanoid's");
                };
                let mut row = vec![
                    parts.hand,
                    parts.off,
                    parts.weapon[0],
                    parts.weapon[1],
                    parts.muzzle,
                    parts.off_arm[0],
                    parts.off_arm[1],
                ];
                row.extend(parts.capsules.iter().flat_map(|c| [c.a, c.b]));
                json!(row.concat())
            })
            .collect();
        out.insert(
            motion.name.clone(),
            json!({ "timing": [motion.ticks, cut.from, cut.to], "poses": rows }),
        );
    }
    Value::Object(out)
}

/// The demo's scripts: one attack on a fighter of the first kit standing `distance` ahead.
const SCRIPTS: [(&str, &str, &str, f32); 7] = [
    ("bandit-swing-near", "bandit", "swing", 1.5),
    ("bandit-swing-far", "bandit", "swing", 2.6),
    ("brute-swing", "brute", "swing", 2.2),
    ("brute-smash-near", "brute", "smash", 2.2),
    ("brute-smash-ring", "brute", "smash", 4.0),
    ("wolf-bite-near", "wolf", "bite", 2.4),
    ("wolf-bite-far", "wolf", "bite", 4.5),
];

/// The demo's body radii: how near a body may stand ahead before a step is left out.
fn radius(kind: &str) -> f32 {
    match kind {
        "brute" => 0.5,
        "wolf" => 0.42,
        _ => 0.36,
    }
}

fn round(value: f32, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (f64::from(value) * scale).round() / scale
}

fn play(rules: &sim_fight::Rules, kind: &FoeKind, attack: &str, distance: f32) -> Value {
    let (weapon, class, shield) = host::KITS[0];
    let kit = rules.kit(weapon, class, shield).expect("the first kit");
    let target_stand = Stand::new([0.0, 0.0, -distance], [0.0, 1.0], 1.8);
    let target = sim_fight::Fighter::default().parts(&kit, &target_stand);
    let index = kind
        .attacks
        .iter()
        .position(|one| one.name == attack)
        .expect("the attack");
    let forward = [0.0, -1.0];
    let mut feet: V = [0.0; 3];
    let mut foe = Foe::default();
    foe.begin(
        kind,
        u8::try_from(index).unwrap(),
        &Foe::stand(kind, feet, forward),
    );
    let ticks = kind.attacks[index].ticks();
    let (mut events, mut states, mut trace, mut walked, mut bodies) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut happened = Vec::new();
    for n in 0..ticks {
        let apart = libm::hypotf(
            feet[0] - target_stand.feet[0],
            feet[2] - target_stand.feet[2],
        );
        let steer = foe.steer(kind);
        let stand = Foe::stand(kind, feet, forward);
        happened.clear();
        foe.tick(
            kind,
            &FoeFacts {
                stand,
                stunned: false,
                held: false,
            },
            &mut happened,
        );
        // The demo leaves a step out when the body ahead is near; a lunge goes on regardless.
        let lunging = matches!(kind.build, sim_fight::foe::Build::Wolf);
        if lunging || apart >= radius(&kind.name) + 0.36 + 0.25 {
            feet[2] -= steer.ahead;
        }
        let stand = Foe::stand(kind, feet, forward);
        let mut cut = false;
        for event in &happened {
            match *event {
                FoeEvent::Cut { thick } => {
                    cut = true;
                    for sample in 1..=sim_fight::SWEEP_STEPS {
                        let line = foe.limb_line(kind, &stand, sample).expect("a cut's line");
                        if !foe.may_strike() {
                            continue;
                        }
                        if let Some(touch) = sim_fight::sweep::touch(line, &target.capsules, thick)
                        {
                            foe.struck(1);
                            let at = from(touch.point, feet);
                            events.push(json!([
                                n,
                                "hit",
                                round(at[0], 3),
                                round(at[1], 3),
                                round(at[2], 3)
                            ]));
                        }
                    }
                }
                FoeEvent::Ring { centre, radius } => {
                    let off = libm::hypotf(
                        target_stand.feet[0] - centre[0],
                        target_stand.feet[2] - centre[2],
                    );
                    if foe.struck_unit().is_none() && off <= radius {
                        events.push(json!([n, "slam"]));
                    }
                    events.push(json!([n, "ring", round(centre[0], 3), round(centre[2], 3)]));
                }
                FoeEvent::Bite => {
                    let head = foe.head(kind, &stand).expect("a head");
                    if apart < 4.0
                        && sim_fight::sweep::touch([head.a, head.b], &target.capsules, head.r)
                            .is_some()
                    {
                        foe.struck(1);
                        events.push(json!([n, "bite"]));
                    }
                }
            }
        }
        if cut {
            events.insert(
                events
                    .iter()
                    .position(|event: &Value| event[0] == json!(n))
                    .unwrap_or(events.len()),
                json!([n, "cut"]),
            );
        }
        match foe.figure(kind, &stand) {
            wolf @ (sim_fight::foe::FoeFigure::Wolf(_)
            | sim_fight::foe::FoeFigure::SampledWolf(_)) => {
                let capsules = wolf.capsules();
                let busy = if foe.act.is_some() { "busy" } else { "-" };
                states.push(json!(format!("{busy}|{:.4}|{:.4}", foe.crouch, foe.lunge)));
                bodies.push(json!(
                    capsules
                        .iter()
                        .flat_map(|c| [from(c.a, feet), from(c.b, feet)])
                        .collect::<Vec<_>>()
                        .concat()
                ));
                trace.push(json!(from(capsules[1].b, feet)));
            }
            sim_fight::foe::FoeFigure::Humanoid(parts) => {
                states.push(json!(foe.doing(kind).map_or(
                    "-".to_owned(),
                    |(attack, tick)| {
                        let Way::Motion(motion) = &attack.way else {
                            unreachable!()
                        };
                        format!("{}@{tick}", motion.name)
                    }
                )));
                trace.push(json!(from(parts.weapon[1], feet)));
            }
        }
        walked.push(json!([feet[0], feet[2]]));
    }
    json!({ "events": events, "states": states, "trace": trace, "feet": walked, "bodies": bodies })
}

fn main() {
    let rules = host::rules();
    let foes = foes(&rules);
    let mut out = serde_json::Map::new();
    let mut kinds = serde_json::Map::new();
    for name in ["bandit", "brute"] {
        kinds.insert(name.to_owned(), poses(foes.get(name).expect("the foe")));
    }
    out.insert("foes".to_owned(), Value::Object(kinds));
    let scripts: serde_json::Map<String, Value> = SCRIPTS
        .iter()
        .map(|&(name, foe, attack, distance)| {
            let kind = foes.get(foe).expect("the foe");
            (name.to_owned(), play(&rules, kind, attack, distance))
        })
        .collect();
    out.insert("scripts".to_owned(), Value::Object(scripts));
    println!("{}", Value::Object(out));
}
