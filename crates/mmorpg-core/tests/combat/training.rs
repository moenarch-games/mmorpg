//! Two ordinary Greyhaven characters use the permanent yard through queued inputs.
use mmorpg_core::ability::ids;
use mmorpg_core::training::{Control, Dummy, Journal, Outcome, Range, ResourceClock, Session};
use mmorpg_core::{
    CharacterId, EntityRef, ErrorCode, ZoneCommand, ZoneEvent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

const WEST: u16 = 49_152;

/// Greyhaven Outpost's practice dummies (`content/greyhaven/practice-yard.json`).
fn dummies() -> [Dummy; 3] {
    greyhaven_vale::practice_yard::practice_yard().dummies
}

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
            !greyhaven_vale::practice_yard::practice_yard().contains(feet),
            "spawn slot {slot}"
        );
    }
    for (i, dummy) in dummies().iter().enumerate() {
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
                    .creature_template(dummies()[1].template)
                    .unwrap()
                    .body_half_extents(body.facing)[1]
            );
        }
    }
    let mut local = Range::new(
        &zone.snapshot_for_player(1).unwrap(),
        zone.content().clone(),
    )
    .unwrap();
    let mut other = Range::new(
        &zone.snapshot_for_player(2).unwrap(),
        zone.content().clone(),
    )
    .unwrap();
    local
        .submit(ZoneCommand::Training(Control::RefillResource))
        .unwrap();
    local
        .submit(ZoneCommand::UseAbility {
            ability: ids::FROST_NOVA.get(),
            target: None,
            facing: Some(WEST),
        })
        .unwrap();
    ticks(&mut zone, 1);
    let mut private = zone.snapshot_for_player(1).unwrap();
    local.present(&mut private, true).unwrap();
    let cast = private.viewer.training.as_ref().unwrap();
    assert_eq!(cast.hits, 3, "{cast:?}");
    assert_eq!(
        cast.log
            .iter()
            .map(|a| a.dummy)
            .collect::<std::collections::BTreeSet<_>>(),
        [0, 1, 2].into()
    );
    assert!(
        cast.log
            .iter()
            .all(|a| a.ability == ids::FROST_NOVA.get() && a.damage > 0)
    );
    assert_eq!(
        cast.log.iter().map(|a| u64::from(a.damage)).sum::<u64>(),
        cast.total
    );
    assert_eq!(u64::from(cast.rolling), cast.total);
    let mut independent = zone.snapshot_for_player(2).unwrap();
    other.present(&mut independent, true).unwrap();
    assert_eq!(independent.viewer.training.unwrap().hits, 0);
    assert!(
        !independent
            .events
            .iter()
            .any(|e| matches!(e, ZoneEvent::DamageDealt { .. }))
    );

    let selected = EntityRef::Creature(dummies()[1].id);
    local
        .submit(ZoneCommand::SelectTarget(Some(selected)))
        .unwrap();
    local
        .submit(ZoneCommand::Swing {
            facing: 16_384,
            aim: Some(0),
        })
        .unwrap();
    for _ in 0..80 {
        ticks(&mut zone, 1);
        private = zone.snapshot_for_player(1).unwrap();
        local.present(&mut private, true).unwrap();
    }
    assert!(
        private
            .viewer
            .training
            .as_ref()
            .unwrap()
            .log
            .iter()
            .any(|hit| { hit.dummy == 1 && hit.ability == 0 && hit.outcome == Outcome::Miss })
    );
    local
        .submit(ZoneCommand::Training(Control::ResetCooldowns))
        .unwrap();
    local
        .submit(ZoneCommand::Training(Control::RefillResource))
        .unwrap();
    ticks(&mut zone, 1);
    let raw = zone.snapshot_for_player(1).unwrap();
    private = raw.clone();
    local.present(&mut private, true).unwrap();
    assert_eq!(private.viewer.global_cooldown, 0);
    assert_eq!(private.cooldowns, []);
    assert!({
        let resource = private.viewer.resource.unwrap();
        resource.value == resource.max
    });
    assert_eq!(raw.viewer.training.unwrap().hits, 0);

    let after = zone.capture_character(1, id).unwrap();
    assert_eq!(
        (
            after.experience,
            after.copper,
            after.mastery,
            after.quests,
            after.inventory,
            after.health
        ),
        (
            record.experience,
            record.copper,
            record.mastery,
            record.quests,
            record.inventory,
            record.health
        )
    );
    assert!(
        zone.snapshot()
            .unwrap()
            .players
            .iter()
            .all(|p| p.combat.training.is_none())
    );
}

