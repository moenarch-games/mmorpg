//! The fight rules on the repository's own data: the weapon stays in its hand, times round as
//! the data's pace says, and a press commits.

mod host;

use host::{Host, KITS};
use sim_fight::figure::{self, GearKind, REFERENCE_HEIGHT};
use sim_fight::{
    Capsule, Event, Fighter, Kit, MoveRef, Press, Rules, SWEEP_STEPS, Stand, V, sweep, ticks,
};

fn kits() -> Vec<Kit> {
    let rules = host::rules();
    KITS.iter()
        .map(|&(weapon, class, shield)| rules.kit(weapon, class, shield).expect("the kit"))
        .collect()
}

fn apart(a: V, b: V) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

const TAP: [Press; 2] = [Press::BasicDown, Press::BasicUp];

/// The ticks at which moves began, and which.
fn begun(host: &Host) -> Vec<(u32, MoveRef)> {
    host.log
        .iter()
        .filter_map(|&(tick, event)| match event {
            Event::Began { mv, .. } => Some((tick, mv)),
            _ => None,
        })
        .collect()
}

#[test]
fn milliseconds_round_to_ticks_at_the_pace() {
    // 60 Hz, as written.
    assert_eq!(ticks(1000, 100), 60);
    assert_eq!(ticks(100, 100), 6);
    assert_eq!(ticks(0, 100), 0);
    // A half rounds up: 25 ms is a tick and a half.
    assert_eq!(ticks(25, 100), 2);
    assert_eq!(ticks(24, 100), 1);
    // The data's pace stretches every time: 400 ms at 170 % is 40.8 ticks.
    assert_eq!(ticks(400, 170), 41);
    assert_eq!(ticks(100, 170), 10);
    assert_eq!(ticks(190, 170), 19);
    assert_eq!(ticks(700, 170), 71);
    assert_eq!(ticks(300, 170), 31);
}

#[test]
fn every_file_compiles_and_an_unknown_key_is_refused() {
    let rules = host::rules();
    assert!(rules.kit("sword", "nobody", false).is_err());

    let tuning = r#"{"version":1,"aim":{"magnet_degrees":5,"sticky_degrees":14,"range_cm":3000},
        "bar":{"gain_percent":6,"opening_gain_percent":10},"opening":{"window_ms":1000},
        "chain":{"window_ms":700},"feel":{"pace_percent":100,"windup_turn_degrees_per_second":150,
        "cut_turn_degrees_per_second":30,"strike_move_percent":15,"air_control_percent":15}}"#;
    let motions = r#"{"version":1,"stances":{},"motions":{}}"#;
    assert!(Rules::from_json(tuning, motions, &[], &[]).is_ok());
    let misspelt = tuning.replace("gain_percent\":6", "gain_precent\":6");
    let error = Rules::from_json(&misspelt, motions, &[], &[]).expect_err("an unknown key");
    assert!(error.contains("gain_precent"), "{error}");
}

#[test]
fn a_weapon_changes_its_class_slots_and_keeps_the_rest() {
    let rules = host::rules();
    let sword = rules.kit("sword", "warden", true).unwrap();
    let staff = rules.kit("staff", "warden", false).unwrap();
    assert_eq!(sword.slots[0].plain.ability.as_deref(), Some("shield-bash"));
    assert_eq!(staff.slots[0].plain.ability.as_deref(), Some("pole-jab"));
    assert_eq!(staff.slots[0].plain.motion.name, "staff-butt");
    let stronger = staff.slots[0]
        .empowered
        .as_ref()
        .expect("its stronger version");
    assert_eq!(stronger.ability.as_deref(), Some("pole-slam"));
    // The staff changes only the second slot's motion: the ability, cost and the stronger
    // version's own motion stay the class's.
    assert_eq!(
        staff.slots[1].plain.ability.as_deref(),
        Some("heroic-strike")
    );
    assert_eq!(staff.slots[1].plain.motion.name, "staff-slam");
    assert_eq!(staff.slots[1].cost, sword.slots[1].cost);
    assert_eq!(
        staff.slots[1].empowered.as_ref().unwrap().motion.name,
        "sword-slam"
    );
    assert_eq!(staff.slots[2], sword.slots[2]);
    assert!(sword.weapon.gear.shield && !staff.weapon.gear.shield);
}

