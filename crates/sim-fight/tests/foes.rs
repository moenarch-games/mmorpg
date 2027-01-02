//! A heavy foe between two interruptions (#2145, Atlas 5.2.i2145), on the repository's own data.

mod host;

use sim_fight::{Foe, FoeFacts, FoeKind, Foes, Weight};

fn kind(name: &str) -> FoeKind {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/fight/foes.json");
    let text = std::fs::read_to_string(path).unwrap();
    let foes = Foes::from_json(&host::rules(), &text).unwrap();
    foes.get(name).unwrap().clone()
}

fn tick(foe: &mut Foe, kind: &FoeKind, stunned: bool) {
    let facts = FoeFacts {
        stand: Foe::stand(kind, [0.0; 3], [0.0, 1.0]),
        stunned,
        held: false,
    };
    foe.tick(kind, &facts, &mut Vec::new());
}

/// A humanoid's cuts and a beast's lunge alike, whether or not they touched anything.
#[test]
fn a_foe_is_braced_until_it_carried_an_attack_through() {
    let wolf = FoeKind {
        shrugs_light_hits: true,
        ..kind("wolf")
    };
    for kind in [kind("brute"), wolf] {
        for (index, attack) in (0..).zip(&kind.attacks) {
            let mut foe = Foe::default();
            assert!(!foe.shrugs(&kind, Weight::Finisher));
            foe.on_interrupted(&kind);
            foe.begin(&kind, index, &Foe::stand(&kind, [0.0; 3], [0.0, 1.0]));
            for _ in 1..attack.carried_through() {
                tick(&mut foe, &kind, false);
                assert!(foe.shrugs(&kind, Weight::Finisher), "{}", attack.name);
                assert!(!foe.shrugs(&kind, Weight::Full), "{}", attack.name);
            }
            // Ended on the last tick of its blow, it was not carried through.
            let mut ended = foe;
            tick(&mut ended, &kind, true);
            assert!(ended.braced && ended.act.is_none(), "{}", attack.name);
            tick(&mut foe, &kind, false);
            assert!(!foe.shrugs(&kind, Weight::Finisher), "{}", attack.name);
            assert!(foe.shrugs(&kind, Weight::Light), "{}", attack.name);
        }
    }
}

#[test]
fn death_ends_the_bracing_and_only_a_heavy_foe_braces() {
    let (brute, bandit) = (kind("brute"), kind("bandit"));
    let mut foe = Foe::default();
    foe.on_interrupted(&brute);
    foe.on_death();
    assert!(!foe.braced);
    let mut foe = Foe::default();
    foe.on_interrupted(&bandit);
    assert_eq!(foe, Foe::default());
    assert!(!foe.shrugs(&bandit, Weight::Light));
}