#[test]
fn a_shot_through_each_dummys_torso_hits_but_its_outstretched_arm_does_not() {
    let training = practice([2, 0]);
    let content = training.content().clone();
    let state = training.snapshot().unwrap();
    for (index, (dummy, sleeve_offset)) in dummies().iter().zip([40., 75., -55.]).enumerate() {
        let aim = |offset: f32| {
            let mut placed = state.clone();
            // Straight west, close enough that a sleeve shot is outside the 15-degree centre aim.
            placed.players[0].position = [-490., 90., dummy.position[1] as f32 + offset];
            let mut zone = ZoneSimulation::from_snapshot(placed, content.clone()).unwrap();
            let mut view = zone.snapshot_for_player(1).unwrap();
            let mut range = Range::new(&view, content.clone()).unwrap();
            range
                .submit(ZoneCommand::Training(Control::RefillResource))
                .unwrap();
            range
                .submit(ZoneCommand::UseAbility {
                    ability: ids::FIREBOLT.get(),
                    target: None,
                    facing: Some(WEST),
                })
                .unwrap();
            let mut fired = false;
            for _ in 0..usize::from(mmorpg_core::TICK_HZ) * 3 {
                zone.advance_tick().unwrap();
                view = zone.snapshot_for_player(1).unwrap();
                range.present(&mut view, true).unwrap();
                fired |= view.events.iter().any(|event| matches!(event, ZoneEvent::AbilityUsed { ability, .. } if *ability == ids::FIREBOLT));
            }
            assert!(fired);
            view.viewer.training.unwrap()
        };
        let centre = aim(0.);
        assert_eq!(
            centre.hits,
            1,
            "dummy {} should take a centred hit",
            dummy.id.get()
        );
        assert_eq!(usize::from(centre.log[0].dummy), index);
        let sleeve = aim(sleeve_offset);
        assert_eq!(
            sleeve.total,
            0,
            "dummy {} should not take sleeve damage",
            dummy.id.get()
        );
    }
}

#[test]
fn the_host_refuses_training_resets_and_forged_dummy_targets_before_paying_or_resolving() {
    let zone = practice([2, 0]);
    let content = zone.content().clone();
    let mut record = zone.snapshot().unwrap();
    let clocks = &mut record.players[0].combat.abilities;
    clocks.resource = 5;
    // Longer than the queue window (#1764), so the last press is refused rather than queued.
    clocks.global_cooldown = 90;
    clocks.global_cooldown_total = 90;
    let mut control = ZoneSimulation::from_snapshot(record.clone(), content.clone()).unwrap();
    let mut host = ZoneSimulation::from_snapshot(record, content).unwrap();
    let target = EntityRef::Creature(dummies()[1].id);
    for command in [
        ZoneCommand::Training(Control::ResetCooldowns),
        ZoneCommand::Training(Control::RefillResource),
        ZoneCommand::SelectTarget(Some(target)),
        ZoneCommand::UseAbility {
            ability: ids::FIREBOLT.get(),
            target: Some(target),
            facing: Some(WEST),
        },
    ] {
        send(&mut host, 1, command);
        ticks(&mut control, 1);
        let refused = host.snapshot_for_player(1).unwrap();
        let ordinary = control.snapshot_for_player(1).unwrap();
        assert_eq!(refused.viewer, ordinary.viewer);
        assert!(refused.events.iter().any(|e| matches!(
            e,
            ZoneEvent::Error {
                code: ErrorCode::NotAttackable,
                ..
            }
        )));
        assert!(refused.projectiles.is_empty());
    }
    let forged_death = host.current_tick();
    send(
        &mut host,
        1,
        ZoneCommand::Loot(mmorpg_core::LootClaim {
            creature: dummies()[1].id,
            died_at: forged_death,
        }),
    );
    ticks(&mut control, 1);
    let refused = host.snapshot_for_player(1).unwrap();
    let ordinary = control.snapshot_for_player(1).unwrap();
    assert_eq!(refused.viewer, ordinary.viewer);
    assert_eq!(refused.inventory, ordinary.inventory);
    assert!(refused.loot.is_none());
    assert!(refused.events.iter().any(|e| matches!(
        e,
        ZoneEvent::Error {
            code: ErrorCode::InvalidLoot,
            ..
        }
    )));

    let crate_target = EntityRef::Creature(mmorpg_core::CreatureId::new(901));
    send(&mut host, 1, ZoneCommand::SelectTarget(Some(crate_target)));
    send(
        &mut host,
        1,
        ZoneCommand::UseAbility {
            ability: ids::FIREBOLT.get(),
            target: None,
            facing: None,
        },
    );
    let view = host.snapshot_for_player(1).unwrap();
    assert_eq!(view.viewer.target, Some(crate_target));
    assert!(view.viewer.global_cooldown > 0);
    assert_eq!(view.viewer.resource.unwrap().value, 5);
    assert_eq!(view.viewer.cast, None);
    assert!(view.events.iter().any(|e| matches!(
        e,
        ZoneEvent::Error {
            code: ErrorCode::NotReady,
            ..
        }
    )));
}

#[test]
fn recovery_drops_legacy_practice_and_restores_the_saved_ordinary_clocks() {
    let zone = practice([2, 0]);
    let mut state = zone.snapshot().unwrap();
    let mut journal = Journal::default();
    journal.view.started = state.tick;
    state.players[0].combat.training = Some(Box::new(Session {
        resource: ResourceClock {
            value: 5,
            ..Default::default()
        },
        global_cooldown: 30,
        global_cooldown_total: 30,
        cooldowns: Vec::new(),
        swing_timer: 10,
        journal,
    }));
    let restored = ZoneSimulation::from_snapshot(state, zone.content().clone()).unwrap();
    let after = restored.snapshot().unwrap();
    assert!(after.players[0].combat.training.is_none());
    assert_eq!(after.players[0].combat.abilities.resource, 5);
    assert_eq!(after.players[0].combat.abilities.global_cooldown, 30);
    assert_eq!(after.players[0].combat.swing_timer, 10);
}
