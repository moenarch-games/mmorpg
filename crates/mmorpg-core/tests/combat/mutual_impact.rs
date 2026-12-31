//! Blows of one tick land together under the fresh fighting rules (#1912): two attacks that
//! reach each other in the same tick both land, whoever's number is lower, and are told as one
//! mutual impact. A blow one tick earlier still ends the other.
use std::sync::Arc;

use crate::support::classes;
use mmorpg_core::{
    CreatureId, EntityRef, Equipment, FightAim, FightInput, HitReaction, ItemId, ZoneCommand,
    ZoneEvent, ZoneSimulation,
};
use mmorpg_greyhaven::sandbox;

const WARDEN: u8 = 0;
/// The Outpost Greatsword: its first sweep carves five and staggers.
const GREATSWORD: u32 = 35;
const NORTH: u16 = sandbox::START_FACING;
const SOUTH: u16 = 0;
const FOE: EntityRef = EntityRef::Creature(CreatureId::new(1));

/// A fighter of a set-up: its player number, where it stands, where it looks and its health.
#[derive(Clone, Copy)]
struct Fighter {
    id: u32,
    z: i32,
    facing: u16,
    health: Option<u32>,
}

const fn fighter(id: u32, z: i32, facing: u16) -> Fighter {
    Fighter {
        id,
        z,
        facing,
        health: None,
    }
}

/// A sandbox fight with `foe` two metres before the start, or nobody.
fn content(foe: Option<&str>) -> Arc<mmorpg_core::ZoneContent> {
    let opponents: Vec<_> = foe
        .map(|name| {
            let (template, _, [low, high]) = sandbox::opponent_templates()
                .into_iter()
                .find(|(_, other, _)| other == name)
                .expect("a Greyhaven creature");
            sandbox::Opponent {
                template,
                level: 4_u8.clamp(low, high),
                count: 1,
                distance: 180,
                bearing: 0,
            }
        })
        .into_iter()
        .collect();
    sandbox::content_with(&opponents, true).unwrap()
}

/// Greatswords in the hands of level 6 Wardens, entered in the order given.
fn zone(foe: Option<&str>, fighters: &[Fighter]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content(foe), 7).unwrap();
    for one in fighters {
        zone.add_player(one.id).unwrap();
        zone = classes::at_level(zone, one.id, 6);
        zone.apply_command(
            one.id,
            1,
            ZoneCommand::ChooseClass {
                class: WARDEN,
                sex: 0,
            },
        )
        .unwrap();
    }
    zone.advance_tick().unwrap();
    edit(&mut zone, |state| {
        for player in &mut state.players {
            let one = fighters
                .iter()
                .find(|one| one.id == player.player_id)
                .unwrap();
            player.position = [0.0, 90.0, one.z as f32];
            player.facing = one.facing;
            player.combat.abilities.resource = 0;
            if let Some(health) = one.health {
                player.combat.health = health;
            }
            let mut slots = *player.equipment.slots();
            slots[0] = Some(ItemId::new(GREATSWORD));
            slots[1] = None;
            player.equipment = Equipment::from_slots(slots).unwrap();
        }
    });
    zone
}

fn edit(zone: &mut ZoneSimulation, change: impl FnOnce(&mut mmorpg_core::CanonicalZoneSnapshot)) {
    let mut state = zone.snapshot().unwrap();
    change(&mut state);
    *zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
}

/// Presses the basic attack once.
fn strike(zone: &mut ZoneSimulation, id: u32, yaw: u16) {
    let aim = FightAim { yaw, pitch: 0 };
    for (sequence, input) in [(10, FightInput::Basic), (11, FightInput::BasicUp)] {
        zone.apply_command(id, sequence, ZoneCommand::Fight { input, aim })
            .unwrap();
    }
}

/// What one viewer heard over a run: who took health from whom at which tick, and the mutual
/// impacts with theirs.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Heard {
    hits: Vec<(u64, EntityRef, EntityRef, u16)>,
    mutual: Vec<(u64, EntityRef, EntityRef)>,
    deaths: Vec<(u64, EntityRef)>,
    /// Where a blade met a body: striker and struck.
    contacts: Vec<(EntityRef, EntityRef)>,
    evaded: usize,
}

fn run(zone: &mut ZoneSimulation, viewer: u32, ticks: u32) -> Heard {
    let mut heard = Heard::default();
    for _ in 0..ticks {
        zone.advance_tick().unwrap();
        let tick = zone.current_tick();
        for event in zone.snapshot_for_player(viewer).unwrap().events {
            match event {
                ZoneEvent::DamageDealt {
                    source,
                    target,
                    amount,
                    ..
                }
                | ZoneEvent::DamageTaken {
                    source,
                    target,
                    amount,
                    ..
                }
                | ZoneEvent::DamageObserved {
                    source,
                    target,
                    amount,
                    ..
                } => {
                    heard.hits.push((tick, source, target, amount));
                }
                ZoneEvent::MutualImpact { source, target } => {
                    heard.mutual.push((tick, source, target));
                }
                ZoneEvent::Died { entity, .. } => heard.deaths.push((tick, entity)),
                ZoneEvent::Evade { .. } => heard.evaded += 1,
                ZoneEvent::StrikeContact { source, target, .. } => {
                    heard.contacts.push((source, target));
                }
                _ => {}
            }
        }
    }
    heard
}

