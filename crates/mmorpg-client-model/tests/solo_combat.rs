use std::sync::Arc;

use mmorpg_client_model::prediction::PredictedMovement;
use mmorpg_core::{
    ClassChoice, CreatureId, CreatureSpawn, EntityRef, PlayerClass, Sex, SpawnGrid, StaticCollider,
    StrikeAim, StrikeHeight, StrikeSide, ZoneAreas, ZoneCommand, ZoneContent, ZoneDefinition,
    ZoneEvent, ZoneId, ZoneSimulation, ZoneSnapshot, ability::ids::HEROIC_STRIKE,
};
use mmorpg_greyhaven::greyhaven_vale;

const ZONE: ZoneId = ZoneId::new(1);
const WOLF: EntityRef = EntityRef::Creature(CreatureId::new(108));

fn fighter() -> (Arc<ZoneContent>, ZoneSimulation) {
    fighter_with_timing(None)
}

fn fighter_with_timing(
    timing: Option<mmorpg_core::TimedCombat>,
) -> (Arc<ZoneContent>, ZoneSimulation) {
    let terrain = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [0, 0],
            columns: 8,
            spacing: 300,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [10_000, 50, 10_000],
        }],
    )
    .unwrap();
    let timber_wolf = greyhaven_vale::units::templates::TIMBER_WOLF;
    let mut wolf = greyhaven_vale::content()
        .creature_template(timber_wolf)
        .unwrap()
        .clone();
    wolf.behaviour = mmorpg_core::CreatureBehaviour::Neutral;
    let content = ZoneContent::new(
        terrain,
        ZoneAreas::default(),
        vec![wolf],
        vec![CreatureSpawn {
            id: CreatureId::new(108),
            template: timber_wolf,
            position: [0, 130],
            facing: 32768,
            wander_radius: 0,
            levels: Some([1, 1]),
        }],
        vec![],
        [0, 0],
    )
    .unwrap()
    .with_creature_abilities(Vec::new())
    .unwrap();
    let content = Arc::new(match timing {
        Some(timing) => content.with_timed_combat(timing).unwrap(),
        None => content,
    });
    let mut zone = ZoneSimulation::with_content(ZONE, Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    let mut canonical = zone.snapshot().unwrap();
    let combat = &mut canonical.players[0].combat;
    combat.abilities.class = Some(ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Male,
    });
    combat.abilities.resource = 50;
    combat.target = Some(WOLF);
    combat.weapon_drawn = true;
    // The class choice above skips the command that hands out the starter kit, and an empty main
    // hand fights unarmed (#1884): put the Warden's kit in hand as a class choice would.
    let mut slots = *canonical.players[0].equipment.slots();
    for item in mmorpg_greyhaven::class_starter_items(PlayerClass::Warden) {
        let slot = mmorpg_core::item_template(item)
            .and_then(|template| template.slot)
            .unwrap();
        slots[usize::from(slot.index())] = Some(item);
    }
    canonical.players[0].equipment = mmorpg_core::Equipment::from_slots(slots).unwrap();
    (
        Arc::clone(&content),
        ZoneSimulation::from_snapshot(canonical, content).unwrap(),
    )
}

fn predict(content: &Arc<ZoneContent>, snapshot: &ZoneSnapshot) -> PredictedMovement {
    let mut client = PredictedMovement::new(ZONE, Arc::clone(content)).unwrap();
    client.enable_solo_combat(content);
    client.reconcile_snapshot(snapshot).unwrap();
    client.observe_combat(snapshot);
    client
}

const fn slash(facing: u16) -> ZoneCommand {
    ZoneCommand::DirectedStrike {
        ability: HEROIC_STRIKE.get(),
        facing,
        aim: StrikeAim::new(StrikeSide::Centre, StrikeHeight::Low),
    }
}