/// A one-handed weapon keeps the class's Shield Bash with a shield on the off arm and bashes
/// with its own blow without one (#1908); what a weapon changes unmarked holds either way.
#[test]
fn a_one_handed_weapon_bashes_with_its_own_blow_only_without_a_shield() {
    let rules = host::rules();
    let bash = |weapon: &str, shield: bool| {
        let kit = rules.kit(weapon, "warden", shield).unwrap();
        assert_eq!(kit.weapon.gear.shield, shield);
        assert!(kit.weapon.takes_shield(), "{weapon}");
        let slot = &kit.slots[0];
        [
            slot.plain.ability.clone().unwrap(),
            slot.empowered.as_ref().unwrap().ability.clone().unwrap(),
            slot.plain.motion.name.clone(),
            kit.slots[1].plain.motion.name.clone(),
        ]
    };
    for (weapon, own, second) in [
        (
            "sword",
            ["pommel-strike", "pommel-smash", "greatsword-pommel"],
            "sword-chop",
        ),
        ("mace", ["ram", "crushing-ram", "mace-ram"], "mace-smash"),
        ("dagger", ["gouge", "cripple", "dagger-stab"], "knife-rip"),
    ] {
        assert_eq!(
            bash(weapon, true),
            ["shield-bash", "shield-slam", "shield-bash", second],
            "{weapon} with a shield"
        );
        assert_eq!(
            bash(weapon, false),
            [own[0], own[1], own[2], second],
            "{weapon} alone"
        );
    }
    for weapon in ["bow", "wand", "staff", "greatsword", "daggers", "axes"] {
        let kit = rules.kit(weapon, "warden", false).unwrap();
        assert!(!kit.weapon.takes_shield(), "{weapon}");
    }
}

/// Empty hands are a body without a move: no press begins anything, and it still rolls.
#[test]
fn empty_hands_have_a_body_and_no_move() {
    let kit = host::rules().unarmed_kit();
    assert_eq!(kit.moves().count(), 0);
    assert_eq!(kit.weapon.gear.kind, GearKind::None);
    assert!(!kit.weapon.takes_shield());
    let mut host = Host::new(kit);
    host.step(&TAP);
    host.step(&[Press::HeavyDown]);
    for _ in 0..40 {
        host.step(&[]);
    }
    host.step(&[Press::HeavyUp, Press::SlotDown(0)]);
    host.step(&[Press::Roll]);
    assert!(begun(&host).is_empty());
    assert!(
        host.log
            .iter()
            .any(|&(_, event)| event == Event::RollGranted)
    );
    let parts = host.fighter.parts(&host.kit, &host.stand());
    assert_eq!(parts.weapon[0], parts.weapon[1], "no weapon line");
    assert_eq!(parts.weapon2, None);
}

/// The weapon is fixed in its hand: through every tick of every motion of every kit, its base
/// lies its butt's length behind the main hand, its tip its length ahead, and a second weapon
/// starts in the off hand. A bow's stave runs through the off hand.
#[test]
fn the_weapon_stays_in_its_hand_through_every_motion() {
    let stand = Stand::new([3.0, 0.5, -2.0], [0.6, -0.8], 2.1);
    let scale = stand.height / REFERENCE_HEIGHT;
    let mut poses = 0;
    for kit in kits() {
        let gear = kit.weapon.gear;
        for (named, mv) in kit.moves() {
            for tick in 0..=mv.motion.ticks {
                let pose = mv.motion.pose(&kit.stance, f32::from(tick));
                let parts = figure::parts(&pose, &stand, &gear);
                let what = format!("{} {named:?} tick {tick}", kit.weapon_name);
                let [base, tip] = parts.weapon;
                if gear.kind == GearKind::Bow {
                    assert!(
                        (apart(base, parts.off) - gear.length / 2.0).abs() < 1e-4,
                        "{what}"
                    );
                    assert!(
                        (apart(tip, parts.off) - gear.length / 2.0).abs() < 1e-4,
                        "{what}"
                    );
                    assert_eq!(parts.muzzle, parts.off, "{what}");
                } else {
                    assert!(
                        (apart(base, parts.hand) - gear.butt * scale).abs() < 1e-4,
                        "{what}"
                    );
                    assert!(
                        (apart(base, tip) - gear.length * scale).abs() < 1e-4,
                        "{what}"
                    );
                    assert_eq!(parts.muzzle, tip, "{what}");
                }
                assert_eq!(parts.weapon2.is_some(), gear.dual, "{what}");
                if let Some([base, tip]) = parts.weapon2 {
                    assert_eq!(base, parts.off, "{what}");
                    assert!(
                        (apart(base, tip) - gear.length * scale).abs() < 1e-4,
                        "{what}"
                    );
                }
                poses += 1;
            }
        }
    }
    assert!(poses > 4000, "{poses}");
}

