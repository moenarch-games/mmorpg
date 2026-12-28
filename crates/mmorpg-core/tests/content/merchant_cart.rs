//! Peddler Rowan's cart (#992): the journey runs on the zone's clock with nobody near. A quiet
//! day's cart passes the cutting and arrives safely; on an ambush day the robbers stand as the
//! cart reaches the cutting, and left alone they take it: Rowan limps home hurt while they linger
//! and then leave. A Rogue who kills all three during the hold saves the cart and is paid once,
//! however the zone is restored or replayed.
use super::hunt_outing::{at, observe, tick_at};
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    CreatureId, CreatureLife, EntityRef, PostureView, ZONE_START_TIME, ZoneCommand, ZoneId,
    ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, cart};
use support::{arena, classes};

const ROGUE: u8 = 4;

/// The first quiet and the first ambush day from day 1 on.
fn days() -> (u64, u64) {
    let seed = greyhaven_vale::content().rng_seed();
    let roll = |day| mmorpg_core::cart::ambush_day(seed, tick_at(day, ZONE_START_TIME));
    let quiet = (1..).find(|&day| !roll(day)).unwrap();
    let ambush = (1..).find(|&day| roll(day)).unwrap();
    (quiet, ambush)
}

fn lives(zone: &ZoneSimulation) -> Vec<CreatureLife> {
    let bandits = &zone.content().cart().unwrap().bandits;
    zone.snapshot()
        .unwrap()
        .creatures
        .iter()
        .filter(|creature| bandits.contains(&creature.creature_id))
        .map(|creature| creature.life)
        .collect()
}

fn copper(zone: &ZoneSimulation) -> u32 {
    zone.snapshot().unwrap().players[0].copper
}

