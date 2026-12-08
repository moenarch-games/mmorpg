//! Body-part hurt volumes (#1539, Atlas 5.2.i1539): every attack lands on its target's head,
//! torso or limbs, which turn with its facing and follow its pose, so a blow has to reach the
//! body drawn and stepping or rolling out of it dodges.
use crate::support;

use std::sync::Arc;

use mmorpg_core::hurt::BodyPart;
use mmorpg_core::{
    CreatureBehaviour, CreatureId, CreatureSpawn, CreatureTemplate, EntityRef, ZoneCommand,
    ZoneContent, ZoneEvent, ZoneId, ZoneSimulation,
};
use support::arena::{self, WOLF};

const NORTH: u16 = 0;
const EAST: u16 = 16_384;
const SOUTH: u16 = 32_768;
const BEAST: EntityRef = EntityRef::Creature(CreatureId::new(1));

/// A wolf at `at` facing `facing`; aggressive with a weak bite, or a sturdy neutral target.
fn content(at: [i32; 2], facing: u16, aggressive: bool) -> Arc<ZoneContent> {
    let template = if aggressive {
        arena::wolf(50_000, [1, 1])
    } else {
        CreatureTemplate {
            behaviour: CreatureBehaviour::Neutral,
            ..arena::wolf(50_000, [1, 1])
        }
    };
    let spawn = CreatureSpawn {
        facing,
        ..arena::spawn(1, WOLF, at)
    };
    Arc::new(
        ZoneContent::new(
            arena::ground(),
            Default::default(),
            vec![template],
            vec![spawn],
            vec![],
            arena::GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(Default::default())
        .unwrap(),
    )
}

fn zone(content: Arc<ZoneContent>) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(5), content).unwrap();
    zone.add_player(1).unwrap();
    zone
}

/// How the player meets each bite.
#[derive(Clone, Copy, PartialEq)]
enum Dodge {
    Stand,
    Roll,
    StepBack,
}

/// The wolf's bites over `ticks` ticks: how many landed and how many missed, the player meeting
/// each as it begins with `dodge`.
fn bites(dodge: Dodge, ticks: u64) -> (u32, u32) {
    let mut zone = zone(content([0, -110], NORTH, true));
    zone.apply_command(1, 1, arena::stand(SOUTH)).unwrap();
    let mut sequence = 1;
    let (mut landed, mut missed) = (0, 0);
    for _ in 0..ticks {
        zone.advance_tick().unwrap();
        for event in zone.snapshot_for_player(1).unwrap().events {
            match event {
                ZoneEvent::CreatureAttackBegan { source: BEAST, .. } if dodge != Dodge::Stand => {
                    sequence += 1;
                    let command = if dodge == Dodge::Roll {
                        ZoneCommand::Roll
                    } else {
                        // Walking back: the beast commits to its bite and holds its ground.
                        ZoneCommand::Move {
                            forward: -1,
                            strafe: 0,
                            facing: SOUTH,
                        }
                    };
                    zone.apply_command(1, sequence, command).unwrap();
                }
                ZoneEvent::DamageTaken { source: BEAST, .. }
                | ZoneEvent::Miss { source: BEAST, .. }
                    if dodge == Dodge::StepBack =>
                {
                    // Back where the wolf stands, for its next bite.
                    sequence += 1;
                    zone.apply_command(1, sequence, arena::stand(SOUTH))
                        .unwrap();
                    if matches!(event, ZoneEvent::DamageTaken { .. }) {
                        landed += 1;
                    } else {
                        missed += 1;
                    }
                }
                ZoneEvent::DamageTaken { source: BEAST, .. } => landed += 1,
                ZoneEvent::Miss { source: BEAST, .. } => missed += 1,
                _ => {}
            }
        }
    }
    (landed, missed)
}