#[test]
fn each_cutting_move_reaches_ahead_and_a_ranged_kit_reaches_its_range() {
    for kit in kits() {
        for (named, mv) in kit.moves() {
            let cuts = mv.motion.cut.is_some();
            assert_eq!(mv.reach > 0.0, cuts, "{} {named:?}", kit.weapon_name);
            assert!(mv.reach < 6.0, "{} {named:?} {}", kit.weapon_name, mv.reach);
        }
        if kit.weapon.ranged {
            assert_eq!(kit.reach, kit.weapon.range);
        } else {
            assert!(kit.reach > 0.5 && kit.reach < 4.0, "{}", kit.reach);
        }
    }
}

#[test]
fn a_press_commits_until_the_cut_ends_and_the_chain_goes_on() {
    let mut host = Host::new(kits().remove(0));
    let cut = host.kit.weapon.chain[0].motion.cut.unwrap();
    host.step(&TAP);
    // A second press and a roll during the wind-up wait; the newer one takes the wait.
    host.step(&TAP);
    host.step(&[Press::Roll]);
    while host.ticks <= u32::from(cut.to) + 5 {
        host.step(&[]);
    }
    assert_eq!(
        begun(&host),
        [(0, MoveRef::Chain(0))],
        "only the first move"
    );
    let rolled: Vec<u32> = host
        .log
        .iter()
        .filter(|(_, event)| *event == Event::RollGranted)
        .map(|&(tick, _)| tick)
        .collect();
    assert_eq!(
        rolled,
        [u32::from(cut.to)],
        "the roll waits for the cut's end"
    );
    assert!(host.fighter.act.is_none(), "the roll drops the move");

    // Three presses, each as the last move recovers, walk the chain; a fourth starts it over.
    let mut host = Host::new(kits().remove(0));
    for _ in 0..4 {
        host.step(&TAP);
        while host.fighter.recovery > 0 {
            host.step(&[]);
        }
    }
    let steps: Vec<MoveRef> = begun(&host).into_iter().map(|(_, mv)| mv).collect();
    let chain = [0, 1, 2, 0].map(MoveRef::Chain);
    assert_eq!(steps, chain);
}

#[test]
fn a_slot_cuts_a_basic_recovery_short_but_not_its_commitment() {
    let mut host = Host::new(kits().remove(0));
    let cut = host.kit.weapon.chain[0].motion.cut.unwrap();
    let bar = host.bar;
    host.step(&TAP);
    let slot = [
        Press::SlotDown(0),
        Press::SlotUp {
            slot: 0,
            ground: host.ahead(),
        },
    ];
    host.step(&slot);
    while begun(&host).len() < 2 {
        host.step(&[]);
    }
    let named = MoveRef::Slot {
        slot: 0,
        empowered: false,
    };
    assert_eq!(begun(&host)[1], (u32::from(cut.to), named));
    assert!(
        host.kit.weapon.chain[0].recovery > cut.to,
        "still recovering"
    );
    assert_eq!(host.bar, bar - host.kit.slots[0].cost);
}

