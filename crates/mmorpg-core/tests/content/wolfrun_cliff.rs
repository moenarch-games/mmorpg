//! The Wolfrun cliff (#1882): two wolves of the woods at its edge and a player 4 m below them.
//! They used to stand there engaged for as long as the player stayed, a free kill from range.
use crate::support;

use mmorpg_core::physics::to_units;
use mmorpg_core::{CreatureAi, CreatureId, EntityRef, ThreatEntry, ZoneId, ZoneSimulation};

/// The Wolfrun pair (#1882), spaced along the ledge so their bodies start apart.
const WOLVES: [(u32, [i32; 3]); 2] = [
    (103, [-5_603, 1_091, -2_062]),
    (104, [-5_637, 1_117, -2_150]),
];
/// The foot of the cliff, 1.5 to 2.5 m from the pair on the map.
const FOOT: [i32; 3] = [-5_546, 730, -1_923];

/// Each wolf's state after every tenth of a second of `seconds`.
fn stand_below(provoked: bool, seconds: u32) -> [Vec<CreatureAi>; 2] {
    let content = mmorpg_greyhaven::content_for_zone(mmorpg_greyhaven::GREYHAVEN_ZONE);
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content).unwrap();
    zone.add_player(1).unwrap();
    support::restore(&mut zone, |state| {
        state.players[0].position = FOOT.map(|axis| axis as f32);
        for (id, at) in WOLVES {
            let wolf = state
                .creatures
                .iter_mut()
                .find(|wolf| wolf.creature_id == CreatureId::new(id))
                .unwrap();
            wolf.position = at.map(|axis| axis as f32);
            if provoked {
                wolf.ai = CreatureAi::Engaged;
                wolf.threat = vec![ThreatEntry {
                    entity: EntityRef::Player(1),
                    threat: 10,
                }];
            }
        }
    });
    let mut seen = [Vec::new(), Vec::new()];
    for _ in 0..seconds * 10 {
        for _ in 0..mmorpg_core::golden::t30(3) {
            zone.advance_tick().unwrap();
        }
        for (seen, (id, _)) in seen.iter_mut().zip(WOLVES) {
            let wolf = support::creature(&zone, CreatureId::new(id));
            if wolf.ai == CreatureAi::Engaged {
                let at = to_units(wolf.position);
                assert!(
                    at[1] - FOOT[1] > mmorpg_core::AGGRO_HEIGHT_UNITS,
                    "wolf {id} left the ledge at {at:?}"
                );
            }
            seen.push(wolf.ai);
        }
    }
    let [x, y, z] = to_units(zone.snapshot().unwrap().players[0].position);
    assert!(
        (x - FOOT[0]).abs() < 50 && (y - FOOT[1]).abs() < 50 && (z - FOOT[2]).abs() < 50,
        "the player stood at the foot: {x}, {y}, {z}"
    );
    seen
}

#[test]
fn wolves_on_the_cliff_ignore_a_player_at_its_foot() {
    for seen in stand_below(false, 30) {
        let engaged = seen.iter().filter(|&&ai| ai == CreatureAi::Engaged).count();
        assert_eq!(engaged, 0, "of {} looks", seen.len());
    }
}

#[test]
fn wolves_shot_from_the_foot_of_the_cliff_go_home_and_stay_there() {
    for seen in stand_below(true, 60) {
        let engaged = seen.iter().filter(|&&ai| ai == CreatureAi::Engaged).count();
        // About five seconds, with the attacks they begin at the edge not counted.
        assert!(
            (50..=120).contains(&engaged),
            "{engaged} of {} looks",
            seen.len()
        );
        // One fight, then home, and no second one.
        assert!(seen[..engaged].iter().all(|&ai| ai == CreatureAi::Engaged));
        assert!(matches!(seen.last(), Some(CreatureAi::Idle { .. })));
    }
}
