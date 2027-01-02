//! A strike aimed at a low body comes down to it: every melee weapon's chain against a rat, from
//! touching it to a step away, whichever way the rat faces.

mod host;

use host::Host;
use sim_fight::{Capsule, Event, Kit, MoveRef, Press, SWEEP_STEPS, stoop, sweep};

/// The middle of a rat above the ground, and how near a step brings the feet to one, in metres.
const MIDDLE: f32 = 0.15;
const STOP: f32 = 0.65;

/// A rat `ahead` metres away, as a strike aims at it.
fn mark(ahead: f32) -> stoop::Mark {
    stoop::Mark {
        ahead,
        heights: [MIDDLE, MIDDLE * 1.4],
        stop: STOP,
    }
}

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

/// The trunk, ears and feet of a cave bat whose middle is `height` metres up and `away` metres
/// ahead (its measured hurt volumes, without the thin wings), facing the fighter (1) or away (-1).
fn bat(away: f32, height: f32, facing: f32) -> Vec<Capsule> {
    [
        ([-0.05, 0.06], [-0.01, 0.12], 0.04),
        ([-0.01, 0.12], [-0.01, 0.18], 0.03),
        ([-0.10, 0.0], [-0.15, -0.06], 0.02),
    ]
    .map(|(a, b, r)| Capsule {
        a: [0.0, height + a[0], -away + facing * a[1]],
        b: [0.0, height + b[0], -away + facing * b[1]],
        r,
    })
    .to_vec()
}

/// How a player gets each move: the keys it holds and what it presses at which tick.
fn plays() -> [(&'static str, bool, Vec<(u32, Press)>); 4] {
    [
        ("chain", false, vec![(0, Press::BasicDown)]),
        (
            "running",
            true,
            vec![(20, Press::BasicDown), (21, Press::BasicUp)],
        ),
        (
            "charge",
            false,
            vec![(0, Press::HeavyDown), (60, Press::HeavyUp)],
        ),
        (
            "full charge",
            false,
            vec![(0, Press::HeavyDown), (130, Press::HeavyUp)],
        ),
    ]
}

/// Every blow of `play` and whether it touches `body` as the zone aims it at `mark`, whichever way
/// the body faces.
fn blows(
    kit: &Kit,
    (_, runs, presses): &(&'static str, bool, Vec<(u32, Press)>),
    mark: stoop::Mark,
    body: impl Fn(f32) -> Vec<Capsule>,
) -> Vec<(MoveRef, bool)> {
    let bodies = [1.0, -1.0].map(body);
    let mut blows: Vec<(MoveRef, [bool; 2])> = Vec::new();
    let mut host = Host::new(kit.clone());
    for tick in 0..260 {
        host.keys = [0.0, f32::from(u8::from(*runs && tick < 20))];
        let now: Vec<_> = presses
            .iter()
            .filter(|(at, _)| *at == tick)
            .map(|one| one.1)
            .collect();
        let before = host.log.len();
        host.step(&now);
        for (_, event) in host.log[before..].to_vec() {
            match event {
                // Each blow of a chain starts as far from the body as the first.
                Event::Began { mv, .. }
                    if kit.mv(mv).is_some_and(|one| one.motion.cut.is_some()) =>
                {
                    host.feet = [0.0; 3];
                    let degrees = stoop::toward(kit, kit.mv(mv).unwrap(), &mark, 0.0);
                    host.fighter.set_dip(degrees);
                    blows.push((mv, [false; 2]));
                }
                Event::Cut { thick, .. } => {
                    // The body stands in the step's way.
                    let mut stand = host.stand();
                    stand.feet[2] = stand.feet[2].max(-(mark.ahead - mark.stop).max(0.0));
                    for sample in 1..=SWEEP_STEPS {
                        let lines = host.fighter.limb_lines(kit, &stand, sample).unwrap();
                        let (_, hits) = blows.last_mut().unwrap();
                        for (hit, body) in hits.iter_mut().zip(&bodies) {
                            *hit |= lines
                                .iter()
                                .any(|&line| sweep::touch(line, body, thick).is_some());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    blows.truncate(if presses.len() == 1 { 3 } else { 1 });
    blows
        .into_iter()
        .map(|(mv, hits)| (mv, hits == [true; 2]))
        .collect()
}

/// What `kit` misses of a body `ahead` metres away, by name of the play.
fn missed(kit: &Kit, mark: stoop::Mark, body: impl Fn(f32) -> Vec<Capsule> + Copy) -> Vec<String> {
    let mut missed = Vec::new();
    for play in plays() {
        let blows = blows(kit, &play, mark, body);
        assert_eq!(
            blows.len(),
            if play.0 == "chain" { 3 } else { 1 },
            "{}",
            play.0
        );
        for (mv, hit) in blows {
            if !hit {
                missed.push(format!("{} {mv:?}", play.0));
            }
        }
    }
    missed
}

/// Rats stand 55 to 70 cm off in a fight (#2153), and a blow starts from up to a step away.
#[test]
fn every_strike_aimed_at_a_rat_reaches_it() {
    let mut all = Vec::new();
    for (name, kit) in kits() {
        for cm in [55_u8, 60, 65, 70, 80, 90, 100, 120] {
            let away = f32::from(cm) / 100.0;
            for miss in missed(&kit, mark(away), |facing| rat(away, facing).to_vec()) {
                // A whirl with a short blade passes over what touches its toes.
                if cm > 55 || !(name.starts_with("dagger") && miss.starts_with("full charge")) {
                    all.push(format!("{name} at {cm} cm: {miss}"));
                }
            }
        }
    }
    assert!(all.is_empty(), "{all:#?}");
}

/// A bat on its way down to the chest, 1.7 m up, is met by every blow of the melee weapons the
/// classes start with: the body leans back and the arm rises. Where it hovers, 2.6 m up, is over
/// a sword's reach, and once at the chest it is inside most swings.
#[test]
fn every_strike_of_the_first_weapons_aimed_at_a_low_bat_reaches_it() {
    let mut all = Vec::new();
    for (name, kit) in kits() {
        let distances: &[u8] = match name.as_str() {
            "sampled sword" | "mace" | "staff" => &[70, 85, 100],
            "daggers" => &[70, 85],
            _ => continue,
        };
        for &cm in distances {
            let (away, up) = (f32::from(cm) / 100.0, 1.7);
            let mark = stoop::Mark {
                ahead: away,
                heights: [up, up + 0.02],
                stop: STOP,
            };
            for miss in missed(&kit, mark, |facing| bat(away, up, facing)) {
                all.push(format!("{name} at {cm} cm: {miss}"));
            }
        }
    }
    assert!(all.is_empty(), "{all:#?}");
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
    let degrees = stoop::toward(&kit, stab, &mark(0.6), 0.0);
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
