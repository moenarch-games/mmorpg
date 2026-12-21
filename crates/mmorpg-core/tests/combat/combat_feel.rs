//! Combat feel's authoritative half (#1764, Atlas 5.2.i1764): the ability queue window holds a
//! press made close to the end of the global cooldown or a cast and fires it the first tick it
//! may, and the basic strike's aim magnetism and reach tolerance strike a body the traced blade
//! only grazes past, never one farther than the tolerance and the turn allow.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CombatRules, CreatureBehaviour, CreatureTemplate, EntityRef, ErrorCode, ZoneAreas, ZoneCommand,
    ZoneContent, ZoneEvent, ZoneId, ZoneSimulation,
    ability::ids::{SINISTER_STRIKE, SMITE},
    explain::Step,
};
use support::arena::{self, GRAVEYARD, WOLF};

const SOUTH: u16 = 32_768;
/// A degree in yaw units.
const DEGREE: f64 = 65_536. / 360.;

/// A sturdy neutral wolf at `at` (centre XZ, units) and the spawn at the origin, fighting by
/// `rules`.
fn content(rules: CombatRules, at: [i32; 2]) -> Arc<ZoneContent> {
    let template = CreatureTemplate {
        behaviour: CreatureBehaviour::Neutral,
        ..arena::wolf(50_000, [1, 1])
    };
    Arc::new(
        ZoneContent::new(
            arena::ground(),
            ZoneAreas::default(),
            vec![template],
            vec![arena::spawn(1, WOLF, at)],
            Vec::new(),
            GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(Default::default())
        .unwrap()
        .with_combat_rules(rules)
        .unwrap(),
    )
}

struct Fighter {
    zone: ZoneSimulation,
    sequence: u32,
    ticks: u32,
}

impl Fighter {
    fn new(rules: CombatRules, class: u8, facing: u16, wolf: [i32; 2]) -> Self {
        let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content(rules, wolf)).unwrap();
        zone.add_player(1).unwrap();
        let mut fighter = Self {
            zone,
            sequence: 0,
            ticks: 0,
        };
        fighter.send(ZoneCommand::ChooseClass { class, sex: 0 });
        fighter.send(arena::stand(facing));
        fighter.tick();
        fighter
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn tick(&mut self) -> Vec<ZoneEvent> {
        self.ticks += 1;
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(1).unwrap().events
    }

    fn use_ability(&mut self, ability: mmorpg_core::AbilityId) {
        self.send(ZoneCommand::UseAbility {
            ability: ability.get(),
            target: Some(EntityRef::Creature(mmorpg_core::CreatureId::new(1))),
            facing: None,
        });
    }

    /// The ticks until `ability` next starts (its cast or its use), and every refusal on the
    /// way.
    fn until_started(
        &mut self,
        ability: mmorpg_core::AbilityId,
        limit: u32,
    ) -> (Option<u32>, Vec<ErrorCode>) {
        let mut refused = Vec::new();
        for tick in 1..=limit {
            for event in self.tick() {
                match event {
                    ZoneEvent::CastStarted {
                        source: EntityRef::Player(1),
                        ability: started,
                        ..
                    }
                    | ZoneEvent::AbilityUsed {
                        source: EntityRef::Player(1),
                        ability: started,
                        ..
                    } if started == ability => return (Some(tick), refused),
                    ZoneEvent::Error { code, .. } => refused.push(code),
                    _ => {}
                }
            }
        }
        (None, refused)
    }

    fn global_cooldown(&self) -> u16 {
        self.zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .global_cooldown
    }
}

fn queued(window_ms: u32) -> CombatRules {
    CombatRules {
        queue_window_ticks: u16::try_from(window_ms * 60 / 1_000).unwrap(),
        ..CombatRules::NONE
    }
}

#[test]
fn a_press_in_the_queue_window_fires_on_the_tick_the_global_cooldown_ends() {
    // A Rogue's Sinister Strikes on a wolf in reach: the second pressed while the global
    // cooldown has 10 ticks left.
    for (rules, held) in [(queued(400), true), (CombatRules::NONE, false)] {
        let mut rogue = Fighter::new(rules, 4, SOUTH, [0, -120]);
        rogue.use_ability(SINISTER_STRIKE);
        assert_eq!(rogue.until_started(SINISTER_STRIKE, 5).0, Some(1));
        while rogue.global_cooldown() > 10 {
            rogue.tick();
        }
        rogue.use_ability(SINISTER_STRIKE);
        let (started, refused) = rogue.until_started(SINISTER_STRIKE, 30);
        if held {
            // Ten ticks of cooldown run out over this tick and the next nine; the press fires
            // on the tick after, as one pressed then would.
            assert_eq!(started, Some(11), "{refused:?}");
            assert!(refused.is_empty(), "{refused:?}");
        } else {
            assert_eq!(started, None);
            assert_eq!(refused, [ErrorCode::NotReady]);
        }
    }
}

#[test]
fn the_sandbox_holds_a_press_in_the_shipped_queue_window() {
    // #1840: the combat sandbox fights by the tuning file's rules, so a press made with its
    // whole queue window of global cooldown left fires as the cooldown ends.
    let rules = mmorpg_greyhaven::sandbox::empty().combat_rules();
    let window = rules.queue_window_ticks;
    assert!(window > 0, "{rules:?}");
    let mut rogue = Fighter::new(rules, 4, SOUTH, [0, -120]);
    rogue.use_ability(SINISTER_STRIKE);
    assert_eq!(rogue.until_started(SINISTER_STRIKE, 5).0, Some(1));
    assert!(rogue.global_cooldown() > window);
    while rogue.global_cooldown() > window {
        rogue.tick();
    }
    rogue.use_ability(SINISTER_STRIKE);
    let (started, refused) = rogue.until_started(SINISTER_STRIKE, 120);
    assert_eq!(started, Some(u32::from(window) + 1), "{refused:?}");
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn a_press_outside_the_window_is_refused_and_the_latest_queued_press_wins() {
    let mut rogue = Fighter::new(queued(100), 4, SOUTH, [0, -120]);
    rogue.use_ability(SINISTER_STRIKE);
    rogue.until_started(SINISTER_STRIKE, 5);
    // Six ticks is the window: twenty left refuses at once.
    assert!(rogue.global_cooldown() > 20);
    rogue.use_ability(SINISTER_STRIKE);
    assert_eq!(
        rogue
            .tick()
            .iter()
            .filter(|e| matches!(
                e,
                ZoneEvent::Error {
                    code: ErrorCode::NotReady,
                    ..
                }
            ))
            .count(),
        1
    );
    while rogue.global_cooldown() > 4 {
        rogue.tick();
    }
    // Two presses inside it: one strike, no refusal.
    rogue.use_ability(SINISTER_STRIKE);
    rogue.use_ability(SINISTER_STRIKE);
    let (started, refused) = rogue.until_started(SINISTER_STRIKE, 10);
    assert_eq!(started, Some(5));
    assert!(refused.is_empty(), "{refused:?}");
    assert!(
        rogue.until_started(SINISTER_STRIKE, 3).0.is_none(),
        "the earlier press was replaced"
    );
}

#[test]
fn a_press_near_the_end_of_a_cast_starts_the_next_cast_as_it_completes() {
    // A Cleric's Smites (two seconds, no cost) on a wolf in range: one pressed with 12 ticks of
    // the first cast left, and without the window one pressed every tick until it starts.
    let cast = |zone: &ZoneSimulation| zone.snapshot_for_player(1).unwrap().viewer.cast;
    let mut starts = Vec::new();
    for rules in [queued(400), CombatRules::NONE] {
        let mut cleric = Fighter::new(rules, 5, SOUTH, [0, -800]);
        cleric.use_ability(SMITE);
        assert_eq!(cleric.until_started(SMITE, 5).0, Some(1));
        while cast(&cleric.zone).is_some_and(|cast| cast.total - cast.elapsed > 12) {
            cleric.tick();
        }
        let started = if rules == CombatRules::NONE {
            (1..=40).find(|_| {
                cleric.use_ability(SMITE);
                cleric.until_started(SMITE, 1).0.is_some()
            })
        } else {
            cleric.use_ability(SMITE);
            let (started, refused) = cleric.until_started(SMITE, 40);
            assert!(refused.is_empty(), "{refused:?}");
            started
        };
        starts.push(started);
    }
    assert!(starts[0].is_some());
    assert_eq!(
        starts[0], starts[1],
        "the queued cast starts on the first tick a fresh press could"
    );
}

/// Whether a Warden's standing strike facing south covers a wolf at `at`.
fn strike_meets(rules: CombatRules, at: [i32; 2]) -> bool {
    strike(rules, at).0
}

/// [`strike_meets`], and how many times the blade was traced again turned toward the wolf
/// (#1764, `.performance/contract.json`'s `strike_retraces`): at most once a tick for each body
/// it placed.
fn strike(rules: CombatRules, at: [i32; 2]) -> (bool, usize) {
    let (met, retraces, _) = strike_explained(rules, at, false);
    (met, retraces)
}

/// [`strike`] with the zone's decision log (#1785) on when `explaining`: its forgiveness entries.
fn strike_explained(
    rules: CombatRules,
    at: [i32; 2],
    explaining: bool,
) -> (bool, usize, Vec<Step>) {
    let mut warden = Fighter::new(rules, 0, SOUTH, at);
    warden.zone.set_explaining(explaining);
    warden.send(ZoneCommand::Swing {
        facing: SOUTH,
        aim: None,
    });
    let mut retraces = 0;
    let mut forgiven = Vec::new();
    for _ in 0..40 {
        let events = warden.tick();
        let work = warden.zone.tick_work();
        assert!(work.strike_retraces <= work.hurt_bodies_placed, "{work:?}");
        retraces += work.strike_retraces;
        forgiven.extend(
            warden
                .zone
                .take_explained()
                .into_iter()
                .map(|explained| explained.step)
                .filter(|step| matches!(step, Step::Forgiven { .. })),
        );
        for event in events {
            if let ZoneEvent::AttackPerformed {
                source: EntityRef::Player(1),
                target,
            } = event
            {
                return (target.is_some(), retraces, forgiven);
            }
        }
    }
    panic!("the strike never resolved");
}

/// A wolf `distance` units from the striker, `degrees` off its southward facing.
fn off_facing(distance: f64, degrees: f64) -> [i32; 2] {
    let radians = (180. + degrees).to_radians();
    #[allow(clippy::cast_possible_truncation)]
    [
        (distance * radians.sin()).round() as i32,
        (distance * radians.cos()).round() as i32,
    ]
}

#[test]
fn magnetism_and_tolerance_reach_a_little_past_the_traced_blade_and_never_less() {
    let forgiving = CombatRules {
        magnetism_yaw: (10. * DEGREE).round() as u16,
        reach_tolerance_units: 10,
        ..CombatRules::NONE
    };
    // The widest angle each strike covers at a middling distance, degree by degree …
    let widest = |rules: CombatRules| {
        (0..=120)
            .take_while(|&degrees| strike_meets(rules, off_facing(150., f64::from(degrees))))
            .last()
            .unwrap_or(0)
    };
    let [exact, forgiven] = [widest(CombatRules::NONE), widest(forgiving)];
    println!("widest at 1.5 m: exact {exact}°, forgiven {forgiven}°");
    assert!(
        forgiven > exact && forgiven <= exact + 14,
        "exact {exact}°, forgiven {forgiven}°"
    );
    // The widest wolf is met after the blade was traced again turned toward it.
    let at = off_facing(150., f64::from(forgiven));
    let (met, retraces, log) = strike_explained(forgiving, at, true);
    assert!(met && retraces > 0, "{retraces} retraces");
    // The sandbox inspector's decision log (#1785) says the turned blade met it.
    assert!(
        log.iter().any(|step| matches!(
            step,
            Step::Forgiven {
                turned: Some(_),
                tolerance: 10,
                ..
            }
        )),
        "{log:?}"
    );
    // The exact rules log no forgiveness.
    let (_, _, log) = strike_explained(CombatRules::NONE, off_facing(150., 0.), true);
    assert!(log.is_empty(), "{log:?}");
    // … and the farthest straight ahead, five centimetres at a time.
    let farthest = |rules: CombatRules| {
        (20..=80)
            .map(|step| step * 5)
            .take_while(|&distance| strike_meets(rules, [0, -distance]))
            .last()
            .unwrap_or(0)
    };
    let [exact, forgiven] = [farthest(CombatRules::NONE), farthest(forgiving)];
    println!("farthest ahead: exact {exact}, forgiven {forgiven} units");
    // The arcade sword's slash (#1802) comes in steeper, so the turned blade reaches a step further.
    assert!(
        forgiven > exact && forgiven <= exact + 20,
        "exact {exact}, forgiven {forgiven} units"
    );
}
