//! Zone-owned hit reactions (#1627): a blow flinches or staggers its target and a knockback
//! throws it, as state the zone keeps, projects and snapshots; a humanoid's hurt volumes follow
//! the reaction's track. A stagger or a fall holds the unit's actions (Atlas 5.2.i1627-3).
use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::hurt::{BodyPlan, HurtTrack};
use mmorpg_core::{
    ActionHold, EntityRef, ErrorCode, HitReaction, ReactionState, ReactionView, ZoneCommand,
    ZoneEvent, ZoneSimulation,
};

use super::forced_movement::{Caster, WARDEN, content, creature};
use crate::support::arena;

/// The reaction the warden (player 1) sees projected on `unit`.
fn projected(caster: &Caster, unit: EntityRef) -> Option<ReactionView> {
    caster
        .zone
        .snapshot_for_player(1)
        .unwrap()
        .entities
        .iter()
        .find(|record| record.entity() == unit)
        .and_then(|record| record.flags.reaction)
}

#[test]
fn a_blow_flinches_or_staggers_its_target_for_the_reactions_length() {
    let mut warden = Caster::new(content(Vec::new(), &[[0, 120]]), WARDEN);
    let facing = arena::face(&warden.zone, 1, creature(1));
    warden.send(facing);
    // The warden strikes the wolf, which bites back. A flinch never runs over a bite, as the
    // clients never drew one over an attack; the first blow landing outside one flinches or
    // staggers the wolf.
    let mut landed = None;
    for _ in 0..900 {
        warden.send(ZoneCommand::Swing {
            facing: 0,
            aim: None,
        });
        warden.tick();
        let critical = warden
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .events
            .iter()
            .find_map(|event| match *event {
                ZoneEvent::DamageDealt {
                    target, critical, ..
                } if target == creature(1) => Some(critical),
                _ => None,
            });
        // A blow landing while the wolf winds up a bite leaves it unmoved.
        if let Some(critical) = critical
            && warden
                .zone
                .reaction(creature(1))
                .is_some_and(|state| state.elapsed == 0)
        {
            landed = Some(critical);
            break;
        }
    }
    let critical = landed.expect("a blow lands between the bites and the wolf reacts");
    let state = warden.zone.reaction(creature(1)).expect("the wolf reacts");
    assert_eq!(state.elapsed, 0);
    assert_eq!(
        state.reaction == HitReaction::Stagger,
        critical,
        "{state:?}"
    );
    assert_eq!(
        projected(&warden, creature(1)),
        Some(ReactionView {
            reaction: state.reaction,
            elapsed: 0
        })
    );
    warden.tick();
    assert_eq!(
        warden.zone.reaction(creature(1)).map(|state| state.elapsed),
        Some(1)
    );
}

#[test]
fn shield_bash_throws_its_target_through_the_knockback() {
    let mut warden = Caster::new(content(Vec::new(), &[[0, 200]]), WARDEN);
    warden.cast(ids::SHIELD_BASH, creature(1));
    let mut thrown = None;
    for _ in 0..30 {
        warden.tick();
        thrown = warden.zone.reaction(creature(1));
        if thrown.is_some() {
            break;
        }
    }
    assert_eq!(
        thrown,
        Some(ReactionState {
            reaction: HitReaction::Knockback,
            elapsed: 0
        })
    );
    // The wolf runs its own knockback (#1672): its volumes follow the wolf's track and it is
    // held until its own get-up.
    let wolf = creature(1);
    let ticks = usize::from(HitReaction::Knockback.ticks(BodyPlan::Wolf));
    assert_ne!(
        HitReaction::Knockback.ticks(BodyPlan::Wolf),
        HitReaction::Knockback.ticks(BodyPlan::Humanoid)
    );
    assert_eq!(
        warden
            .zone
            .hurt_track(wolf)
            .map(|(track, tick, _)| (track, tick)),
        Some((
            HurtTrack::Reaction(BodyPlan::Wolf, HitReaction::Knockback),
            0
        ))
    );
    assert_eq!(
        warden.zone.hold(wolf),
        Some(ActionHold {
            ticks: HitReaction::Knockback.hold_ticks(BodyPlan::Wolf),
            movement: true
        })
    );
    let up = usize::from(HitReaction::Knockback.hold_ticks(BodyPlan::Wolf));
    warden.ticks(up);
    assert_eq!(warden.zone.hold(wolf), None, "up again after its get-up");
    warden.ticks(ticks - 1 - up);
    assert_eq!(
        warden.zone.reaction(creature(1)).map(|state| state.elapsed),
        Some(u16::try_from(ticks - 1).unwrap())
    );
    // Projections say at most 31 ticks since the blow.
    assert_eq!(
        projected(&warden, creature(1)).map(|view| view.elapsed),
        Some(mmorpg_core::REACTION_VIEW_ELAPSED_MAX.min(u8::try_from(ticks - 1).unwrap()))
    );
    warden.tick();
    assert_eq!(warden.zone.reaction(creature(1)), None);
}

