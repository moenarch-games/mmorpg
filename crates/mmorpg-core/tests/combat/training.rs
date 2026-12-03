//! Two ordinary Greyhaven characters use the permanent yard through queued inputs.
use crate::support::arena;
use mmorpg_core::ability::ids;
use mmorpg_core::training::{Control, DUMMIES, Outcome};
use mmorpg_core::{CharacterId, EntityRef, ZoneCommand, ZoneId, ZoneSimulation, greyhaven_vale};

const WEST: u16 = 49_152;

fn send(zone: &mut ZoneSimulation, player: u32, cmd: ZoneCommand) {
    let seq = zone
        .snapshot_for_player(player)
        .unwrap()
        .acknowledged_sequence
        + 1;
    zone.apply_command(player, seq, cmd).unwrap();
    zone.advance_tick().unwrap();
}

fn ticks(zone: &mut ZoneSimulation, n: usize) {
    for _ in 0..n {
        zone.advance_tick().unwrap();
    }
}

fn practice(classes: [u8; 2]) -> ZoneSimulation {
    let content = greyhaven_vale::content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
    for player in [1, 2] {
        zone.add_player(player).unwrap();
        assert!(!zone.in_training_yard(player));
        send(
            &mut zone,
            player,
            ZoneCommand::ChooseClass {
                class: classes[(player - 1) as usize],
                sex: 0,
            },
        );
    }
    let mut state = zone.snapshot().unwrap();
    for (p, z) in state.players.iter_mut().zip([200, 15]) {
        p.position = [-465., 90., z as f32];
        p.facing = WEST;
        p.combat.level = 7;
        p.quests.taught = mmorpg_core::apprenticeship::previously_taught(
            p.combat.abilities.class.unwrap().class,
            7,
        );
        p.combat.health = mmorpg_core::unit::player_max_health(7);
    }
    ZoneSimulation::from_snapshot(state, content).unwrap()
}