fn player(id: u32) -> EntityRef {
    EntityRef::Player(id)
}

/// The ticks at which `source` hurt `target`.
fn landed(heard: &Heard, source: EntityRef, target: EntityRef) -> Vec<u64> {
    heard
        .hits
        .iter()
        .filter(|hit| (hit.1, hit.2) == (source, target))
        .map(|hit| hit.0)
        .collect()
}

#[test]
fn equal_blows_of_one_tick_both_land_whatever_the_numbers_the_order_and_the_side() {
    let mut seen = Vec::new();
    for [south, north] in [[1, 2], [2, 1]] {
        for reversed in [false, true] {
            let mut fighters = [fighter(south, 100, NORTH), fighter(north, -100, SOUTH)];
            if reversed {
                fighters.reverse();
            }
            let trade = || {
                let mut zone = zone(None, &fighters);
                strike(&mut zone, south, NORTH);
                strike(&mut zone, north, SOUTH);
                let heard = run(&mut zone, 1, 60);
                (heard, zone.snapshot().unwrap())
            };
            let (heard, state) = trade();
            assert_eq!(
                trade(),
                (heard.clone(), state.clone()),
                "a replay is identical"
            );
            let by_south = landed(&heard, player(south), player(north));
            assert_eq!(by_south.len(), 1, "{heard:?}");
            assert_eq!(landed(&heard, player(north), player(south)), by_south);
            assert_eq!(heard.mutual, [(by_south[0], player(1), player(2))]);
            // Each blow is marked where its blade met the body.
            let mut contacts = heard.contacts.clone();
            contacts.sort_unstable();
            assert_eq!(contacts, [(player(1), player(2)), (player(2), player(1))]);
            // Both hits were credited to the bar, and both bodies staggered on that tick.
            let bars: Vec<u16> = state
                .players
                .iter()
                .map(|player| player.combat.abilities.resource)
                .collect();
            assert!(bars[0] > 0 && bars[0] == bars[1], "{bars:?}");
            let mut zone = zone(None, &fighters);
            strike(&mut zone, south, NORTH);
            strike(&mut zone, north, SOUTH);
            while zone.current_tick() < by_south[0] {
                zone.advance_tick().unwrap();
            }
            for id in [1, 2] {
                let shown = zone.reaction(player(id)).unwrap();
                assert_eq!((shown.reaction, shown.elapsed), (HitReaction::Stagger, 0));
            }
            seen.push((by_south, bars));
        }
    }
    assert!(seen.windows(2).all(|pair| pair[0] == pair[1]), "{seen:?}");
}

#[test]
fn a_blow_one_tick_earlier_still_ends_the_other() {
    for [first, second] in [[1, 2], [2, 1]] {
        let mut zone = zone(
            None,
            &[fighter(first, 100, NORTH), fighter(second, -100, SOUTH)],
        );
        strike(&mut zone, first, NORTH);
        zone.advance_tick().unwrap();
        strike(&mut zone, second, SOUTH);
        let heard = run(&mut zone, 1, 60);
        assert_eq!(landed(&heard, player(first), player(second)).len(), 1);
        assert!(landed(&heard, player(second), player(first)).is_empty());
        assert!(heard.mutual.is_empty());
    }
}

#[test]
fn a_double_lethal_trade_fells_both_once() {
    let weak = |one: Fighter| Fighter {
        health: Some(1),
        ..one
    };
    let mut zone = zone(
        None,
        &[weak(fighter(1, 100, NORTH)), weak(fighter(2, -100, SOUTH))],
    );
    strike(&mut zone, 1, NORTH);
    strike(&mut zone, 2, SOUTH);
    let heard = run(&mut zone, 1, 60);
    let tick = landed(&heard, player(1), player(2))[0];
    assert_eq!(heard.hits.len(), 2, "each blow once: {heard:?}");
    assert_eq!(heard.mutual.len(), 1);
    // The viewer hears of its own death; the other's is state.
    assert_eq!(heard.deaths, [(tick, player(1))]);
    for player in zone.snapshot().unwrap().players {
        assert_eq!(player.combat.health, 0);
        assert_eq!(player.combat.abilities.resource, 0, "death drained the bar");
    }
}

#[test]
fn a_cleave_trades_with_the_one_that_struck_back_alone() {
    // 1 carves through 2, who strikes back, and 3 beside it, who does not.
    let mut zone = zone(
        None,
        &[
            fighter(3, -100, SOUTH),
            fighter(1, 100, NORTH),
            fighter(2, -100, SOUTH),
        ],
    );
    edit(&mut zone, |state| {
        state.players[1].position[0] = -45.0;
        state.players[2].position[0] = 45.0;
    });
    strike(&mut zone, 1, NORTH);
    strike(&mut zone, 2, SOUTH);
    let heard = run(&mut zone, 1, 60);
    assert_eq!(landed(&heard, player(1), player(3)).len(), 1, "{heard:?}");
    let tick = landed(&heard, player(1), player(2))[0];
    assert_eq!(landed(&heard, player(2), player(1)), [tick]);
    assert_eq!(heard.mutual, [(tick, player(1), player(2))]);
}

