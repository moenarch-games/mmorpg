//! Trapper Sela's hunt (#991): the outing runs on the zone's clock with nobody near. A quiet
//! day brings her home with her catch; a confrontation day stands the bear at her hunting
//! ground, and left alone it sends her limping home hurt. A Rogue who kills the bear while she
//! holds her ground turns that day into a catch. Restoring mid-outing places her exactly.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    CreatureLife, DAY_TICKS, EntityKind, EntityRef, NpcId, PostureView, ZONE_START_TIME,
    ZoneCommand, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, hunt};
use support::{arena, classes};

const ROGUE: u8 = 4;
/// Sela's post at the hunters' camp.
const CAMP: [i32; 2] = [-49_000, 78_900];

/// The tick of `time` (ticks since midnight, from 08:00) on zone day `day`.
pub(super) fn tick_at(day: u64, time: u32) -> u64 {
    day * u64::from(DAY_TICKS) + u64::from(time - ZONE_START_TIME)
}

/// The first quiet and the first confrontation day from day 1 on.
fn days() -> (u64, u64) {
    let seed = greyhaven_vale::content().rng_seed();
    let roll = |day| mmorpg_core::hunt::confrontation_day(seed, tick_at(day, ZONE_START_TIME));
    let quiet = (1..).find(|&day| !roll(day)).unwrap();
    let confrontation = (1..).find(|&day| roll(day)).unwrap();
    (quiet, confrontation)
}