#[test]
fn unwatched_journeys_resolve_and_one_defender_saves_the_cart_and_is_paid_once() {
    let content = greyhaven_vale::content();
    let run = content.cart().unwrap();
    let post = content.npc(cart::MERCHANT).unwrap().position;
    let arrival = run.arrival(post);
    let hold = mmorpg_greyhaven::incidents::cart().hold_ticks;
    let linger = mmorpg_greyhaven::incidents::cart().linger_ticks;
    let (quiet, ambush) = days();
    let fresh = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    assert!(
        lives(&fresh)
            .iter()
            .all(|life| matches!(life, CreatureLife::Despawned { .. }))
    );

    // A quiet day: no robbers, and the cart rolls through the cutting to the farm.
    let mut zone = at(&fresh, tick_at(quiet, arrival) - 1);
    zone.advance_tick().unwrap();
    assert!(
        lives(&zone)
            .iter()
            .all(|life| matches!(life, CreatureLife::Despawned { .. }))
    );
    let passing = at(&zone, tick_at(quiet, arrival + 20));
    let (feet, posture, health) = observe(&passing, cart::MERCHANT);
    assert_eq!((posture, health), (PostureView::Hauling, 100));
    assert!(feet[1] > cart::SITE[1], "{feet:?}");
    let homeward = at(&zone, tick_at(quiet, run.end(post) - 5));
    assert_eq!(observe(&homeward, cart::MERCHANT).1, PostureView::Hauling);
    let home = at(&zone, tick_at(quiet, run.end(post)));
    assert_eq!(
        observe(&home, cart::MERCHANT),
        (post, PostureView::Free, 100)
    );

    // An ambush day with nobody near: the robbers stand as the cart reaches the cutting ...
    let mut zone = at(&fresh, tick_at(ambush, arrival) - 1);
    zone.advance_tick().unwrap();
    assert_eq!(lives(&zone), vec![CreatureLife::Alive; 3]);
    let held = at(&zone, tick_at(ambush, arrival + hold / 2));
    assert_eq!(
        observe(&held, cart::MERCHANT),
        (
            cart::SITE,
            PostureView::Hauling,
            mmorpg_greyhaven::incidents::cart().threatened_health_percent
        )
    );
    // ... take the cart when the hold ends: Rowan limps home hurt, the robbers linger ...
    let mut zone = at(&zone, tick_at(ambush, arrival + hold + 10));
    zone.advance_tick().unwrap();
    assert_eq!(lives(&zone), vec![CreatureLife::Alive; 3]);
    let (feet, posture, health) = observe(&zone, cart::MERCHANT);
    assert_eq!(
        (posture, health),
        (
            PostureView::Hurt,
            mmorpg_greyhaven::incidents::cart().robbed_health_percent
        )
    );
    assert!(feet[1] < cart::SITE[1], "{feet:?}");
    // ... and slip away; Rowan rests at his post until dusk.
    let mut zone = at(&zone, tick_at(ambush, arrival + hold + linger));
    zone.advance_tick().unwrap();
    assert!(
        lives(&zone)
            .iter()
            .all(|life| matches!(life, CreatureLife::Despawned { .. }))
    );
    let resting = at(&zone, tick_at(ambush, mmorpg_core::DUSK - 100));
    assert_eq!(
        observe(&resting, cart::MERCHANT),
        (
            post,
            PostureView::Hurt,
            mmorpg_greyhaven::incidents::cart().robbed_health_percent
        )
    );

    // The same day, a Rogue between the two bandits kills them while Rowan holds the cart; the
    // crossbowman already fell to someone else.
    let waiting = support::creature(&fresh, CreatureId::new(2_912));
    let mut zone = fresh;
    zone.enable_reward_tracking(64, 16).unwrap();
    zone.add_player(1).unwrap();
    let zone = classes::at_level(zone, 1, 7);
    let mut zone = at(&zone, tick_at(ambush, arrival) - 1);
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    let start = state.tick;
    for creature in &mut state.creatures {
        match creature.creature_id.get() {
            2_910 | 2_911 => creature.health = 1,
            2_912 => {
                let generation = creature.generation;
                *creature = waiting.clone();
                creature.generation = generation;
                creature.life = CreatureLife::Despawned { died_at: start };
            }
            _ => {}
        }
    }
    let [x, z] = [5_400, 380];
    let ground = zone.content().definition().ground_at(x, z);
    state.players[0].position = mmorpg_core::physics::from_units([x, ground + 100, z]);
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    let paid = copper(&zone);
    let mut sequence = 0;
    act(
        &mut zone,
        &mut sequence,
        ZoneCommand::ChooseClass {
            class: ROGUE,
            sex: 0,
        },
    );
    strike(&mut zone, &mut sequence, 2_910);
    assert!(matches!(lives(&zone)[0], CreatureLife::Corpse { .. }));
    assert_eq!(
        copper(&zone),
        paid + mmorpg_greyhaven::incidents::cart().reward_copper
    );
    assert_eq!(zone.raid().cart_rewarded, vec![1]);
    // Restoring mid-fight and replaying the same ticks agree, and neither pays again.
    let mut replay =
        ZoneSimulation::from_snapshot(zone.snapshot().unwrap(), Arc::clone(zone.content()))
            .unwrap();
    let mut replayed = sequence;
    strike(&mut zone, &mut sequence, 2_911);
    strike(&mut replay, &mut replayed, 2_911);
    assert_eq!(zone.snapshot().unwrap(), replay.snapshot().unwrap());
    assert!(matches!(lives(&zone)[1], CreatureLife::Corpse { .. }));
    assert_eq!(
        copper(&zone),
        paid + mmorpg_greyhaven::incidents::cart().reward_copper
    );
    assert!(zone.snapshot().unwrap().tick < start + u64::from(hold));
    // Saved: Rowan travels on with his cart, whole, and the hold's end robs nothing.
    let mut zone = at(&zone, tick_at(ambush, arrival + hold + 10));
    zone.advance_tick().unwrap();
    let (feet, posture, health) = observe(&zone, cart::MERCHANT);
    assert_eq!((posture, health), (PostureView::Hauling, 100));
    assert!(feet[1] > cart::SITE[1], "{feet:?}");
    assert_eq!(
        copper(&zone),
        paid + mmorpg_greyhaven::incidents::cart().reward_copper
    );
}