#[test]
fn offensive_abilities_and_basic_strikes_use_the_three_actual_bodies_and_private_clocks() {
    let mut zone = practice([2, 0]);
    let id = CharacterId::new("yard").unwrap();
    let record = zone.capture_character(1, id.clone()).unwrap();
    for slot in 0..mmorpg_core::MAX_PLAYERS_PER_ZONE {
        let feet = greyhaven_vale::SPAWN_GRID
            .feet(u16::try_from(slot).unwrap())
            .unwrap();
        assert!(
            !mmorpg_core::training::within_yard(feet),
            "spawn slot {slot}"
        );
    }
    for (i, dummy) in DUMMIES.iter().enumerate() {
        let [x, z] = dummy.position;
        assert!(
            greyhaven_vale::road_distance(x, z) > i64::from(greyhaven_vale::ROAD_CLEARANCE_UNITS)
        );
        let entity = EntityRef::Creature(dummy.id);
        let view = zone.snapshot_for_player(1).unwrap();
        let body = view.entities.iter().find(|e| e.entity() == entity).unwrap();
        assert_eq!([body.position[0], body.position[2]], dummy.position);
        let t = zone.content().creature_template(dummy.template).unwrap();
        let h = t.body_half_extents(body.facing)[1];
        assert!(h > 0);
        if i != 1 {
            assert!(
                h < zone
                    .content()
                    .creature_template(DUMMIES[1].template)
                    .unwrap()
                    .body_half_extents(body.facing)[1]
            );
        }
    }
    send(&mut zone, 1, ZoneCommand::Training(Control::RefillResource));
    send(
        &mut zone,
        1,
        ZoneCommand::UseAbility {
            ability: ids::FROST_NOVA.get(),
            target: None,
            facing: Some(WEST),
        },
    );
    let cast = zone
        .snapshot_for_player(1)
        .unwrap()
        .viewer
        .training
        .unwrap();
    assert_eq!(cast.hits, 3, "{cast:?}");
    assert!(
        cast.log
            .iter()
            .all(|a| a.ability == ids::FROST_NOVA.get() && a.damage > 0)
    );
    assert_eq!(
        cast.log.iter().map(|a| u64::from(a.damage)).sum::<u64>(),
        cast.total
    );
    assert_eq!(
        zone.snapshot_for_player(2)
            .unwrap()
            .viewer
            .training
            .unwrap()
            .hits,
        0
    );
    for _ in 0..4 {
        send(
            &mut zone,
            2,
            ZoneCommand::Swing {
                facing: WEST,
                aim: None,
            },
        );
        ticks(&mut zone, 60);
    }
    let ward = zone
        .snapshot_for_player(2)
        .unwrap()
        .viewer
        .training
        .unwrap();
    assert!(
        ward.log
            .iter()
            .any(|a| a.dummy == 2 && a.outcome == Outcome::Block && a.ability == 0),
        "{ward:?}"
    );
    assert_eq!(
        zone.snapshot_for_player(1)
            .unwrap()
            .viewer
            .training
            .unwrap()
            .hits,
        3
    );
    send(
        &mut zone,
        1,
        ZoneCommand::Swing {
            facing: WEST,
            aim: None,
        },
    );
    ticks(&mut zone, 80);
    let mage = zone
        .snapshot_for_player(1)
        .unwrap()
        .viewer
        .training
        .unwrap();
    assert!(
        mage.log.iter().any(|a| a.dummy == 1 && a.ability == 0),
        "{mage:?}"
    );
    send(&mut zone, 1, ZoneCommand::Training(Control::ResetCooldowns));
    send(&mut zone, 1, ZoneCommand::Training(Control::RefillResource));
    let state = zone.snapshot().unwrap();
    let recovered = ZoneSimulation::from_snapshot(state.clone(), zone.content().clone()).unwrap();
    assert_eq!(
        recovered.snapshot_for_player(1).unwrap().viewer.training,
        zone.snapshot_for_player(1).unwrap().viewer.training
    );
    for saved in [
        zone.capture_character(1, id.clone()).unwrap(),
        state
            .capture_character(zone.content(), 1, id.clone())
            .unwrap(),
    ] {
        assert_eq!(
            (saved.resource, saved.global_cooldown, saved.cooldowns),
            (
                record.resource,
                record.global_cooldown,
                record.cooldowns.clone()
            )
        );
        assert_eq!(
            (
                saved.experience,
                saved.copper,
                saved.mastery,
                saved.quests,
                saved.inventory
            ),
            (
                record.experience,
                record.copper,
                record.mastery,
                record.quests.clone(),
                record.inventory.clone()
            )
        );
    }
    send(&mut zone, 1, ZoneCommand::Training(Control::ClearStats));
    assert!(
        zone.snapshot_for_player(1)
            .unwrap()
            .viewer
            .training
            .unwrap()
            .log
            .is_empty()
    );
    send(
        &mut zone,
        1,
        ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 16_384,
        },
    );
    ticks(&mut zone, 160);
    assert!(
        !zone.in_training_yard(1),
        "{:?}",
        zone.snapshot_for_player(1).unwrap().entities[0].position
    );
    send(&mut zone, 1, arena::stand(WEST));
    send(&mut zone, 1, ZoneCommand::Training(Control::ResetCooldowns));
    let outside = zone.snapshot_for_player(1).unwrap();
    assert!(outside.viewer.training.is_none());
    assert!(outside.events.iter().any(|e| matches!(
        e,
        mmorpg_core::ZoneEvent::Error {
            code: mmorpg_core::ErrorCode::OutOfRange,
            ..
        }
    )));
}