/// `zone` restored at `tick`, its state otherwise unchanged.
pub(super) fn at(zone: &ZoneSimulation, tick: u64) -> ZoneSimulation {
    let mut state = zone.snapshot().unwrap();
    state.tick = tick;
    // A corpse left behind has been looted or has rotted by then.
    for creature in &mut state.creatures {
        if matches!(creature.life, CreatureLife::Corpse { .. }) {
            creature.loot = None;
        }
    }
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

fn bear(zone: &ZoneSimulation) -> CreatureLife {
    crate::support::creature(zone, hunt::BEAR).life
}

/// `npc` as a player arriving 4 m beside them now sees them: feet, posture and health.
pub(super) fn observe(zone: &ZoneSimulation, npc: NpcId) -> ([i32; 2], PostureView, u8) {
    let mut zone = at(zone, zone.snapshot().unwrap().tick);
    let [x, z] = zone.npc_placement(npc).unwrap().position;
    zone.add_player(9).unwrap();
    let mut state = zone.snapshot().unwrap();
    let player = state.players.iter_mut().find(|p| p.player_id == 9).unwrap();
    let ground = zone.content().definition().ground_at(x + 400, z);
    player.position = mmorpg_core::physics::from_units([x + 400, ground + 100, z]);
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    // One tick moves their body, and the interest index with it, to where the clock puts them.
    zone.advance_tick().unwrap();
    let view = zone.snapshot_for_player(9).unwrap();
    let seen = view
        .entities
        .iter()
        .find(|e| e.kind == EntityKind::Npc && e.id == npc.get())
        .expect("the NPC is in view");
    (
        [seen.position[0], seen.position[2]],
        seen.flags.posture,
        seen.health_percent,
    )
}

#[test]
fn unwatched_outings_end_by_the_day_and_a_helper_can_turn_a_confrontation() {
    let content = greyhaven_vale::content();
    let outing = content.hunt().unwrap();
    let (arrival, end) = (outing.arrival(CAMP), outing.end(CAMP));
    let walk = arrival - outing.leave;
    let (quiet, confrontation) = days();
    let fresh = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    assert!(matches!(bear(&fresh), CreatureLife::Despawned { .. }));

    // A quiet day: no bear, and she comes home with her catch.
    let mut zone = at(&fresh, tick_at(quiet, arrival) - 1);
    zone.advance_tick().unwrap();
    assert!(matches!(bear(&zone), CreatureLife::Despawned { .. }));
    assert_eq!(
        zone.npc_placement(hunt::HUNTER).unwrap().position,
        hunt::GROUND
    );
    let home = at(&zone, tick_at(quiet, end + walk + 10));
    assert_eq!(
        observe(&home, hunt::HUNTER),
        (CAMP, PostureView::Carrying, 100)
    );

    // A confrontation day with nobody near: the bear stands when she reaches the ground ...
    let mut zone = at(&fresh, tick_at(confrontation, arrival) - 1);
    zone.advance_tick().unwrap();
    assert_eq!(bear(&zone), CreatureLife::Alive);
    let stalking = zone.npc_placement(hunt::HUNTER).unwrap();
    assert_eq!(stalking.position, hunt::GROUND);
    // ... restoring mid-outing places her and the bear exactly, and replays the same ticks ...
    let mut replay = at(&zone, zone.snapshot().unwrap().tick);
    for _ in 0..30 {
        zone.advance_tick().unwrap();
        replay.advance_tick().unwrap();
    }
    assert_eq!(zone.snapshot().unwrap(), replay.snapshot().unwrap());
    // ... leaves once her stalk is over, and she limps home hurt and rests until dusk.
    let mut zone = at(&zone, tick_at(confrontation, end) - 1);
    zone.advance_tick().unwrap();
    assert!(matches!(bear(&zone), CreatureLife::Despawned { .. }));
    let limping = at(&zone, tick_at(confrontation, end + walk / 2));
    let (feet, posture, health) = observe(&limping, hunt::HUNTER);
    assert_eq!((posture, health), (PostureView::Hurt, hunt_injured()));
    assert!(feet != CAMP && feet != hunt::GROUND, "{feet:?}");
    let resting = at(&zone, tick_at(confrontation, end + 2 * walk + 10));
    assert_eq!(
        observe(&resting, hunt::HUNTER),
        (CAMP, PostureView::Hurt, hunt_injured())
    );
    let dusk = at(&zone, tick_at(confrontation, mmorpg_core::DUSK));
    assert_eq!(observe(&dusk, hunt::HUNTER).1, PostureView::Free);

    // The same day, a Rogue kills the bear while she holds her ground: her catch comes home.
    let mut zone = fresh;
    zone.add_player(1).unwrap();
    let zone = classes::at_level(zone, 1, 7);
    let mut zone = at(&zone, tick_at(confrontation, arrival) - 1);
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    let beast = state
        .creatures
        .iter_mut()
        .find(|creature| creature.creature_id == hunt::BEAR)
        .unwrap();
    beast.health = 1;
    let [x, z] = hunt::BEAR_AT;
    let ground = zone.content().definition().ground_at(x + 250, z);
    state.players[0].position = mmorpg_core::physics::from_units([x + 250, ground + 100, z]);
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    let mut sequence = 0;
    let mut command = |zone: &mut ZoneSimulation, command| {
        sequence += 1;
        zone.apply_command(1, sequence, command).unwrap();
        zone.advance_tick().unwrap();
    };
    command(
        &mut zone,
        ZoneCommand::ChooseClass {
            class: ROGUE,
            sex: 0,
        },
    );
    let target = EntityRef::Creature(hunt::BEAR);
    let (facing, _) = arena::aim_at(&zone, 1, target).unwrap();
    command(&mut zone, arena::stand(facing));
    command(
        &mut zone,
        ZoneCommand::UseAbility {
            ability: ids::SINISTER_STRIKE.get(),
            target: Some(target),
            facing: Some(facing),
        },
    );
    for _ in 0..60 {
        zone.advance_tick().unwrap();
    }
    assert!(
        matches!(bear(&zone), CreatureLife::Corpse { .. }),
        "{:?}",
        bear(&zone)
    );
    let home = at(&zone, tick_at(confrontation, end + walk + 10));
    assert_eq!(
        observe(&home, hunt::HUNTER),
        (CAMP, PostureView::Carrying, 100)
    );
}

fn hunt_injured() -> u8 {
    mmorpg_greyhaven::incidents::hunt().injured_health_percent
}

/// The outing's placement by the clock and its outcome.
mod placement {
    use mmorpg_core::authoring::walk_ticks;
    use mmorpg_core::{CreatureId, DUSK, HOUR_TICKS, HuntOutcome, HuntOuting, NpcId, PostureView};

    #[test]
    fn an_outing_walks_out_stalks_and_comes_home_by_its_outcome() {
        mmorpg_greyhaven::install();
        let hunt = HuntOuting {
            hunter: NpcId::new(1),
            leave: 14 * HOUR_TICKS,
            path: vec![[2_400, 0]],
            facing: 16_384,
            stalk: HOUR_TICKS,
            beast: CreatureId::new(1),
        };
        let walk = u32::try_from(walk_ticks(2_400)).unwrap();
        let end = hunt.end([0, 0]);
        let at = |time: u32, outcome| hunt.placement([0, 0], 0, time, || outcome);
        assert_eq!(at(hunt.leave - 1, HuntOutcome::Catch), None);
        let out = at(hunt.leave + walk / 2, HuntOutcome::Catch).unwrap();
        assert_eq!(out.1, PostureView::Hunting);
        assert!(out.0.velocity[0] > 0);
        let ground = at(end - 1, HuntOutcome::Injured).unwrap();
        assert_eq!(
            (ground.0.position, ground.1),
            ([2_400, 0], PostureView::Hunting)
        );
        // With its catch it walks home at pace and dresses it at its post for an hour.
        let home = at(end + walk / 2, HuntOutcome::Catch).unwrap();
        assert_eq!(home.1, PostureView::Carrying);
        assert_eq!(
            at(end + walk + 1, HuntOutcome::Catch).map(|(p, posture)| (p.position, posture)),
            Some(([0, 0], PostureView::Carrying))
        );
        assert_eq!(
            at(
                end + walk + mmorpg_core::incidents::hunt().dress_ticks,
                HuntOutcome::Catch
            ),
            None
        );
        // Hurt, it limps home at half pace and rests until dusk.
        let limp = at(end + walk / 2, HuntOutcome::Injured).unwrap();
        assert_eq!(limp.1, PostureView::Hurt);
        assert!(limp.0.position[0] > home.0.position[0]);
        assert!(limp.0.velocity[0] < 0 && limp.0.velocity[0] > home.0.velocity[0]);
        assert_eq!(
            at(DUSK - 1, HuntOutcome::Injured).map(|(p, posture)| (p.position, posture)),
            Some(([0, 0], PostureView::Hurt))
        );
        assert_eq!(at(DUSK, HuntOutcome::Injured), None);
    }
}