#[test]
fn the_aimed_slash_predicts_contact_and_only_suppresses_its_matching_visual_confirmation() {
    let (content, mut zone) = fighter();
    let initial = zone.snapshot_for_player(1).unwrap();
    let mut client = predict(&content, &initial);
    client.sent(1, slash(0)).unwrap();
    let tentative = client.combat_overlay();
    let impact = tentative.impact.unwrap();
    assert_eq!(impact.target, WOLF);
    assert!(impact.damage > 0);
    assert_ne!(impact.geometry.offset, [0; 3]);
    assert!(impact.geometry.yaw < 1024);
    assert!(tentative.target_health.unwrap().1 > 0.);
    assert!(tentative.resource.unwrap() < 50.);
    assert_eq!(zone.snapshot_for_player(1).unwrap(), initial);
    assert_eq!(
        mmorpg_client_model::solo_combat::CombatOverlay::from_components(&tentative.components()),
        tentative
    );

    zone.apply_command(1, 1, slash(0)).unwrap();
    zone.advance_tick().unwrap();
    let confirmed = zone.snapshot_for_player(1).unwrap();
    assert!(
        confirmed
            .events
            .iter()
            .any(|event| matches!(event, ZoneEvent::StrikeContact { target: WOLF, .. })),
        "authority still supplies the landed contact"
    );
    let presented = client.observe_combat(&confirmed);
    assert!(matches!(
        confirmed.events[presented.start.unwrap().0],
        ZoneEvent::StrikeSwept {
            target: Some(WOLF),
            ..
        }
    ));
    assert!(matches!(
        confirmed.events[presented.impact.unwrap().0],
        ZoneEvent::DamageDealt { target: WOLF, .. }
    ));
    assert!(client.combat_overlay().impact.is_none());
    assert_eq!(client.observe_combat(&confirmed), Default::default());
    let resumed = predict(&content, &confirmed);
    assert!(resumed.combat_overlay().impact.is_none());
    for _ in 0..6 {
        client.step().unwrap();
    }
    assert_eq!(client.combat_overlay(), Default::default());
}

#[test]
fn a_miss_and_a_denial_drop_tentative_cues_without_manufacturing_an_outcome() {
    let (content, mut zone) = fighter();
    let initial = zone.snapshot_for_player(1).unwrap();
    let mut whiff = predict(&content, &initial);
    whiff.sent(1, slash(32768)).unwrap();
    assert!(whiff.combat_overlay().swing.is_some());
    assert!(whiff.combat_overlay().impact.is_none());
    assert!(whiff.combat_overlay().resource.unwrap() < 50.);

    let mut client = predict(&content, &initial);
    client.sent(1, slash(0)).unwrap();
    let predicted = client.combat_overlay().target_health.unwrap().1;
    let mut invalid = zone.snapshot().unwrap();
    invalid.players[0].combat.abilities.resource = 0;
    zone = ZoneSimulation::from_snapshot(invalid, Arc::clone(&content)).unwrap();
    zone.apply_command(1, 1, slash(0)).unwrap();
    zone.advance_tick().unwrap();
    let denied = zone.snapshot_for_player(1).unwrap();
    assert!(
        denied
            .events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Error { .. }))
    );
    assert_eq!(client.observe_combat(&denied), Default::default());
    assert!(client.combat_overlay().impact.is_none());
    client.step().unwrap();
    assert!(client.combat_overlay().target_health.unwrap().1 > predicted);
    assert_eq!(client.observe_combat(&initial), Default::default());

    zone.add_player(2).unwrap();
    let shared = zone.snapshot_for_player(1).unwrap();
    let mut shared_client = predict(&content, &shared);
    shared_client
        .sent(
            2,
            ZoneCommand::Swing {
                facing: 0,
                aim: None,
            },
        )
        .unwrap();
    assert_eq!(shared_client.combat_overlay(), Default::default());
}

#[test]
fn the_basic_slash_uses_the_wolfs_current_projection_at_contact() {
    let (content, zone) = fighter();
    let initial = zone.snapshot_for_player(1).unwrap();
    let mut client = predict(&content, &initial);
    let swing = ZoneCommand::Swing {
        facing: 0,
        aim: None,
    };
    client.sent(1, swing).unwrap();
    let starts = client.combat_overlay().swing.unwrap();
    assert!(client.combat_overlay().impact.is_none());
    for _ in 0..starts.contact_ticks {
        client.step().unwrap();
    }
    assert!(client.combat_overlay().impact.is_some());

    let mut moved = initial.clone();
    moved.tick += 1;
    let wolf = moved
        .entities
        .iter_mut()
        .find(|unit| unit.entity() == WOLF)
        .unwrap();
    wolf.position[2] += 350;
    wolf.velocity[2] = 15;
    let mut client = predict(&content, &initial);
    client.sent(1, swing).unwrap();
    client.observe_combat(&moved);
    client.observe_combat(&initial);
    for _ in 0..starts.contact_ticks {
        client.step().unwrap();
    }
    assert!(client.combat_overlay().impact.is_none());
}