#[test]
fn a_blow_that_misses_or_is_rolled_through_is_no_mutual_impact() {
    // 2 strikes the other way.
    let mut turned = zone(None, &[fighter(1, 100, NORTH), fighter(2, -60, NORTH)]);
    strike(&mut turned, 1, NORTH);
    strike(&mut turned, 2, NORTH);
    let heard = run(&mut turned, 1, 60);
    assert_eq!(heard.hits.len(), 1, "{heard:?}");
    assert!(heard.mutual.is_empty());

    // 2 is in the middle of a roll on the spot when the sweep of 1 passes, on one of the ticks
    // it may begin at; the blow is evaded and nothing of it lands.
    let evaded = (0..50).any(|wait| {
        let mut zone = zone(None, &[fighter(1, 100, NORTH), fighter(2, -100, SOUTH)]);
        strike(&mut zone, 1, NORTH);
        run(&mut zone, 1, wait);
        zone.apply_command(2, 10, ZoneCommand::Roll).unwrap();
        let heard = run(&mut zone, 1, 60);
        assert!(heard.mutual.is_empty());
        assert!(heard.evaded == 0 || heard.hits.is_empty(), "{heard:?}");
        heard.evaded > 0
    });
    assert!(evaded, "some roll evades the sweep");
}

/// A fight with `foe` in which the fighter's sweep and the foe's blow land on one tick: the
/// fighter presses at each tick in turn until they meet.
fn trade_with(foe: &str, health: Option<u32>, foe_health: Option<u32>) -> (ZoneSimulation, Heard) {
    let [_, z] = sandbox::START;
    for wait in 0..600 {
        let mut zone = zone(Some(foe), &[fighter(1, z, NORTH)]);
        // The first attack comes late enough to answer it.
        edit(&mut zone, |state| state.creatures[0].swing_timer = 120);
        let waited = run(&mut zone, 1, wait);
        if !waited.hits.is_empty() {
            break;
        }
        edit(&mut zone, |state| {
            if let Some(health) = health {
                state.players[0].combat.health = health;
            }
            if let Some(health) = foe_health {
                state.creatures[0].health = health;
            }
        });
        strike(&mut zone, 1, NORTH);
        let mut heard = Heard::default();
        while heard.hits.is_empty() && zone.current_tick() < 900 {
            heard = run(&mut zone, 1, 1);
        }
        if heard.hits.len() > 1 {
            return (zone, heard);
        }
    }
    panic!("no tick to press at makes the blows of a fighter and a {foe} meet");
}

#[test]
fn a_fighter_and_a_foe_trade_blows_by_the_same_rule() {
    // The bandit is staggered by the blow it traded for. The ogre, a large creature, is not; it
    // is no foe of the fresh rules yet and still trades by the same rule.
    for (foe, reaction) in [("Redbrand Bandit", true), ("Hill Ogre", false)] {
        let (zone, heard) = trade_with(foe, None, None);
        let tick = zone.current_tick();
        assert_eq!(landed(&heard, player(1), FOE), [tick], "{foe}");
        assert_eq!(landed(&heard, FOE, player(1)), [tick], "{foe}");
        assert_eq!(heard.mutual, [(tick, player(1), FOE)], "{foe}");
        let staggered = zone
            .reaction(FOE)
            .is_some_and(|shown| shown.reaction == HitReaction::Stagger);
        assert_eq!(staggered, reaction, "{foe}");
    }
}

#[test]
fn a_fighter_and_a_foe_can_fell_each_other() {
    let (mut zone, heard) = trade_with("Redbrand Bandit", Some(1), Some(1));
    assert_eq!(heard.mutual.len(), 1);
    let state = zone.snapshot().unwrap();
    assert_eq!(state.players[0].combat.health, 0);
    assert_eq!(state.creatures[0].health, 0);
    assert_eq!(heard.deaths.len(), 2, "each once: {heard:?}");
    let after = run(&mut zone, 1, 30);
    assert!(
        after.hits.is_empty() && after.deaths.is_empty(),
        "{after:?}"
    );
}

#[test]
fn a_foe_lets_go_of_the_fighter_it_felled_in_a_trade() {
    // The ogre's blow kills before the fighter's lands: that one still hurts the ogre, but the
    // fallen is on nobody's threat table, as after any death, and a checkpoint of this tick
    // restores to the same zone.
    let (zone, heard) = trade_with("Hill Ogre", Some(1), None);
    assert_eq!(heard.mutual.len(), 1);
    let state = zone.snapshot().unwrap();
    assert_eq!(state.players[0].combat.health, 0);
    assert!(state.creatures[0].health > 0);
    assert!(state.creatures[0].threat.is_empty());
    let restored = ZoneSimulation::from_snapshot(state.clone(), Arc::clone(zone.content()));
    assert_eq!(restored.unwrap().snapshot().unwrap(), state);
}
