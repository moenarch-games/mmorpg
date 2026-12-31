//! Two ordinary Greyhaven characters use the permanent yard through queued inputs.
use mmorpg_core::ability::ids;
use mmorpg_core::training::{Control, Dummy, Journal, Range, ResourceClock, Session};
use mmorpg_core::{
    CharacterId, EntityRef, ErrorCode, FightAim, FightInput, ZoneCommand, ZoneEvent, ZoneId,
    ZoneSimulation, ZoneSnapshot,
};
use mmorpg_greyhaven::greyhaven_vale;

const WEST: u16 = 49_152;
/// The Arcanist's slots of Frost Breath and Fire Blast (`content/fight/classes/arcanist.json`).
const FROST_BREATH: u8 = 0;
const FIRE_BLAST: u8 = 1;

/// Class slot `slot` along `yaw`, level.
fn slot(slot: u8, yaw: u16) -> ZoneCommand {
    ZoneCommand::Fight {
        input: FightInput::Ability(slot),
        aim: FightAim { yaw, pitch: 0 },
    }
}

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
    let mut private = zone.snapshot_for_player(1).unwrap();
    let play = |local: &mut Range, zone: &mut ZoneSimulation, private: &mut ZoneSnapshot| {
        for _ in 0..2 * mmorpg_core::TICK_HZ {
            ticks(zone, 1);
            *private = zone.snapshot_for_player(1).unwrap();
            local.present(private, true).unwrap();
        }
    };
    // Frost Breath at each of the three in turn, the bar refilled between them.
    for dummy in dummies() {
        local
            .submit(ZoneCommand::Training(Control::RefillResource))
            .unwrap();
        let [x, _, z] = zone.snapshot_for_player(1).unwrap().entities[0].position;
        let [dx, dz] = [dummy.position[0] - x, dummy.position[1] - z];
        let yaw = mmorpg_core::trig::yaw_from_vector(dx, dz).unwrap();
        local.submit(slot(FROST_BREATH, yaw)).unwrap();
        play(&mut local, &mut zone, &mut private);
    }
    let cast = private.viewer.training.clone().unwrap();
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
            .all(|a| a.ability == ids::FROST_BREATH.get() && a.damage > 0)
    );
    assert_eq!(
        cast.log.iter().map(|a| u64::from(a.damage)).sum::<u64>(),
        cast.total
    );
    // The rolling sum forgets the first of the three blows by the last.
    let rolling = u64::from(cast.rolling);
    assert!((1..=cast.total).contains(&rolling), "{cast:?}");
    let mut independent = zone.snapshot_for_player(2).unwrap();
    other.present(&mut independent, true).unwrap();
    assert_eq!(independent.viewer.training.unwrap().hits, 0);
    assert!(
        !independent
            .events
            .iter()
            .any(|e| matches!(e, ZoneEvent::DamageDealt { .. }))
    );

    // A basic attack aimed away from the dummies hits none of them.
    for input in [FightInput::Basic, FightInput::BasicUp] {
        let aim = FightAim {
            yaw: 16_384,
            pitch: 0,
        };
        local.submit(ZoneCommand::Fight { input, aim }).unwrap();
    }
    play(&mut local, &mut zone, &mut private);
    assert_eq!(private.viewer.training.as_ref().unwrap().hits, cast.hits);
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
    for (index, (dummy, sleeve_offset)) in dummies().iter().zip([65., 100., -80.]).enumerate() {
        let aim = |offset: f32| {
            let mut placed = state.clone();
            // Straight west, close enough that a sleeve shot is outside the magnet's aim help.
            placed.players[0].position = [-490., 90., dummy.position[1] as f32 + offset];
            let mut zone = ZoneSimulation::from_snapshot(placed, content.clone()).unwrap();
            let mut view = zone.snapshot_for_player(1).unwrap();
            let mut range = Range::new(&view, content.clone()).unwrap();
            range
                .submit(ZoneCommand::Training(Control::RefillResource))
                .unwrap();
            // One tap of the wand's basic attack, whose magnet reaches only 5 degrees aside.
            let west = FightAim {
                yaw: WEST,
                pitch: 0,
            };
            for command in west.basic_attack() {
                range.submit(command).unwrap();
            }
            let mut fired = false;
            for _ in 0..usize::from(mmorpg_core::TICK_HZ) * 3 {
                zone.advance_tick().unwrap();
                view = zone.snapshot_for_player(1).unwrap();
                range.present(&mut view, true).unwrap();
                fired |= !view.projectiles.is_empty();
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
    let earlier = ZoneCommand::UseAbility {
        ability: ids::FIREBOLT.get(),
        target: Some(target),
        facing: Some(WEST),
    };
    for (command, refusal) in [
        (
            ZoneCommand::Training(Control::ResetCooldowns),
            ErrorCode::NotAttackable,
        ),
        (
            ZoneCommand::Training(Control::RefillResource),
            ErrorCode::NotAttackable,
        ),
        // No enemy is selected and no earlier ability used under the fresh rules.
        (ZoneCommand::SelectTarget(Some(target)), ErrorCode::NotReady),
        (earlier, ErrorCode::NotReady),
    ] {
        send(&mut host, 1, command);
        ticks(&mut control, 1);
        let refused = host.snapshot_for_player(1).unwrap();
        let ordinary = control.snapshot_for_player(1).unwrap();
        assert_eq!(refused.viewer, ordinary.viewer);
        assert!(
            refused
                .events
                .iter()
                .any(|e| matches!(e, ZoneEvent::Error { code, .. } if *code == refusal)),
            "{command:?}: {:?}",
            refused.events
        );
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

    // A slot the bar cannot pay is refused unpaid, and a basic attack aimed at a dummy on the
    // host itself goes through it: practice is private.
    let bar = |zone: &ZoneSimulation| {
        let view = zone.snapshot_for_player(1).unwrap();
        view.viewer.resource.unwrap().value
    };
    assert!(bar(&host) < 30);
    let aim = |input| ZoneCommand::Fight {
        input,
        aim: FightAim {
            yaw: WEST,
            pitch: 0,
        },
    };
    send(&mut host, 1, slot(FIRE_BLAST, WEST));
    let refused = host.snapshot_for_player(1).unwrap();
    assert!(refused.events.iter().any(|e| matches!(
        e,
        ZoneEvent::Error {
            code: ErrorCode::NotEnoughResource,
            ..
        }
    )));
    send(&mut host, 1, aim(FightInput::Basic));
    send(&mut host, 1, aim(FightInput::BasicUp));
    let mut loosed = false;
    for _ in 0..2 * mmorpg_core::TICK_HZ {
        ticks(&mut host, 1);
        let view = host.snapshot_for_player(1).unwrap();
        loosed |= !view.projectiles.is_empty();
        assert!(
            !view
                .events
                .iter()
                .any(|e| matches!(e, ZoneEvent::DamageDealt { .. }))
        );
    }
    assert!(loosed, "the wand's bolt flew");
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

/// Close to a dummy the reticle lies far off the camera's heading, which the host turns the body
/// to: the private blow still goes along the aim, and the body turns back afterwards (#2098).
#[test]
fn a_practice_blow_goes_along_the_aim_while_the_host_body_turns_with_the_camera() {
    let mut zone = practice([2, 0]);
    let mut local = Range::new(
        &zone.snapshot_for_player(1).unwrap(),
        zone.content().clone(),
    )
    .unwrap();
    let [x, _, z] = zone.snapshot_for_player(1).unwrap().entities[0].position;
    let [to_x, to_z] = dummies()[0].position;
    let aim = FightAim {
        yaw: mmorpg_core::trig::yaw_from_vector(to_x - x, to_z - z).unwrap(),
        pitch: 0,
    };
    let camera = aim.yaw.wrapping_sub(6_000);
    let fight = |input| ZoneCommand::Fight { input, aim };
    local.submit(fight(FightInput::Basic)).unwrap();
    let mut view = zone.snapshot_for_player(1).unwrap();
    for tick in 0..240_u16 {
        if tick == 100 {
            local.submit(fight(FightInput::BasicUp)).unwrap();
        }
        if view.viewer.fight.is_some_and(|bar| bar.aiming) {
            local.submit(fight(FightInput::Aim)).unwrap();
        }
        send(
            &mut zone,
            1,
            ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: camera.wrapping_add(10 * (tick % 9)),
            },
        );
        view = zone.snapshot_for_player(1).unwrap();
        local.present(&mut view, true).unwrap();
        if (5..100).contains(&tick) {
            assert_eq!(view.entities[0].facing, aim.yaw, "tick {tick}");
        }
    }
    assert!(view.viewer.training.unwrap().hits >= 2);
    let off = view.entities[0].facing.wrapping_sub(camera);
    assert!(off <= 80, "the body faces the camera's way again: {off}");
}