#[test]
fn same_tick_delayed_pulse_basic_strike_and_other_caster_keep_their_own_attribution() {
    let mut zone = practice([3, 2]);
    let target = EntityRef::Creature(DUMMIES[1].id);
    send(
        &mut zone,
        1,
        ZoneCommand::UseAbility {
            ability: ids::CORRUPTION.get(),
            target: Some(target),
            facing: Some(WEST),
        },
    );
    ticks(&mut zone, 10);
    send(
        &mut zone,
        1,
        ZoneCommand::Swing {
            facing: WEST,
            aim: None,
        },
    );
    // Recover at the tick before the already-fired spell's next pulse and the basic's contact.
    let mut state = zone.snapshot().unwrap();
    let unit = state
        .creatures
        .iter_mut()
        .find(|c| c.creature_id == DUMMIES[1].id)
        .unwrap();
    let aura = unit
        .abilities
        .auras
        .iter_mut()
        .find(|a| a.ability == ids::CORRUPTION)
        .unwrap();
    let spec = mmorpg_core::ability_by_id(aura.ability)
        .unwrap()
        .aura()
        .unwrap();
    aura.remaining = spec.duration - spec.period + 1;
    state.players[0]
        .combat
        .melee
        .pending
        .as_mut()
        .unwrap()
        .contact = 1;
    let now = state.tick + 1;
    let mut zone = ZoneSimulation::from_snapshot(state, zone.content().clone()).unwrap();
    send(
        &mut zone,
        2,
        ZoneCommand::UseAbility {
            ability: ids::FROST_NOVA.get(),
            target: None,
            facing: Some(WEST),
        },
    );
    let report = |id| {
        zone.snapshot_for_player(id)
            .unwrap()
            .viewer
            .training
            .unwrap()
            .log
            .into_iter()
            .filter(|a| a.tick == now)
            .map(|a| a.ability)
            .collect::<Vec<_>>()
    };
    assert_eq!(report(1), [ids::CORRUPTION.get(), 0]);
    assert_eq!(report(2), [ids::FROST_NOVA.get(); 3]);
}

#[test]
fn a_live_encounter_refuses_refills_and_practice_shots_do_not_survive_departure() {
    let mut zone = practice([3, 0]);
    let mut real = zone.snapshot().unwrap();
    real.players[0].combat.combat_timer = 120;
    let mut live = ZoneSimulation::from_snapshot(real, zone.content().clone()).unwrap();
    send(&mut live, 1, ZoneCommand::Training(Control::RefillResource));
    assert!(
        live.snapshot_for_player(1)
            .unwrap()
            .events
            .iter()
            .any(|e| matches!(
                e,
                mmorpg_core::ZoneEvent::Error {
                    code: mmorpg_core::ErrorCode::InCombat,
                    ..
                }
            ))
    );
    send(
        &mut zone,
        1,
        ZoneCommand::UseAbility {
            ability: ids::CORRUPTION.get(),
            target: None,
            facing: Some(0),
        },
    );
    let owner = EntityRef::Player(1);
    assert!(
        zone.snapshot()
            .unwrap()
            .projectiles
            .iter()
            .any(|shot| shot.owner == owner)
    );
    assert!(
        !zone
            .playerless_snapshot()
            .unwrap()
            .projectiles
            .iter()
            .any(|shot| shot.owner == owner)
    );
    zone.remove_player(1);
    assert!(
        !zone
            .snapshot()
            .unwrap()
            .projectiles
            .iter()
            .any(|shot| shot.owner == owner)
    );
}

#[test]
fn attacking_a_selected_live_target_uses_the_pre_practice_clocks() {
    let zone = practice([2, 0]);
    let mut state = zone.snapshot().unwrap();
    let clocks = &mut state.players[0].combat.abilities;
    clocks.resource = 5;
    clocks.global_cooldown = 30;
    clocks.global_cooldown_total = 30;
    let mut zone = ZoneSimulation::from_snapshot(state, zone.content().clone()).unwrap();
    send(&mut zone, 1, ZoneCommand::Training(Control::ResetCooldowns));
    send(&mut zone, 1, ZoneCommand::Training(Control::RefillResource));
    let practice = zone.snapshot_for_player(1).unwrap().viewer;
    assert_eq!(practice.global_cooldown, 0);
    assert!(practice.resource.unwrap().value > 5);

    let crate_target = EntityRef::Creature(mmorpg_core::CreatureId::new(901));
    send(&mut zone, 1, ZoneCommand::SelectTarget(Some(crate_target)));
    send(
        &mut zone,
        1,
        ZoneCommand::UseAbility {
            ability: ids::FIREBOLT.get(),
            target: None,
            facing: None,
        },
    );
    let view = zone.snapshot_for_player(1).unwrap();
    assert_eq!(view.viewer.target, Some(crate_target));
    assert!(view.viewer.global_cooldown > 0);
    assert_eq!(view.viewer.resource.unwrap().value, 5);
    assert!(view.viewer.cast.is_none());
    assert!(view.events.iter().any(|e| matches!(
        e,
        mmorpg_core::ZoneEvent::Error {
            code: mmorpg_core::ErrorCode::NotReady,
            ..
        }
    )));
}