#[test]
fn a_wolf_bites_a_body_standing_still_and_misses_one_rolling_or_stepping_out_of_its_bite() {
    let ticks = mmorpg_core::golden::t30(600) as u64;
    let (landed, missed) = bites(Dodge::Stand, ticks);
    assert!(
        landed >= 4,
        "standing still: {landed} landed, {missed} missed"
    );
    let (landed, missed) = bites(Dodge::Roll, ticks);
    assert_eq!(landed, 0, "rolling back out of each bite: {missed} missed");
    assert!(missed >= 1, "it still bit at the empty air");
    let (landed, missed) = bites(Dodge::StepBack, ticks);
    assert_eq!(landed, 0, "stepping back out of each bite: {missed} missed");
    assert!(missed >= 1, "it still bit at the empty air");
}

/// Whether a Warden at the origin facing south, swinging the sword's first strike, reaches the
/// wolf at `at` facing `facing`.
fn struck(at: [i32; 2], facing: u16) -> bool {
    let mut zone = zone(content(at, facing, false));
    zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 0 })
        .unwrap();
    zone.advance_tick().unwrap();
    zone.apply_command(
        1,
        2,
        ZoneCommand::Swing {
            facing: SOUTH,
            aim: None,
        },
    )
    .unwrap();
    for _ in 0..60 {
        zone.advance_tick().unwrap();
        for event in zone.snapshot_for_player(1).unwrap().events {
            if let ZoneEvent::AttackPerformed {
                source: EntityRef::Player(1),
                target,
            } = event
            {
                return target == Some(BEAST);
            }
        }
    }
    panic!("the strike never reached its contact");
}

#[test]
fn a_blade_reaches_a_head_turned_toward_it_where_the_same_body_broadside_is_out_of_reach() {
    // 1.8 m south: the wolf's head, 0.8 m ahead of its centre, is in the sword's reach when it
    // faces the Warden; broadside its nearest volume is its flank, out of it.
    let at = [0, -180];
    assert!(struck(at, NORTH), "head-on");
    assert!(!struck(at, EAST), "broadside");
    // Closer, its flank is in reach too.
    assert!(struck([0, -120], EAST), "broadside, closer");
}

/// The centre of the last volume of `part` the debug view lists for `unit`: a joint chain's
/// tip, the head itself past the neck (#1718).
fn part_centre(zone: &ZoneSimulation, unit: EntityRef, part: BodyPart) -> [i32; 3] {
    let debug = zone.hitbox_debug();
    let body = debug
        .bodies
        .iter()
        .find(|body| body.entity == unit)
        .expect("the unit's body");
    let volume = body
        .volumes
        .iter()
        .rfind(|volume| volume.part == part)
        .expect("the part");
    let [a, b] = volume.ends;
    [0, 1, 2].map(|axis| (a[axis] + b[axis]) / 2)
}

#[test]
fn volumes_turn_with_the_facing_and_a_roll_tucks_the_head_low() {
    // A wolf's head lies ahead of its centre, along its facing.
    let north = zone(content([0, -500], NORTH, false));
    let east = zone(content([0, -500], EAST, false));
    let head = part_centre(&north, BEAST, BodyPart::Head);
    assert!(head[2] > -440 && head[0].abs() < 10, "{head:?}");
    let head = part_centre(&east, BEAST, BodyPart::Head);
    assert!(head[0] > 60 && (head[2] + 500).abs() < 10, "{head:?}");
    // Every humanoid volume of a standing player lies within its body's height; a roll brings
    // its head down to the ground mid-tumble (#516) and up again as it ends, following its
    // measured track tick by tick (#1604).
    let mut zone = zone(content([0, -2_000], NORTH, false));
    zone.advance_tick().unwrap();
    let player = EntityRef::Player(1);
    let standing = part_centre(&zone, player, BodyPart::Head)[1];
    assert!(standing > 130, "head at {standing}");
    zone.apply_command(1, 1, ZoneCommand::Roll).unwrap();
    let mut heads = Vec::new();
    for _ in 0..mmorpg_core::roll::ROLL_TICKS + 2 {
        zone.advance_tick().unwrap();
        heads.push(part_centre(&zone, player, BodyPart::Head)[1]);
    }
    let lowest = heads.iter().copied().min().unwrap();
    assert!(
        lowest < standing - 120,
        "standing {standing}, rolling {heads:?}"
    );
    assert!(
        heads.last().unwrap() > &(standing - 15),
        "up again: {heads:?}"
    );
    let debug = zone.hitbox_debug();
    let body = debug
        .bodies
        .iter()
        .find(|body| body.entity == player)
        .unwrap();
    assert_eq!(
        body.volumes.len(),
        18,
        "the joint-chain skeleton (#1718): two trunk segments, the neck, the head's ball, and \
         each arm's collarbone, upper arm, forearm and hand and each leg's thigh, shin and foot"
    );
}

