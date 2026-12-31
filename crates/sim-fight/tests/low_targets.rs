//! A strike aimed at a low body comes down to it: every melee weapon's chain against a rat, from
//! touching it to a step away, whichever way the rat faces.

mod host;

use host::Host;
use sim_fight::{Capsule, Event, Kit, MoveRef, Press, SWEEP_STEPS, stoop, sweep};

/// The middle of a rat above the ground, and how near a step brings the feet to one, in metres.
const MIDDLE: f32 = 0.15;
const STOP: f32 = 0.65;

/// The trunk and head of a 30 cm rat `away` metres ahead (its measured hurt volumes), facing the
/// fighter (1) or away (-1).
fn rat(away: f32, facing: f32) -> [Capsule; 3] {
    [
        ([0.186, 0.017], [0.184, 0.100], 0.111),
        ([0.184, 0.100], [0.175, 0.225], 0.079),
        ([0.175, 0.225], [0.185, 0.354], 0.071),
    ]
    .map(|(a, b, r)| Capsule {
        a: [0.0, a[0], -away + facing * a[1]],
        b: [0.0, b[0], -away + facing * b[1]],
        r,
    })
}

/// Every melee kit, and the sword with the sampled take the world plays.
fn kits() -> Vec<(String, Kit)> {
    let rules = host::rules();
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/fight/weapons");
    let mut kits: Vec<_> = std::fs::read_dir(directory)
        .expect("the weapons list")
        .map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let name = name.strip_suffix(".json").expect("a weapon file");
            (name.to_owned(), rules.kit(name, "warden", false).unwrap())
        })
        .filter(|(_, kit)| !kit.weapon.ranged)
        .collect();
    kits.sort_by(|a, b| a.0.cmp(&b.0));
    let mut sampled = rules.kit("sword", "warden", true).unwrap();
    sim_fight::clip::equip_sword(&mut sampled);
    kits.push(("sampled sword".to_owned(), sampled));
    kits
}

/// Which strikes of a held chain touch a rat `away` metres ahead, whichever way it faces.
fn touched(kit: &Kit, away: f32) -> [bool; 3] {
    let mut hits = [[false; 2]; 3];
    let mut host = Host::new(kit.clone());
    for tick in 0..260 {
        let before = host.log.len();
        host.step(if tick == 0 { &[Press::BasicDown] } else { &[] });
        let events = host.log[before..].to_vec();
        for (_, event) in events {
            match event {
                Event::Began { mv, .. } => {
                    host.feet = [0.0; 3];
                    let strike = kit.mv(mv).unwrap();
                    let degrees = stoop::toward(kit, strike, away, MIDDLE, STOP);
                    host.fighter.set_dip(degrees);
                }
                Event::Cut {
                    mv: MoveRef::Chain(index),
                    thick,
                    ..
                } => {
                    // The rat stands in the step's way.
                    let mut stand = host.stand();
                    stand.feet[2] = stand.feet[2].max(-(away - STOP).max(0.0));
                    for sample in 1..=SWEEP_STEPS {
                        let lines = host.fighter.limb_lines(kit, &stand, sample).unwrap();
                        for (hit, facing) in hits[usize::from(index)].iter_mut().zip([1.0, -1.0]) {
                            let body = rat(away, facing);
                            *hit |= lines
                                .iter()
                                .any(|&line| sweep::touch(line, &body, thick).is_some());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    hits.map(|ways| ways == [true; 2])
}

#[test]
fn every_strike_aimed_at_a_rat_reaches_it() {
    let mut missed = Vec::new();
    for (name, kit) in kits() {
        for cm in (40..=120_u8).step_by(10) {
            let hits = touched(&kit, f32::from(cm) / 100.0);
            // At the very toes a long stab may pass over it, but never the whole chain.
            let enough = if cm < 60 {
                hits.contains(&true)
            } else {
                hits == [true; 3]
            };
            if !enough {
                missed.push(format!("{name} at {cm} cm: {hits:?}"));
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The body comes down through its knees: the feet of a crouching strike stay where the upright
/// one has them, and the hips drop.
#[test]
fn a_steep_strike_crouches_over_planted_feet() {
    let kit = host::rules().kit("dagger", "warden", false).unwrap();
    let mut upright = Host::new(kit.clone());
    let mut low = Host::new(kit.clone());
    for host in [&mut upright, &mut low] {
        host.step(&[Press::BasicDown]);
        host.fighter.set_dip(0.0);
    }
    let stab = kit.mv(MoveRef::Chain(0)).unwrap();
    let degrees = stoop::toward(&kit, stab, 0.6, MIDDLE, STOP);
    low.fighter.set_dip(degrees);
    let mut dropped: f32 = 0.0;
    // Until the next strike of the held chain blends in.
    for _ in 0..17 {
        for host in [&mut upright, &mut low] {
            host.step(&[]);
        }
        let [plain, bent] = [&upright, &low].map(|host| host.fighter.parts(&kit, &host.stand()));
        for foot in [7, 9] {
            let (a, b) = (plain.capsules[foot].b, bent.capsules[foot].b);
            let slid = (a[0] - b[0]).hypot(a[2] - b[2]);
            let lifted = b[1] - a[1];
            assert!(
                slid < 0.01 && lifted < 0.06,
                "{slid} m along, {lifted} m up"
            );
        }
        dropped = dropped.max(plain.capsules[1].a[1] - bent.capsules[1].a[1]);
    }
    assert!(dropped > 0.2, "the hips came down {dropped} m");
}
