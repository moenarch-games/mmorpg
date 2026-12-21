//! Movement-dependent Warden melee (#155, Atlas 5.2.69–5.2.70): the same
//! swing deals more charging or airborne and less while moving away, a
//! planted Warden takes less creature melee damage, and melee requested
//! during a landing waits for the recovery to end.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    CreatureBehaviour, CreatureId, CreatureTemplate, EntityRef, ErrorCode, MeleeStance,
    StrikeVariant, ZoneAreas, ZoneCommand, ZoneContent, ZoneEvent, ZoneId, ZoneSimulation,
};
use support::arena::{self, GRAVEYARD, WOLF};

/// The creature stands south of the spawn grid, which grows north.
const SOUTH: u16 = 32_768;
const TARGET: EntityRef = EntityRef::Creature(CreatureId::new(1));

/// A creature 1.15 m south of the Warden's spawn at the origin, within a sword's reach (#1604: the
/// standing body measured at the drawn figure's scale put 1.2 m past a backing strike's blade).
fn content(behaviour: CreatureBehaviour, damage: [u16; 2]) -> Arc<ZoneContent> {
    let template = CreatureTemplate {
        behaviour,
        swing_ticks: mmorpg_core::golden::t30(20) as _,
        ..arena::brawler(5_000, damage)
    };
    Arc::new(
        ZoneContent::new(
            arena::ground(),
            ZoneAreas::default(),
            vec![template],
            // 1.05 m: the arc clip's fast cut (#1802) moves its tip half a metre between two frames
            // near contact, past this thin practice body from further out.
            vec![arena::spawn(1, WOLF, [0, -105])],
            Vec::new(),
            GRAVEYARD,
        )
        .unwrap()
        // A fixed seed whose creature stream (#861) lands the first swings either way as plain
        // hits, independent of content identity.
        .with_rng_seed(8)
        .with_creature_abilities(Default::default())
        .unwrap(),
    )
}

struct Warden {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Warden {
    fn new(content: Arc<ZoneContent>) -> Self {
        let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content).unwrap();
        zone.add_player(1).unwrap();
        let mut warden = Self { zone, sequence: 0 };
        warden.send(ZoneCommand::ChooseClass { class: 0, sex: 0 });
        warden.send(arena::stand(SOUTH));
        warden.tick();
        warden
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn tick(&mut self) -> Vec<ZoneEvent> {
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(1).unwrap().events
    }