#[test]
fn hits_fill_the_bar_up_to_a_cap_per_use_and_a_finisher_opens_once() {
    let kit = kits().remove(0);
    let tuning = kit.tuning;
    let mut host = Host::new(kit);
    let token_of = |host: &Host| {
        let act = host.fighter.act.expect("a move in progress");
        act.token.expect("a weapon move's token")
    };
    host.step(&TAP);
    let first = token_of(&host);
    let kit = host.kit.clone();
    let gains: Vec<u16> = (0..9).map(|_| host.fighter.landed(&kit, first)).collect();
    assert_eq!(gains[0], tuning.gain_percent);
    assert_eq!(gains.iter().sum::<u16>(), 40, "{gains:?}");
    assert_eq!(host.fighter.opening, 0, "a plain hit opens nothing");

    // Walk to the finisher: its hit gives the opening gain and opens the window.
    while begun(&host).len() < 3 {
        let presses: &[Press] = if host.fighter.recovery == 0 {
            &TAP
        } else {
            &[]
        };
        host.step(presses);
    }
    let finisher = token_of(&host);
    assert_ne!(finisher, first);
    assert_eq!(
        host.fighter.landed(&kit, finisher),
        tuning.opening_gain_percent
    );
    assert_eq!(host.fighter.opening, tuning.opening);
    // The earlier use is spent, and still known: a shot in flight reports late.
    assert_eq!(host.fighter.landed(&kit, first), 0);

    // In the opening the slot is its stronger version, once.
    while host.fighter.lock > 0 || host.fighter.committed(&kit) {
        host.step(&[]);
    }
    let slot = [
        Press::SlotDown(1),
        Press::SlotUp {
            slot: 1,
            ground: host.ahead(),
        },
    ];
    host.step(&slot);
    let stronger = MoveRef::Slot {
        slot: 1,
        empowered: true,
    };
    assert_eq!(begun(&host).last().unwrap().1, stronger);
    assert_eq!(host.fighter.opening, 0);
}

#[test]
fn a_cut_strikes_each_unit_once_and_no_more_than_it_cleaves() {
    let kit = kits().remove(0);
    let cleave = usize::from(kit.weapon.chain[0].strike.unwrap().cleave);
    let mut host = Host::new(kit.clone());
    assert!(!host.fighter.may_strike(&kit, 7), "nothing cuts yet");
    host.step(&TAP);
    for unit in 0..cleave as u64 {
        assert!(host.fighter.may_strike(&kit, unit));
        host.fighter.struck(unit);
        assert!(!host.fighter.may_strike(&kit, unit), "once per motion");
    }
    assert!(!host.fighter.may_strike(&kit, 99), "the cleave is spent");
}

/// The host's part of a cut: on each tick the limb cuts, its lines at every sample are held
/// against a unit's capsules.
#[test]
fn a_cut_touches_a_body_within_its_reach_and_not_one_beyond() {
    let kit = kits().remove(0);
    let reach = kit.weapon.chain[0].reach;
    // A post of a body's size, straight ahead (the host faces -Z).
    let post = |ahead: f32| {
        [Capsule {
            a: [0.0, 0.3, -ahead],
            b: [0.0, 1.5, -ahead],
            r: 0.3,
        }]
    };
    let (near, far) = (post(reach - 0.1), post(reach + 0.6));
    let mut host = Host::new(kit.clone());
    host.step(&TAP);
    let (mut touched, mut samples) = (None, 0);
    while host.fighter.act.is_some() {
        if let Some(&(tick, Event::Cut { thick, .. })) = host.log.last()
            && tick + 1 == host.ticks
        {
            for sample in 1..=SWEEP_STEPS {
                let lines = host
                    .fighter
                    .limb_lines(&kit, &host.stand(), sample)
                    .expect("a cutting motion");
                assert_eq!(lines.len(), 1, "a sword is one line");
                samples += 1;
                assert_eq!(sweep::touch(lines[0], &far, thick), None);
                touched = touched.or(sweep::touch(lines[0], &near, thick));
            }
        }
        host.step(&[]);
    }
    let cut = kit.weapon.chain[0].motion.cut.unwrap();
    assert_eq!(
        samples,
        u32::from(cut.to - cut.from) * u32::from(SWEEP_STEPS)
    );
    let touch = touched.expect("the blade passes through the near post");
    let from_axis = (touch.point[0].powi(2) + (touch.point[2] + reach - 0.1).powi(2)).sqrt();
    assert!(
        (from_axis - 0.3).abs() < 1e-3,
        "on the post's surface: {touch:?}"
    );
}

#[test]
fn a_stun_ends_the_move_and_a_dead_fighter_presses_nothing() {
    let kit = kits().remove(0);
    let mut host = Host::new(kit.clone());
    host.step(&TAP);
    host.step(&[Press::Roll]);
    host.fighter.on_stunned();
    assert!(host.fighter.act.is_none() && host.fighter.queued.is_none());
    host.stunned = true;
    host.step(&TAP);
    assert_eq!(begun(&host).len(), 1, "a stunned fighter begins nothing");

    let mut fighter = Fighter::default();
    fighter.on_death();
    let standing = Fighter::default().channels(&kit, None);
    let mut events = Vec::new();
    for _ in 0..30 {
        let input = sim_fight::Input {
            presses: &TAP,
            ..Default::default()
        };
        fighter.tick(&kit, &input, &Default::default(), &mut events);
    }
    assert!(events.is_empty());
    let fallen = fighter.channels(&kit, None);
    assert!(
        fallen[figure::channel::TUMBLE] < -80.0,
        "it lies on its back"
    );
    assert_eq!(standing[figure::channel::TUMBLE], 0.0);
}