/// Player 1 with `reaction` begun this tick.
fn reacting(reaction: HitReaction) -> Caster {
    let mut warden = Caster::new(content(Vec::new(), &[[0, 3_000]]), WARDEN);
    let mut state = warden.zone.snapshot().unwrap();
    state.reactions = vec![(
        EntityRef::Player(1),
        ReactionState {
            reaction,
            elapsed: 0,
        },
    )];
    warden.zone = ZoneSimulation::from_snapshot(state, Arc::clone(warden.zone.content())).unwrap();
    warden
}

#[test]
fn a_humanoids_volumes_follow_its_reaction_and_a_snapshot_keeps_it() {
    let me = EntityRef::Player(1);
    let mut warden = reacting(HitReaction::Stagger);
    let track = |zone: &ZoneSimulation| zone.hurt_track(me).map(|(track, tick, _)| (track, tick));
    assert_eq!(
        track(&warden.zone),
        Some((
            HurtTrack::Reaction(BodyPlan::Humanoid, HitReaction::Stagger),
            0
        ))
    );
    warden.ticks(4);
    assert_eq!(
        track(&warden.zone),
        Some((
            HurtTrack::Reaction(BodyPlan::Humanoid, HitReaction::Stagger),
            4
        ))
    );
    let restored = ZoneSimulation::from_snapshot(
        warden.zone.snapshot().unwrap(),
        Arc::clone(warden.zone.content()),
    )
    .unwrap();
    assert_eq!(restored.reaction(me), warden.zone.reaction(me));
    assert_eq!(track(&restored), track(&warden.zone));
    // On the run a stagger moves the upper body alone: the body takes the run's loop (#1645).
    warden.send(ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing: 0,
    });
    warden.ticks(10);
    assert!(warden.zone.reaction(me).is_some());
    assert!(
        matches!(track(&warden.zone), Some((HurtTrack::Loop(_), _))),
        "{:?}",
        track(&warden.zone)
    );
}

/// The XZ position of player 1.
fn here(caster: &Caster) -> [f32; 2] {
    let state = caster.zone.snapshot().unwrap();
    [state.players[0].position[0], state.players[0].position[2]]
}

/// Whether player 1 is winding up a basic strike.
fn striking(caster: &Caster) -> bool {
    caster
        .zone
        .hitbox_debug()
        .strikes
        .iter()
        .any(|strike| strike.player == 1)
}

/// The refusals player 1 has seen so far, by code.
fn refused(caster: &Caster) -> Vec<ErrorCode> {
    caster
        .refusals()
        .into_iter()
        .filter_map(|event| match *event {
            ZoneEvent::Error { code, .. } => Some(code),
            _ => None,
        })
        .collect()
}

#[test]
fn a_thrown_body_holds_every_action_and_its_movement_until_it_is_up() {
    let me = EntityRef::Player(1);
    let mut warden = reacting(HitReaction::Knockback);
    let up = usize::from(HitReaction::Knockback.hold_ticks(BodyPlan::Humanoid));
    assert!(
        up > 30,
        "the knockback's get-up is measured from its clip: {up}"
    );
    assert_eq!(
        warden.zone.hold(me),
        Some(ActionHold {
            ticks: HitReaction::Knockback.hold_ticks(BodyPlan::Humanoid),
            movement: true,
        })
    );
    warden.send(ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing: 0,
    });
    let start = here(&warden);
    warden.ticks(10);
    // The body follows its track and stays where it fell.
    assert_eq!(
        warden
            .zone
            .hurt_track(me)
            .map(|(track, tick, _)| (track, tick)),
        Some((
            HurtTrack::Reaction(BodyPlan::Humanoid, HitReaction::Knockback),
            10
        ))
    );
    assert_eq!(here(&warden), start);
    // A strike, an ability, a roll and a jump are refused or dropped (Atlas 5.2.i1627-3).
    warden.send(ZoneCommand::Swing {
        facing: 0,
        aim: None,
    });
    warden.send(ZoneCommand::UseAbility {
        ability: ids::HEROIC_STRIKE.get(),
        target: Some(creature(1)),
        facing: None,
    });
    warden.send(ZoneCommand::Roll);
    warden.send(ZoneCommand::Jump);
    warden.tick();
    assert!(!striking(&warden));
    assert_eq!(
        refused(&warden),
        [ErrorCode::Stunned, ErrorCode::Stunned],
        "{:?}",
        warden.refusals()
    );
    assert_eq!(here(&warden), start, "no roll, jump or step");
    // Back up, the body walks and strikes again.
    warden.ticks(up - 11);
    assert_eq!(warden.zone.hold(me), None);
    warden.ticks(10);
    assert_ne!(here(&warden), start, "the body walks once it is up");
    warden.send(ZoneCommand::Swing {
        facing: 0,
        aim: None,
    });
    warden.tick();
    assert!(striking(&warden));
}

