//! A creature gives up on a target it cannot reach (#1882, Atlas 5.2.i1882): behind a wall or on
//! a rock it stays engaged for a few seconds, goes home by the leash's evade and leaves that spot
//! alone for a while. Whatever slows an honest chase (a detour, a kiting player, a root, a pack in
//! its own way) never ends it. Every case runs under the earlier rules and under the fresh ones,
//! where the wolf fights as its foe.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::golden::t30;
use mmorpg_core::{
    AGGRO_HEIGHT_UNITS, Aura, CreatureAi, CreatureFamily, CreatureId, CreatureTemplate, EntityRef,
    StaticCollider, ThreatEntry, ZoneAreas, ZoneContent, ZoneEvent, ZoneSimulation,
};
use support::arena::{self, WOLF};
use support::classes;
use support::solo::Solo;

const HUNTER: CreatureId = CreatureId::new(1);
/// The wolf's home, inside its aggro radius of the player at the origin.
const HOME: [i32; 2] = [0, 800];
const ARCANIST: u8 = 2;

#[derive(Clone, Copy, Debug)]
enum Rules {
    Earlier,
    /// The fresh fighting rules, every creature fighting as this foe.
    Fresh(&'static str),
}
const BOTH: [Rules; 2] = [Rules::Earlier, Rules::Fresh("wolf")];

fn block(id: u32, [x, z]: [i32; 2], half: [i32; 3]) -> StaticCollider {
    StaticCollider {
        id,
        position: [x, half[1], z],
        half_extents: half,
    }
}

/// Four walls, 4 m high, `inside` units from the origin and `thick` through.
fn cell(inside: i32, thick: i32) -> Vec<StaticCollider> {
    let (at, half) = (inside + thick / 2, thick / 2);
    let long = inside + thick;
    vec![
        block(2, [0, at], [long, 200, half]),
        block(3, [0, -at], [long, 200, half]),
        block(4, [at, 0], [half, 200, long]),
        block(5, [-at, 0], [half, 200, long]),
    ]
}

/// A steep-sided rock `high` units high under the origin.
fn rock(high: i32) -> Vec<StaticCollider> {
    vec![block(2, [0, 0], [60, high / 2, 60])]
}

fn content(
    rules: Rules,
    template: CreatureTemplate,
    homes: &[[i32; 2]],
    colliders: Vec<StaticCollider>,
) -> Arc<ZoneContent> {
    let spawns = (1..)
        .zip(homes)
        .map(|(id, &at)| arena::spawn(id, WOLF, at))
        .collect();
    let content = ZoneContent::new(
        arena::ground_with([0, -8_000], colliders),
        ZoneAreas::default(),
        vec![template],
        spawns,
        Vec::new(),
        arena::GRAVEYARD,
    )
    .unwrap()
    .with_creature_abilities(Vec::new())
    .unwrap();
    Arc::new(match rules {
        Rules::Earlier => content,
        Rules::Fresh(foe) => content
            .with_fight_rules(mmorpg_core::fight_rules())
            .with_foes(vec![(WOLF, foe.to_owned())])
            .unwrap(),
    })
}

/// Player 1 standing on the ground, or on what stands there, at the origin.
fn zone(content: Arc<ZoneContent>, height: i32) -> ZoneSimulation {
    support::placed(content, [0.0, (height + 91) as f32, 0.0])
}

fn hunter(rules: Rules, colliders: Vec<StaticCollider>, height: i32) -> ZoneSimulation {
    let wolf = arena::wolf(500, [1, 1]);
    zone(content(rules, wolf, &[HOME], colliders), height)
}

/// What the wolf did, a tick a value.
fn watch(zone: &mut ZoneSimulation, ticks: u32) -> Vec<CreatureAi> {
    (0..ticks)
        .map(|_| {
            zone.advance_tick().unwrap();
            support::creature(zone, HUNTER).ai
        })
        .collect()
}

/// The lengths of its engagements in ticks, the last one maybe still running.
fn engagements(seen: &[CreatureAi]) -> Vec<usize> {
    seen.chunk_by(|a, b| (*a == CreatureAi::Engaged) == (*b == CreatureAi::Engaged))
        .filter(|chunk| chunk[0] == CreatureAi::Engaged)
        .map(<[CreatureAi]>::len)
        .collect()
}

fn seconds(count: u32) -> usize {
    t30(u64::from(count) * 30) as usize
}

#[test]
fn a_walled_in_player_is_given_up_and_left_alone() {
    for rules in BOTH {
        // Far behind the wall, and near enough to bite but for it.
        for (inside, thick) in [(150, 100), (60, 40)] {
            let label = format!("{rules:?}, {inside} units inside");
            let mut zone = hunter(rules, cell(inside, thick), 0);
            let seen = watch(&mut zone, t30(50 * 30) as u32);
            let engaged = engagements(&seen);
            assert_eq!(engaged.len(), 1, "{label}: it comes once: {engaged:?}");
            assert!(
                (seconds(5)..=seconds(12)).contains(&engaged[0]),
                "{label}: {engaged:?}"
            );
            let wolf = support::creature(&zone, HUNTER);
            assert!(matches!(wolf.ai, CreatureAi::Idle { .. }), "{label}");
            assert_eq!(wolf.health, 500, "{label}: home at full health");
            assert!(wolf.threat.is_empty() && wolf.tapped_by.is_none());
            // Not for ever: it tries again once a minute has passed.
            let later = engagements(&watch(&mut zone, t30(25 * 30) as u32));
            assert_eq!(later.len(), 1, "{label}: {later:?}");
        }
    }
}

#[test]
fn a_wolf_notices_a_player_on_a_low_rock_and_none_above_its_height_band() {
    for rules in BOTH {
        let mut low = hunter(rules, rock(250), 250);
        let engaged = engagements(&watch(&mut low, t30(30 * 30) as u32));
        assert_eq!(engaged.len(), 1, "{rules:?}: {engaged:?}");
        assert!(engaged[0] <= seconds(12), "{rules:?}: {engaged:?}");
        let high = AGGRO_HEIGHT_UNITS + 50;
        let mut high = hunter(rules, rock(high), high);
        let engaged = engagements(&watch(&mut high, t30(15 * 30) as u32));
        assert!(engaged.is_empty(), "{rules:?}: {engaged:?}");
    }
    // A bat sets its own height and minds nobody else's.
    let bat = CreatureTemplate {
        family: CreatureFamily::Bat,
        half_extents: [25, 25, 25],
        ..arena::wolf(500, [1, 1])
    };
    let content = content(Rules::Earlier, bat, &[[0, 300]], rock(600));
    let seen = watch(&mut zone(content, 600), t30(90) as u32);
    assert!(seen.contains(&CreatureAi::Engaged));
}

/// An arcanist on a rock out of its reach shoots a wolf that would not have come by itself: each
/// fight ends soon, the wolf heals at home, and nobody is paid.
#[test]
fn shots_from_out_of_reach_never_hold_or_wear_it_down() {
    let wolf = CreatureTemplate {
        behaviour: mmorpg_core::CreatureBehaviour::Neutral,
        ..arena::wolf(500, [1, 1])
    };
    let content = content(Rules::Earlier, wolf, &[HOME], rock(400));
    let mut solo = Solo::hero(content, ARCANIST, 1, None, arena::NORTHWARD);
    solo.restore(|state| state.players[0].position = [0.0, 491.0, 0.0]);
    let experience = solo.player().combat.experience;
    let mut seen = Vec::new();
    let mut shots = 0;
    for tick in 0..seconds(60) {
        if tick % seconds(3) == 0 {
            solo.restore(|state| state.players[0].combat.abilities.resource = 100);
            solo.use_ability(ids::FIREBOLT, Some(EntityRef::Creature(HUNTER)));
        }
        let events = solo.tick();
        shots += usize::from(support::damage_to(&events, EntityRef::Creature(HUNTER)) > 0);
        seen.push(support::creature(&solo.zone, HUNTER).ai);
    }
    let engaged = engagements(&seen);
    assert!(
        shots >= 3 && engaged.len() >= 2,
        "{shots} hits: {engaged:?}"
    );
    assert!(engaged[0] <= seconds(12), "{engaged:?}");
    // It knows the spot now.
    assert!(
        engaged[1..].iter().all(|&ticks| ticks <= seconds(1)),
        "{engaged:?}"
    );
    assert_eq!(solo.player().combat.experience, experience);
}

#[test]
fn a_detour_round_a_wall_is_no_reason_to_give_up() {
    for rules in BOTH {
        // The wall stands between them, 10 m long.
        let mut zone = hunter(rules, vec![block(2, [0, 400], [500, 200, 50])], 0);
        let mut bitten = false;
        for _ in 0..seconds(15) {
            zone.advance_tick().unwrap();
            let ai = support::creature(&zone, HUNTER).ai;
            assert!(!matches!(ai, CreatureAi::Evading { .. }), "{rules:?}");
            bitten |= zone.snapshot_for_player(1).unwrap().events.iter().any(|event| {
                matches!(event, ZoneEvent::DamageTaken { source, .. } if *source == EntityRef::Creature(HUNTER))
            });
        }
        assert!(bitten, "{rules:?}: it came round and bit");
    }
}

/// A brute walks slower than a player runs: kited round in circles, it never gets near and never
/// lets go inside its leash.
#[test]
fn a_kited_brute_keeps_after_its_target() {
    let brute = CreatureTemplate {
        half_extents: [40, 125, 40],
        ..arena::brawler(500, [1, 1])
    };
    let content = content(Rules::Fresh("brute"), brute, &[HOME], Vec::new());
    let mut zone = zone(content, 0);
    let mut nearest = i64::MAX;
    for tick in 0..seconds(25) {
        // Round the brute's home: a turn every five seconds.
        let turn = (tick * 65_536 / seconds(5)) as u16;
        support::command(&mut zone, 1, arena::walk(turn.wrapping_add(16_384)));
        zone.advance_tick().unwrap();
        let state = zone.snapshot().unwrap();
        if tick > seconds(1) {
            assert_eq!(state.creatures[0].ai, CreatureAi::Engaged, "tick {tick}");
        }
        let (player, brute) = (state.players[0].position, state.creatures[0].position);
        let apart = (player[0] - brute[0]).hypot(player[2] - brute[2]) as i64;
        nearest = nearest.min(apart);
    }
    assert!(nearest > 0);
}

#[test]
fn a_rooted_wolf_is_not_out_of_reach() {
    for rules in BOTH {
        let wolf = arena::wolf(500, [1, 1]);
        let content = content(rules, wolf, &[HOME], Vec::new());
        let mut zone = classes::hero(&content, ARCANIST, 2, |state| {
            state.players[0].position = [0.0, 91.0, 0.0];
        });
        watch(&mut zone, t30(20) as u32);
        assert_eq!(support::creature(&zone, HUNTER).ai, CreatureAi::Engaged);
        for _ in 0..10 {
            // Rooted afresh every second, for longer than it would wait.
            support::restore(&mut zone, |state| {
                state.creatures[0].abilities.auras = vec![Aura {
                    ability: ids::FROST_NOVA,
                    caster: EntityRef::Player(1),
                    remaining: t30(45) as u16,
                    amount: 0,
                }];
            });
            let seen = watch(&mut zone, t30(30) as u32);
            assert!(
                seen.iter().all(|&ai| ai == CreatureAi::Engaged),
                "{rules:?}"
            );
        }
    }
}

/// The leader stands on a rock, a friend on the ground: the wolf turns to the friend, and its
/// wounds stay.
#[test]
fn it_turns_to_a_target_it_can_reach_before_it_goes_home() {
    for rules in BOTH {
        let mut zone = hunter(rules, rock(250), 250);
        zone.add_player(2).unwrap();
        support::restore(&mut zone, |state| {
            state.players[1].position = [900.0, 91.0, 0.0];
            let wolf = &mut state.creatures[0];
            wolf.health = 300;
            wolf.ai = CreatureAi::Engaged;
            wolf.threat = [(1, 1_000), (2, 1)]
                .map(|(player, threat)| ThreatEntry {
                    entity: EntityRef::Player(player),
                    threat,
                })
                .to_vec();
        });
        let mut bitten = false;
        for tick in 0..seconds(20) {
            zone.advance_tick().unwrap();
            let wolf = support::creature(&zone, HUNTER);
            assert_eq!(wolf.ai, CreatureAi::Engaged, "{rules:?} tick {tick}");
            assert_eq!(wolf.health, 300);
            bitten |= zone.snapshot_for_player(2).unwrap().events.iter().any(|event| {
                matches!(event, ZoneEvent::DamageTaken { target, .. } if *target == EntityRef::Player(2))
            });
        }
        assert!(bitten, "{rules:?}: it fights the friend");
        let threat = support::creature(&zone, HUNTER).threat;
        assert_eq!(threat.len(), 1);
        assert_eq!(threat[0].entity, EntityRef::Player(2));
    }
}

/// More wolves than fit round one player: those behind wait for room.
#[test]
fn a_pack_crowding_one_target_stays_together() {
    for rules in BOTH {
        let homes: Vec<_> = (0..12)
            .map(|index| [(index % 4) * 120 - 180, 500 + (index / 4) * 150])
            .collect();
        let mut zone = zone(
            content(rules, arena::wolf(500, [1, 1]), &homes, Vec::new()),
            0,
        );
        for tick in 0..seconds(20) {
            if tick % seconds(1) == 0 {
                support::restore(&mut zone, |state| {
                    state.players[0].combat.health = mmorpg_core::unit::player_max_health(1);
                });
            }
            zone.advance_tick().unwrap();
            for wolf in &zone.snapshot().unwrap().creatures {
                assert!(
                    !matches!(wolf.ai, CreatureAi::Evading { .. }),
                    "{rules:?} tick {tick}: wolf {}",
                    wolf.creature_id.get()
                );
            }
        }
    }
}

/// A zone restored while the wolf stands stuck gives up on the same tick.
#[test]
fn a_restored_chase_ends_exactly_as_the_original() {
    for rules in BOTH {
        let mut zone = hunter(rules, cell(150, 100), 0);
        while support::creature(&zone, HUNTER).ai != CreatureAi::Engaged {
            zone.advance_tick().unwrap();
        }
        for _ in 0..4 {
            watch(&mut zone, t30(75) as u32);
            let mut copy = support::restored(&zone, |_| {});
            assert_eq!(copy.snapshot().unwrap(), zone.snapshot().unwrap());
            for _ in 0..t30(300) {
                copy.advance_tick().unwrap();
                zone.advance_tick().unwrap();
            }
            assert_eq!(
                copy.snapshot().unwrap(),
                zone.snapshot().unwrap(),
                "{rules:?}"
            );
        }
    }
}

#[test]
fn a_snapshot_refuses_a_pursuit_no_fight_could_leave() {
    let zone = hunter(Rules::Earlier, Vec::new(), 0);
    let refused = |pursuit: mmorpg_core::Pursuit| {
        let mut state = zone.snapshot().unwrap();
        state.pursuits = vec![(HUNTER, pursuit)];
        ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).is_err()
    };
    // At rest, or a chase of a creature that fights nobody.
    assert!(refused(mmorpg_core::Pursuit::default()));
    assert!(refused(mmorpg_core::Pursuit {
        stalled: 6,
        ..Default::default()
    }));
    let spot = |until| mmorpg_core::Pursuit {
        given_up: vec![mmorpg_core::GivenUp { at: [0; 3], until }],
        ..Default::default()
    };
    assert!(!refused(spot(100)));
    assert!(refused(spot(1_000_000)), "a spot is never known that long");
}