/// The frame of the sampled sword a fighter shows.
fn frame(host: &Host) -> Option<u16> {
    Some(host.fighter.clip_sample(&host.kit)?.frame)
}

/// The sampled strikes follow the look as the posed ones do: what the zone sweeps, what is drawn
/// and what is projected lean together, about the hips, over feet that stay planted.
#[test]
fn a_sampled_strike_leans_after_the_look() {
    let mut kit = host::rules().kit("sword", "warden", true).unwrap();
    sim_fight::clip::equip_sword(&mut kit);
    let mut level = Host::new(kit.clone());
    let mut low = Host::new(kit.clone());
    for host in [&mut level, &mut low] {
        host.step(&[Press::BasicDown]);
    }
    low.fighter.set_dip(45.0);
    let mut reached = [f32::INFINITY; 2];
    for tick in 1..20 {
        let [plain, leaning] = [&level, &low].map(|host| host.fighter.parts(&kit, &host.stand()));
        assert_eq!(leaning.capsules[7].b, plain.capsules[7].b, "the feet stay");
        for (reached, parts) in reached.iter_mut().zip([&plain, &leaning]) {
            *reached = reached.min(parts.weapon[1][1]);
        }
        let sample = low.fighter.clip_sample(&kit).unwrap();
        let drawn = sim_fight::clip::frame_parts(sample, &low.stand(), &kit.weapon.gear).unwrap();
        assert!(apart(drawn.weapon[1], leaning.weapon[1]) < 0.002, "{tick}");
        // The hand's drawn turn carries the blade along the line that strikes.
        let [x, y, z, w] = sim_fight::clip::turns(sample).unwrap()[8];
        let blade = [
            2.0 * (x * y - w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + w * x),
        ];
        let line: [f32; 3] = std::array::from_fn(|i| leaning.weapon[1][i] - leaning.hand[i]);
        let long = line.iter().map(|v| v * v).sum::<f32>().sqrt();
        let stand = low.stand();
        assert!(
            apart(stand.direction(blade), line.map(|v| v / long)) < 0.02,
            "{tick}: {blade:?} {line:?}"
        );
        level.step(&[]);
        low.step(&[]);
    }
    assert!(
        reached[1] < reached[0] - 0.3,
        "the tip comes down to low bodies: {reached:?}"
    );
}

#[test]
fn authored_sword_plays_one_take_and_tapping_exits_into_recovery() {
    let mut kit = host::rules().kit("sword", "warden", true).unwrap();
    sim_fight::clip::equip_sword(&mut kit);
    let mut held = Host::new(kit.clone());
    held.step(&[Press::BasicDown]);
    for tick in 1..180 {
        assert_eq!(frame(&held), Some(tick));
        let parts = held.fighter.parts(&kit, &held.stand());
        let swept = held
            .fighter
            .limb_lines(&kit, &held.stand(), SWEEP_STEPS)
            .unwrap();
        assert!(apart(swept[0][1], parts.weapon[1]) < 0.00001);
        held.step(&[]);
    }
    assert_eq!(
        begun(&held),
        [
            (0, MoveRef::Chain(0)),
            (26, MoveRef::Chain(1)),
            (58, MoveRef::Chain(2))
        ]
    );
    let mut tap = Host::new(kit);
    tap.step(&TAP);
    for _ in 1..27 {
        tap.step(&[]);
    }
    assert_eq!(frame(&tap), Some(182));
    for _ in 27..85 {
        tap.step(&[]);
    }
    assert_eq!(frame(&tap), Some(0));
    assert_eq!(begun(&tap).len(), 1);
}

/// The release of a button let go while dead never reaches the fighter.
#[test]
fn an_attack_held_at_death_does_not_go_on_after_the_revival() {
    let mut host = Host::new(kits().remove(0));
    host.step(&[Press::BasicDown]);
    host.fighter.on_death();
    host.fighter.revive();
    let before = begun(&host).len();
    for _ in 0..60 {
        host.step(&[]);
    }
    assert_eq!(begun(&host).len(), before);
}