/// After a roll and a landing the zone's volumes follow the body both clients still draw
/// finishing them (#1692): the roll's track runs on past the roll, its frame easing back from
/// the roll's travel to the facing, the landing's past its recovery; a step ends either at
/// once, and a restored zone follows a tail on.
#[test]
fn a_roll_and_a_landing_keep_their_tails_until_the_body_moves() {
    use mmorpg_core::hurt::HurtTrack;
    let player = EntityRef::Player(1);
    let mut zone = zone(content([0, -2_000], NORTH, false));
    zone.advance_tick().unwrap();
    zone.apply_command(1, 1, ZoneCommand::Roll).unwrap();
    let rolled = u64::from(mmorpg_core::roll::ROLL_TICKS);
    let mut tail = Vec::new();
    for _ in 0..rolled + 120 {
        zone.advance_tick().unwrap();
        match zone.hurt_track(player) {
            Some((HurtTrack::Roll, tick, yaw)) if tick >= rolled => tail.push((tick, yaw)),
            Some((HurtTrack::Roll, ..)) => assert!(tail.is_empty(), "the roll resumed"),
            _ => {}
        }
    }
    assert!(tail.len() > 30, "the roll's tail: {tail:?}");
    assert_eq!(tail[0].0, rolled, "the tail begins as the roll ends");
    // A standing roll goes straight back: its tail turns from there to the facing.
    let off = |yaw: u16| i32::from(yaw.cast_signed()).abs();
    assert!(off(tail[0].1) > 28_000, "{tail:?}");
    assert!(off(tail.last().unwrap().1) < 1_000, "{tail:?}");
    assert!(
        tail.windows(2).all(|pair| off(pair[1].1) <= off(pair[0].1)),
        "{tail:?}"
    );
    // A jump lands, and its landing's track runs on past its recovery until the body steps.
    zone.apply_command(1, 2, ZoneCommand::Jump).unwrap();
    let recovery = u64::from(mmorpg_core::LANDING_RECOVERY_TICKS);
    let mut landed = None;
    for _ in 0..200 {
        zone.advance_tick().unwrap();
        if let Some((HurtTrack::Land, tick, _)) = zone.hurt_track(player)
            && tick >= recovery + 10
        {
            landed = Some(tick);
            break;
        }
    }
    assert!(landed.is_some(), "the landing's tail");
    // A restored zone follows the tail on.
    let content = Arc::clone(zone.content());
    let mut restored = ZoneSimulation::from_snapshot(zone.snapshot().unwrap(), content).unwrap();
    zone.advance_tick().unwrap();
    restored.advance_tick().unwrap();
    assert_eq!(zone.hurt_track(player), restored.hurt_track(player));
    zone.apply_command(
        1,
        3,
        ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: NORTH,
        },
    )
    .unwrap();
    for _ in 0..3 {
        zone.advance_tick().unwrap();
    }
    zone.apply_command(
        1,
        4,
        ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: NORTH,
        },
    )
    .unwrap();
    for _ in 0..20 {
        zone.advance_tick().unwrap();
        assert!(
            !matches!(zone.hurt_track(player), Some((HurtTrack::Land, ..))),
            "a step ends the landing's tail for good"
        );
    }
}