    fn stance(&self) -> Option<MeleeStance> {
        self.zone.snapshot_for_player(1).unwrap().viewer.stance
    }
}

/// The first strike's damage, the stance shown as it began and the strike it became (#885).
fn first_swing(movement: &[ZoneCommand]) -> (Option<u16>, Option<MeleeStance>, StrikeVariant) {
    let mut warden = Warden::new(content(CreatureBehaviour::Neutral, [1, 1]));
    warden.send(ZoneCommand::SelectTarget(Some(TARGET)));
    warden.send(ZoneCommand::Swing {
        facing: SOUTH,
        aim: None,
    });
    for &command in movement {
        warden.send(command);
    }
    let mut began = None;
    for _ in 0..120 {
        let events = warden.tick();
        for event in &events {
            if let ZoneEvent::StrikeBegan { variant, .. } = *event {
                began = Some((variant, warden.stance()));
                // The stance is the press's (#155); then it stands, so a strike backing away
                // still lands within its blade's reach (#1249).
                warden.send(arena::stand(SOUTH));
            }
        }
        if events
            .iter()
            .any(|event| matches!(event, ZoneEvent::AttackPerformed { .. }))
        {
            let dealt = events.iter().find_map(|event| match *event {
                ZoneEvent::DamageDealt { amount, .. } => Some(amount),
                _ => None,
            });
            let (variant, stance) = began.expect("the strike began first");
            return (dealt, stance, variant);
        }
    }
    panic!("the first strike lands");
}

#[test]
fn the_same_swing_hits_harder_charging_or_airborne_and_softer_backing_away() {
    mmorpg_greyhaven::install();
    let (planted, stance, variant) = first_swing(&[]);
    assert_eq!(
        (stance, variant),
        (Some(MeleeStance::Planted), StrikeVariant::First)
    );
    let (charging, stance, variant) = first_swing(&[arena::walk(SOUTH)]);
    assert_eq!(
        (stance, variant),
        (Some(MeleeStance::Charging), StrikeVariant::Running)
    );
    let (airborne, stance, variant) = first_swing(&[ZoneCommand::Jump]);
    assert_eq!(
        (stance, variant),
        (Some(MeleeStance::Airborne), StrikeVariant::Jumping)
    );
    let backing = ZoneCommand::Move {
        forward: -1,
        strafe: 0,
        facing: SOUTH,
    };
    let (moving, stance, variant) = first_swing(&[backing]);
    assert_eq!(
        (stance, variant),
        (Some(MeleeStance::Moving), StrikeVariant::First)
    );
    // The running and jumping strikes hit harder than a standing one, and the Warden's stance
    // adds to each (#155): a charge and a leap on top, backing away below.
    let [planted, charging, airborne, moving] =
        [planted, charging, airborne, moving].map(|dealt| dealt.expect("the strike hits"));
    assert!(airborne > charging && charging > planted && planted > moving);
}

/// The first creature blow the Warden takes while holding `movement`.
fn first_blow(movement: ZoneCommand) -> u16 {
    let mut warden = Warden::new(content(CreatureBehaviour::Aggressive, [20, 20]));
    warden.send(movement);
    for _ in 0..mmorpg_core::golden::t30(200) {
        for event in warden.tick() {
            if let ZoneEvent::DamageTaken { amount, .. } = event {
                return amount;
            }
        }
    }
    panic!("the creature never hit");
}

#[test]
fn a_planted_warden_braces_against_creature_blows() {
    assert_eq!(first_blow(arena::stand(SOUTH)), 18);
    // Pressing into the creature slides the Warden around it (#273), moving and unbraced.
    assert_eq!(first_blow(arena::walk(SOUTH)), 20);
}

#[test]
fn melee_requested_while_landing_waits_for_the_recovery_to_end() {
    let mut warden = Warden::new(content(CreatureBehaviour::Neutral, [1, 1]));
    warden.send(ZoneCommand::SelectTarget(Some(TARGET)));
    warden.send(ZoneCommand::Jump);
    let mut ticks = 0;
    while warden.stance() != Some(MeleeStance::Landing) {
        warden.tick();
        ticks += 1;
        assert!(ticks < 120, "the jump lands");
    }
    // A fresh Warden has no Rage: the zone answers the request only once
    // the landing recovery ends, instead of refusing or resolving it early.
    warden.send(ZoneCommand::UseAbility {
        ability: ids::HEROIC_STRIKE.get(),
        target: Some(TARGET),
        facing: None,
    });
    let mut waited = 0;
    loop {
        let events = warden.tick();
        let answered = events.iter().any(|event| {
            matches!(
                event,
                ZoneEvent::Error {
                    code: ErrorCode::NotEnoughResource,
                    ..
                }
            )
        });
        if answered {
            break;
        }
        waited += 1;
        assert!(waited < 30, "the request resolves after the landing");
    }
    // It resolves on the first tick after the 0.3 s recovery.
    assert_eq!(waited, u32::from(mmorpg_core::LANDING_RECOVERY_TICKS));
    assert_eq!(warden.stance(), Some(MeleeStance::Planted));
}

#[test]
fn other_classes_have_no_stance() {
    let mut zone =
        ZoneSimulation::with_content(ZoneId::new(9), content(CreatureBehaviour::Neutral, [1, 1]))
            .unwrap();
    zone.add_player(1).unwrap();
    zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 1, sex: 0 })
        .unwrap();
    zone.advance_tick().unwrap();
    assert_eq!(zone.snapshot_for_player(1).unwrap().viewer.stance, None);
}
