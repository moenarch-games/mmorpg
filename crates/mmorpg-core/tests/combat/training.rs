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

fn practice() -> ZoneSimulation {
    let content = greyhaven_vale::content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
    for player in [1, 2] {
        zone.add_player(player).unwrap();
        assert!(!zone.in_training_yard(player));
        send(
            &mut zone,
            player,
            ZoneCommand::ChooseClass {
                class: if player == 1 { 2 } else { 0 },
                sex: 0,
            },
        );
    }
    let mut state = zone.snapshot().unwrap();
    for (p, z) in state.players.iter_mut().zip([200, 15]) {
        p.position = [-465., 90., z as f32];
        p.facing = WEST;
        p.combat.level = 7;
        p.combat.health = mmorpg_core::unit::player_max_health(7);
    }
    ZoneSimulation::from_snapshot(state, content).unwrap()
}

#[test]
fn offensive_abilities_and_basic_strikes_use_the_three_actual_bodies_and_private_clocks() {
    let mut zone = practice();
    let id = CharacterId::new("yard").unwrap();
    let record = zone.capture_character(1, id.clone()).unwrap();
    for (i, dummy) in DUMMIES.iter().enumerate() {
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