/// A beast on the move follows its measured gait loop (#1692), keyed by its gait clock, which
/// both clients phase the drawn gait by: a wolf chasing runs, one standing loops its idle
/// (#1762).
#[test]
fn a_chasing_wolf_follows_its_run_loop_by_its_gait_clock() {
    use mmorpg_core::hurt::{BodyPlan, Gait, HurtTrack, gait_clock};
    let mut zone = zone(content([-900, 0], EAST, true));
    zone.apply_command(1, 1, arena::stand(NORTH)).unwrap();
    assert_eq!(
        zone.hurt_track(BEAST),
        Some((
            HurtTrack::Gait(BodyPlan::Wolf, Gait::Idle),
            gait_clock(zone.current_tick(), 1),
            EAST
        )),
        "standing at its spawn"
    );
    let mut ran = 0;
    for _ in 0..120 {
        zone.advance_tick().unwrap();
        if let Some((HurtTrack::Gait(_, gait), clock, _)) = zone.hurt_track(BEAST) {
            assert_eq!(clock, gait_clock(zone.current_tick(), 1));
            if gait == Gait::Run {
                ran += 1;
            }
        }
    }
    assert!(ran > 10, "the wolf ran its loop {ran} ticks");
}

/// A beast standing out of a fight loops its rest where its model has one, as both clients draw
/// it (#1762): a stag grazes, keyed by its gait clock; once it fights it stands in its idle.
#[test]
fn a_calm_stag_grazes_and_a_fighting_one_stands_in_its_idle() {
    use mmorpg_core::hurt::{BodyPlan, Gait, HurtTrack, gait_clock};
    let stag = |at: [i32; 2], behaviour| {
        let template = CreatureTemplate {
            family: mmorpg_core::CreatureFamily::Stag,
            behaviour,
            ..arena::wolf(50_000, [1, 1])
        };
        let spawn = CreatureSpawn {
            facing: SOUTH,
            ..arena::spawn(1, WOLF, at)
        };
        Arc::new(
            ZoneContent::new(
                arena::ground(),
                Default::default(),
                vec![template],
                vec![spawn],
                vec![],
                arena::GRAVEYARD,
            )
            .unwrap()
            .with_creature_abilities(Default::default())
            .unwrap(),
        )
    };
    let mut calm = zone(stag([-900, 0], CreatureBehaviour::Neutral));
    calm.apply_command(1, 1, arena::stand(NORTH)).unwrap();
    for _ in 0..30 {
        calm.advance_tick().unwrap();
        assert_eq!(
            calm.hurt_track(BEAST),
            Some((
                HurtTrack::Gait(BodyPlan::Stag, Gait::Rest),
                gait_clock(calm.current_tick(), 1),
                SOUTH
            ))
        );
    }
    let mut fight = zone(stag([0, -110], CreatureBehaviour::Aggressive));
    fight.apply_command(1, 1, arena::stand(SOUTH)).unwrap();
    let mut idle = 0;
    for _ in 0..240 {
        fight.advance_tick().unwrap();
        // The clients draw the rest by the projected flag.
        let fighting = fight
            .snapshot_for_player(1)
            .unwrap()
            .entities
            .iter()
            .any(|record| record.entity() == BEAST && record.flags.in_combat);
        match fight.hurt_track(BEAST) {
            Some((HurtTrack::Gait(_, Gait::Rest), ..)) => {
                assert!(!fighting, "a fighting stag never grazes");
            }
            Some((HurtTrack::Gait(_, Gait::Idle), ..)) => {
                assert!(fighting, "a calm stag grazes");
                idle += 1;
            }
            _ => {}
        }
    }
    assert!(idle > 0, "the fighting stag stood in its idle");
}