#[test]
fn a_dodge_input_retires_contact_during_a_local_wind_up() {
    let (content, zone) = fighter();
    let initial = zone.snapshot_for_player(1).unwrap();
    let mut client = predict(&content, &initial);
    client
        .sent(
            1,
            ZoneCommand::Swing {
                facing: 0,
                aim: None,
            },
        )
        .unwrap();
    let contact = client.combat_overlay().swing.unwrap().contact_ticks;
    client.sent(2, ZoneCommand::Roll).unwrap();
    for _ in 0..contact {
        client.step().unwrap();
    }
    assert!(client.combat_overlay().impact.is_none());
}

#[test]
fn the_timed_aimed_slash_contacts_in_the_same_slice_as_the_zone() {
    let (content, mut zone) = fighter_with_timing(Some(mmorpg_core::TimedCombat::ARENA));
    let initial = zone.snapshot_for_player(1).unwrap();
    let mut client = predict(&content, &initial);
    client.sent(1, slash(0)).unwrap();
    zone.apply_command(1, 1, slash(0)).unwrap();
    let attempt = client.combat_overlay().swing.unwrap();
    assert!(attempt.active_ticks > 1);
    assert!(client.combat_overlay().resource.unwrap() < 50.);

    for tick in 1..=attempt.contact_ticks + attempt.active_ticks {
        client.step().unwrap();
        zone.advance_tick().unwrap();
        let authoritative = zone.snapshot_for_player(1).unwrap();
        let contact = authoritative
            .events
            .iter()
            .any(|event| matches!(*event, ZoneEvent::DamageDealt { target: WOLF, .. }));
        assert_eq!(
            contact,
            client.combat_overlay().impact.is_some(),
            "slice {tick}"
        );
        let presented = client.observe_combat(&authoritative);
        if tick == 1 {
            assert!(matches!(
                authoritative.events[presented.start.unwrap().0],
                ZoneEvent::SwingBegan { .. }
            ));
        }
        if contact {
            assert!(presented.impact.is_some());
            return;
        }
    }
    panic!("expected an authored slice to make contact");
}

#[test]
fn the_same_input_keeps_the_host_result_and_tick_work_in_both_modes() {
    let (content, mut predicted_host) = fighter_with_timing(Some(mmorpg_core::TimedCombat::ARENA));
    let before = predicted_host.snapshot().unwrap();
    let mut baseline_host = ZoneSimulation::from_snapshot(before, Arc::clone(&content)).unwrap();

    let mut predicted = predict(&content, &predicted_host.snapshot_for_player(1).unwrap());
    let mut baseline = PredictedMovement::new(ZONE, content).unwrap();
    baseline
        .reconcile_snapshot(&baseline_host.snapshot_for_player(1).unwrap())
        .unwrap();

    for (client, host) in [
        (&mut predicted, &mut predicted_host),
        (&mut baseline, &mut baseline_host),
    ] {
        client.sent(1, slash(0)).unwrap();
        host.apply_command(1, 1, slash(0)).unwrap();
    }
    for _ in 0..30 {
        predicted.step().unwrap();
        baseline.step().unwrap();
        predicted_host.advance_tick().unwrap();
        baseline_host.advance_tick().unwrap();
        assert_eq!(predicted_host.tick_work(), baseline_host.tick_work());
        let next = predicted_host.snapshot_for_player(1).unwrap();
        assert_eq!(next, baseline_host.snapshot_for_player(1).unwrap());
        predicted.observe_combat(&next);
        baseline.observe_combat(&next);
    }
    assert_eq!(
        predicted_host.snapshot().unwrap(),
        baseline_host.snapshot().unwrap()
    );
    assert_eq!(baseline.solo_combat_work().contacts_tested, 0);
    assert!(predicted.solo_combat_work().contacts_tested > 0);
}