#[test]
fn a_stagger_locks_actions_for_its_lockout_but_leaves_the_legs_free() {
    let me = EntityRef::Player(1);
    let mut warden = reacting(HitReaction::Stagger);
    let lockout = sim_combat_lockout();
    assert_eq!(
        warden.zone.hold(me),
        Some(ActionHold {
            ticks: lockout,
            movement: false,
        })
    );
    // The viewer's projection carries its own hold.
    assert_eq!(
        warden.zone.snapshot_for_player(1).unwrap().viewer.hold,
        warden.zone.hold(me)
    );
    warden.send(ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing: 0,
    });
    warden.send(ZoneCommand::Swing {
        facing: 0,
        aim: None,
    });
    let start = here(&warden);
    warden.ticks(4);
    assert!(!striking(&warden));
    assert_eq!(refused(&warden), [ErrorCode::Stunned]);
    assert_ne!(here(&warden), start, "a staggered body still walks");
    warden.ticks(usize::from(lockout) - 4);
    assert_eq!(warden.zone.hold(me), None);
    warden.send(ZoneCommand::Swing {
        facing: 0,
        aim: None,
    });
    warden.tick();
    assert!(striking(&warden), "the lockout is over");
}

/// [`mmorpg_core::HitReaction::Stagger`]'s lockout: 0.3 s.
fn sim_combat_lockout() -> u16 {
    let lockout = HitReaction::Stagger.hold_ticks(BodyPlan::Humanoid);
    assert_eq!(lockout, mmorpg_core::ticks_from_ms(300));
    lockout
}

#[test]
fn a_flinch_holds_nothing() {
    let me = EntityRef::Player(1);
    let mut warden = reacting(HitReaction::FlinchLeft);
    assert_eq!(warden.zone.hold(me), None);
    assert_eq!(
        warden.zone.snapshot_for_player(1).unwrap().viewer.hold,
        None
    );
    warden.send(ZoneCommand::Swing {
        facing: 0,
        aim: None,
    });
    warden.tick();
    assert!(striking(&warden));
    assert!(refused(&warden).is_empty());
}

#[test]
fn a_critical_bite_staggers_a_caster_out_of_its_cast() {
    // A Cleric casts Smite at the wolf beside it, over and over, while the wolf bites back; the
    // first critical bite that lands mid-cast interrupts the cast and locks the Cleric's actions.
    let me = EntityRef::Player(1);
    let mut cleric = Caster::new(content(Vec::new(), &[[0, 150]]), 5);
    let smite = ZoneCommand::UseAbility {
        ability: ids::SMITE.get(),
        target: Some(creature(1)),
        facing: None,
    };
    let mut casting = false;
    let mut staggered = false;
    for _ in 0..12_000 {
        if !casting {
            let facing = arena::face(&cleric.zone, 1, creature(1));
            cleric.send(facing);
            cleric.send(smite);
        }
        cleric.tick();
        let view = cleric.zone.snapshot_for_player(1).unwrap();
        let critical = view.events.iter().any(|event| {
            matches!(*event, ZoneEvent::DamageTaken { target, critical: true, .. } if target == me)
        });
        if critical && casting {
            assert_eq!(view.viewer.cast, None, "the stagger interrupts the cast");
            assert_eq!(
                cleric.zone.reaction(me).map(|state| state.reaction),
                Some(HitReaction::Stagger)
            );
            assert!(view.viewer.hold.is_some_and(|hold| !hold.movement));
            assert!(
                view.events.iter().any(
                    |event| matches!(*event, ZoneEvent::Interrupted { target, .. } if target == me)
                ),
                "{:?}",
                view.events
            );
            cleric.send(smite);
            cleric.tick();
            assert_eq!(
                cleric.zone.snapshot_for_player(1).unwrap().viewer.cast,
                None,
                "no cast begins in the lockout"
            );
            staggered = true;
            break;
        }
        casting = view.viewer.cast.is_some();
    }
    assert!(staggered, "a critical bite lands mid-cast");
}
