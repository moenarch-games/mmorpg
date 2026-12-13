//! Prints what the fight rules give for the repository's data, as JSON, in the shape the
//! approved demo's own dump has (#1904): every kit's move timings and reaches, the skeleton at
//! every tick of every motion, and scripted fights tick by tick. Held against that dump, it
//! shows the two play alike. The kits are the demo's ten (#1908), each under its weapon's name,
//! with `+shield` when it carries one.
//!
//! ```sh
//! cargo run -p sim-fight --example parity > rust.json
//! ```
//!
//! The demo's side is the lab's `parity.mjs`, and `parity-compare.mjs` holds the two together.
//! The weapon's tip is compared from the feet, since where the body is belongs to the host. In
//! the `run` and `placed` scripts the pose also depends on when the host tells the fighter of
//! its own movement, which this test host does one tick after the demo: those two traces are
//! listed, not held.

#[path = "../tests/host/mod.rs"]
mod host;

use host::{Host, KITS};
use serde_json::{Value, json};
use sim_fight::fighter::Queued;
use sim_fight::figure::{self, REFERENCE_HEIGHT};
use sim_fight::{Event, Kit, Move, MoveRef, Press, Refusal, Stand};

fn label(named: MoveRef) -> String {
    match named {
        MoveRef::Chain(step) => format!("chain{step}"),
        MoveRef::Running => "running".to_owned(),
        MoveRef::Backing => "backing".to_owned(),
        MoveRef::Airborne => "airborne".to_owned(),
        MoveRef::Charged(tier) => format!("charged{tier}"),
        MoveRef::Slot { slot, empowered } => {
            format!("slot{slot}{}", if empowered { "e" } else { "" })
        }
    }
}

fn timing(mv: &Move) -> Value {
    let motion = &mv.motion;
    let or_none = |tick: Option<u16>| tick.map_or(-1, i32::from);
    json!([
        motion.name,
        motion.ticks,
        or_none(motion.cut.map(|cut| cut.from)),
        or_none(motion.cut.map(|cut| cut.to)),
        or_none(motion.release),
        mv.recovery,
        mv.hold,
    ])
}

/// The skeleton at every whole tick of `mv`'s motion, on a body at rest at the origin.
fn poses(kit: &Kit, mv: &Move) -> Value {
    let stand = Stand::new([0.0; 3], [0.0, -1.0], REFERENCE_HEIGHT);
    (0..=mv.motion.ticks)
        .map(|tick| {
            let pose = mv.motion.pose(&kit.stance, f32::from(tick));
            let parts = figure::parts(&pose, &stand, &kit.weapon.gear);
            let mut row = vec![
                parts.hand,
                parts.off,
                parts.weapon[0],
                parts.weapon[1],
                parts.muzzle,
                parts.off_arm[0],
                parts.off_arm[1],
            ];
            row.extend(
                parts
                    .capsules
                    .iter()
                    .flat_map(|capsule| [capsule.a, capsule.b]),
            );
            row.extend(parts.weapon2.into_iter().flatten());
            json!(row.concat())
        })
        .collect()
}

enum Do {
    Tap,
    BasicDown,
    BasicUp,
    HeavyDown,
    HeavyUp,
    /// A slot pressed and let go within the tick.
    Slot(u8),
    SlotDown(u8),
    SlotUp(u8),
    Roll,
    Jump,
    Keys(f32, f32),
}

struct Script {
    name: &'static str,
    ticks: u32,
    steps: &'static [(u32, Do)],
    hasted: bool,
    opening: u16,
}

const fn script(name: &'static str, ticks: u32, steps: &'static [(u32, Do)]) -> Script {
    Script {
        name,
        ticks,
        steps,
        hasted: false,
        opening: 0,
    }
}

const SCRIPTS: [Script; 10] = [
    script("chain", 320, &[(0, Do::Tap), (30, Do::Tap), (90, Do::Tap)]),
    script("held", 400, &[(0, Do::BasicDown), (240, Do::BasicUp)]),
    script(
        "charge",
        620,
        &[
            (0, Do::HeavyDown),
            (30, Do::HeavyUp),
            (40, Do::HeavyDown),
            (80, Do::HeavyUp),
            (250, Do::HeavyDown),
            (350, Do::HeavyUp),
            (440, Do::Tap),
            (442, Do::HeavyDown),
            (476, Do::HeavyUp),
        ],
    ),
    script(
        "slot",
        330,
        &[(0, Do::Tap), (12, Do::Slot(0)), (160, Do::Slot(1))],
    ),
    script(
        "placed",
        260,
        &[
            (0, Do::SlotDown(2)),
            (5, Do::HeavyDown),
            (8, Do::SlotUp(2)),
            (20, Do::SlotDown(2)),
            (30, Do::SlotUp(2)),
            (40, Do::Tap),
            (150, Do::SlotDown(2)),
        ],
    ),
    script("roll", 300, &[(0, Do::Tap), (3, Do::Roll), (150, Do::Tap)]),
    script("air", 150, &[(0, Do::Jump), (5, Do::Tap)]),
    script(
        "run",
        300,
        &[
            (0, Do::Keys(0.0, 1.0)),
            (20, Do::Tap),
            (21, Do::Keys(0.0, 0.0)),
            (150, Do::Keys(0.0, -1.0)),
            (165, Do::Tap),
            (166, Do::Keys(0.0, 0.0)),
        ],
    ),
    Script {
        hasted: true,
        ..script("haste", 250, &[(0, Do::Tap), (30, Do::Tap), (90, Do::Tap)])
    },
    Script {
        opening: 50,
        ..script("empowered", 250, &[(0, Do::Slot(1)), (100, Do::Slot(0))])
    },
];