fn act(zone: &mut ZoneSimulation, sequence: &mut u32, command: ZoneCommand) {
    *sequence += 1;
    zone.apply_command(1, *sequence, command).unwrap();
    zone.advance_tick().unwrap();
}

/// Player 1 strikes `bandit` until it falls (a strike may miss), letting the fight run a while.
fn strike(zone: &mut ZoneSimulation, sequence: &mut u32, bandit: u32) {
    for _ in 0..6 {
        let alive = zone.snapshot().unwrap().creatures.iter().any(|creature| {
            creature.creature_id.get() == bandit && creature.life == CreatureLife::Alive
        });
        if alive {
            strike_once(zone, sequence, bandit);
        }
    }
}

fn strike_once(zone: &mut ZoneSimulation, sequence: &mut u32, bandit: u32) {
    let target = EntityRef::Creature(CreatureId::new(bandit));
    let (facing, _) = arena::aim_at(zone, 1, target).unwrap();
    act(zone, sequence, arena::stand(facing));
    act(
        zone,
        sequence,
        ZoneCommand::UseAbility {
            ability: ids::SINISTER_STRIKE.get(),
            target: Some(target),
            facing: Some(facing),
        },
    );
    for _ in 0..60 {
        zone.advance_tick().unwrap();
    }
}

/// The journey's placement by the clock and its outcome.
mod placement {
    use mmorpg_core::authoring::walk_ticks;
    use mmorpg_core::{CartOutcome, CartRun, CreatureId, DUSK, HOUR_TICKS, NpcId, PostureView};

    #[test]
    fn a_journey_halts_at_the_site_and_ends_by_its_outcome() {
        mmorpg_greyhaven::install();
        let run = CartRun {
            merchant: NpcId::new(1),
            leave: 13 * HOUR_TICKS,
            path: vec![[1_200, 0], [2_400, 0]],
            ambush: 0,
            facing: 16_384,
            trade: HOUR_TICKS,
            bandits: vec![CreatureId::new(1)],
        };
        let half = u32::try_from(walk_ticks(1_200)).unwrap();
        let arrival = run.arrival([0, 0]);
        assert_eq!(arrival, run.leave + half);
        let at = |time: u32, outcome| run.placement([0, 0], 0, time, || outcome);
        assert_eq!(at(run.leave - 1, CartOutcome::Safe), None);
        // Hauling out; on a quiet day it passes the site without a halt.
        let out = at(run.leave + half / 2, CartOutcome::Held).unwrap();
        assert_eq!((out.1, out.2), (PostureView::Hauling, 100));
        assert!(out.0.velocity[0] > 0);
        assert!(at(arrival + 5, CartOutcome::Safe).unwrap().0.position[0] > 1_200);
        // Held under threat at the site.
        let held = at(arrival + 5, CartOutcome::Held).unwrap();
        assert_eq!((held.0.position, held.0.velocity), ([1_200, 0], [0, 0]));
        assert_eq!(
            held.2,
            mmorpg_core::incidents::cart().threatened_health_percent
        );
        // Saved after 10 ticks: it travels on 10 ticks behind a safe day.
        assert_eq!(
            at(arrival + 30, CartOutcome::Saved(10)),
            at(arrival + 20, CartOutcome::Safe)
        );
        // Robbed: it limps back without the cart and rests until dusk.
        let limp = at(
            arrival + mmorpg_core::incidents::cart().hold_ticks + 4,
            CartOutcome::Robbed,
        )
        .unwrap();
        assert_eq!(
            (limp.1, limp.2),
            (
                PostureView::Hurt,
                mmorpg_core::incidents::cart().robbed_health_percent
            )
        );
        assert!(limp.0.position[0] < 1_200 && limp.0.velocity[0] < 0);
        let home = at(DUSK - 1, CartOutcome::Robbed).unwrap();
        assert_eq!((home.0.position, home.1), ([0, 0], PostureView::Hurt));
        assert_eq!(at(DUSK, CartOutcome::Robbed), None);
        assert_eq!(at(run.end([0, 0]), CartOutcome::Safe), None);
    }
}