/// One scripted fight: what happened in each tick, the fighter's state after it, and where
/// the weapon's tip was from the feet.
fn play(kit: &Kit, script: &Script) -> Value {
    let mut host = Host::new(kit.clone());
    host.hasted = script.hasted;
    host.fighter.opening = script.opening;
    let (mut states, mut trace) = (Vec::new(), Vec::new());
    for tick in 0..script.ticks {
        let mut presses = Vec::new();
        for (_, step) in script.steps.iter().filter(|(at, _)| *at == tick) {
            let up = |slot: u8| Press::SlotUp {
                slot,
                ground: host.ahead(),
            };
            match *step {
                Do::Tap => presses.extend([Press::BasicDown, Press::BasicUp]),
                Do::BasicDown => presses.push(Press::BasicDown),
                Do::BasicUp => presses.push(Press::BasicUp),
                Do::HeavyDown => presses.push(Press::HeavyDown),
                Do::HeavyUp => presses.push(Press::HeavyUp),
                Do::Slot(slot) => presses.extend([Press::SlotDown(slot), up(slot)]),
                Do::SlotDown(slot) => presses.push(Press::SlotDown(slot)),
                Do::SlotUp(slot) => presses.push(up(slot)),
                Do::Roll => presses.push(Press::Roll),
                Do::Jump => presses.push(Press::Jump),
                Do::Keys(right, forward) => host.keys = [right, forward],
            }
        }
        host.step(&presses);
        let fighter = &host.fighter;
        let act = fighter.doing(kit).map_or_else(
            || "-".to_owned(),
            |(mv, at)| format!("{}@{at}", mv.motion.name),
        );
        let ring = fighter
            .ring
            .map_or_else(|| "-".to_owned(), |slot| slot.to_string());
        let queued = match fighter.queued {
            None => "-",
            Some(Queued::Basic) => "basic",
            Some(Queued::Release) => "release",
            Some(Queued::Slot { .. }) => "slot",
            Some(Queued::Roll) => "roll",
        };
        states.push(format!(
            "{act}|{}|{}|{}|{}|{}|{ring}|{queued}|{}",
            fighter.recovery,
            fighter.lock,
            fighter.chain,
            fighter.chain_window,
            fighter.charge,
            fighter.opening,
        ));
        let tip = fighter.parts(kit, &host.stand()).weapon[1];
        trace.push([
            tip[0] - host.feet[0],
            tip[1] - host.feet[1],
            tip[2] - host.feet[2],
        ]);
    }
    let events: Vec<Value> = host
        .log
        .iter()
        .map(|&(tick, event)| match event {
            Event::Began { mv, .. } => {
                let why = match mv {
                    MoveRef::Chain(step) => format!("chain {} of 3", step + 1),
                    MoveRef::Running => "running forward".to_owned(),
                    MoveRef::Backing => "backing off".to_owned(),
                    MoveRef::Airborne => "in the air".to_owned(),
                    MoveRef::Charged(_) => "charged".to_owned(),
                    MoveRef::Slot { empowered, .. } => {
                        if empowered { "empowered" } else { "" }.to_owned()
                    }
                };
                let motion = &kit.mv(mv).expect("the kit's move").motion.name;
                json!([tick, "began", motion, why])
            }
            Event::Released { mv, .. } => {
                json!([
                    tick,
                    "release",
                    kit.mv(mv).expect("the kit's move").motion.name
                ])
            }
            Event::Cut { .. } => json!([tick, "cut"]),
            Event::RollGranted => json!([tick, "roll"]),
            Event::JumpGranted => json!([tick, "jump"]),
            Event::Refused { why, .. } => json!([
                tick,
                "refused",
                match why {
                    Refusal::NotReady => "Not ready",
                    Refusal::NotEnoughBar => "Not enough",
                    Refusal::NoLanding => "No landing",
                }
            ]),
        })
        .collect();
    json!({ "events": events, "states": states, "trace": trace })
}

fn main() {
    let rules = host::rules();
    let mut out = serde_json::Map::new();
    for (weapon, class, shield) in KITS {
        let kit = rules.kit(weapon, class, shield).expect("the demo's kit");
        let mut moves = serde_json::Map::new();
        let mut reach = serde_json::Map::new();
        let mut skeleton = serde_json::Map::new();
        for (named, mv) in kit.moves() {
            moves.insert(label(named), timing(mv));
            reach.insert(label(named), json!(mv.reach));
            skeleton.insert(label(named), poses(&kit, mv));
        }
        reach.insert("kit".to_owned(), json!(kit.reach));
        let timelines: serde_json::Map<String, Value> = SCRIPTS
            .iter()
            .map(|script| (script.name.to_owned(), play(&kit, script)))
            .collect();
        out.insert(
            host::kit_label(weapon, shield),
            json!({
                "moves": moves,
                "reach": reach,
                "poses": skeleton,
                "timelines": timelines,
            }),
        );
    }
    println!("{}", Value::Object(out));
}
