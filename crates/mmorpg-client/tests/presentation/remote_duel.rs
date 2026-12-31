//! Replay an actual zone's two player projections through the native sampler.
use mmorpg_client::{camera::OrbitCamera, presentation::Presentation};
use mmorpg_client_model::prediction::OwnBodyPose;
use mmorpg_core::{
    EntityRef, FightAim, PlayerCombatPolicy, ZoneCommand, ZoneEvent, ZoneId, ZoneSimulation,
    ZoneSnapshot,
};
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_protocol::{decode_snapshot, encode_snapshot};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn duel(arena: Arc<mmorpg_core::ZoneContent>) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), arena.clone()).unwrap();
    for player in [1, 2] {
        zone.add_player(player).unwrap();
        zone.apply_command(player, 1, ZoneCommand::ChooseClass { class: 0, sex: 0 })
            .unwrap();
    }
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    for (p, x) in state.players.iter_mut().zip([0, 105]) {
        p.position = mmorpg_core::physics::from_units([x, 90, -2000]);
        p.facing = if x == 0 { 16_384 } else { 49_152 };
        p.combat.abilities.resource = 40;
        p.quests
            .taught
            .insert(mmorpg_core::ability::ids::HEROIC_STRIKE);
    }
    state.players[1].combat.level = 2;
    state.players[1]
        .quests
        .taught
        .insert(mmorpg_core::ability::ids::SHIELD_BASH);
    state.players[1]
        .combat
        .abilities
        .cooldowns
        .push(mmorpg_core::Cooldown {
            ability: mmorpg_core::ability::ids::SHIELD_BASH,
            remaining: 30,
        });
    ZoneSimulation::from_snapshot(state, arena).unwrap()
}

fn packet(snapshot: &ZoneSnapshot) -> ZoneSnapshot {
    let decoded = decode_snapshot(&encode_snapshot(snapshot).unwrap()).unwrap();
    assert_eq!(decoded.events, snapshot.events);
    assert_eq!(decoded.fight_poses, snapshot.fight_poses);
    assert_eq!(decoded.cooldowns, snapshot.cooldowns);
    assert_eq!(decoded.viewer.health, snapshot.viewer.health);
    decoded
}

#[test]
fn delayed_swing_and_duplicate_packets_leave_the_zone_in_charge() {
    replay(Arc::unwrap_or_clone(greyhaven_vale::content()).without_fight_rules());
}

#[test]
fn delayed_fight_poses_and_duplicate_packets_leave_the_zone_in_charge() {
    replay(Arc::unwrap_or_clone(greyhaven_vale::content()));
}

fn replay(content: mmorpg_core::ZoneContent) {
    let now = Instant::now();
    let mut scenery = mmorpg_scenery::greyhaven_vale_scenery();
    let fresh = content.fight_rules().is_some();
    let arena = Arc::new(content.with_player_combat(PlayerCombatPolicy::FreeForAll));
    let mut zone = duel(arena.clone());
    // The test arena uses the Vale's original terrain with PvP enabled.
    scenery.content_revision = arena.revision();
    let mut clean = Presentation::new(2, scenery.clone(), arena.clone(), now).unwrap();
    let mut client = Presentation::new(2, scenery, arena, now).unwrap();
    let attacker = EntityRef::Player(1);
    let victim = EntityRef::Player(2);
    let initial = packet(&zone.snapshot_for_player(2).unwrap());
    let health = initial.viewer.health;
    assert!(!initial.cooldowns.is_empty());
    clean.push(initial.clone(), now).unwrap();
    client.push(initial.clone(), now).unwrap();
    let view = OrbitCamera::default().view(client.camera_target(now));
    let _ = clean.unit_draws(now, view);
    let _ = client.unit_draws(now, view);
    let blade = |p: &Presentation| {
        p.picked_draws()
            .iter()
            .find(|(e, d)| *e == attacker && d.id.starts_with("unit-player-1-item-0-mesh-0"))
            .expect("remote weapon")
            .1
            .model
            .elements
    };
    let rest = blade(&client);
    let mut moved = false;
    let aim = FightAim {
        yaw: 16_384,
        pitch: 0,
    };
    let commands = if fresh {
        aim.basic_attack()
    } else {
        [
            ZoneCommand::SelectTarget(Some(victim)),
            ZoneCommand::Swing {
                facing: aim.yaw,
                aim: None,
            },
        ]
    };
    for (sequence, command) in (2..).zip(commands) {
        zone.apply_command(1, sequence, command).unwrap();
    }
    let mut hits = vec![];
    let mut began = false;
    for tick in 1..=48_u32 {
        zone.advance_tick().unwrap();
        let authority = zone.snapshot_for_player(2).unwrap();
        let projected = packet(&authority);
        let at = now + Duration::from_millis(u64::from(tick) * 17 + if tick >= 8 { 65 } else { 0 });
        began |= fresh
            && projected
                .fight_poses
                .iter()
                .any(|pose| EntityRef::Player(pose.player) == attacker && !pose.at_rest);
        for (index, event) in projected.events.iter().enumerate() {
            match event {
                ZoneEvent::StrikeBegan { source, .. } if !fresh && *source == attacker => {
                    began = true
                }
                ZoneEvent::DamageTaken {
                    source,
                    target,
                    amount,
                    ..
                } if (*source, *target) == (attacker, victim) => {
                    hits.push((projected.tick, index, *amount))
                }
                _ => {}
            }
        }
        assert!(clean.push(projected.clone(), at).unwrap());
        assert!(client.push(projected.clone(), at).unwrap());
        assert!(
            !client
                .push(projected.clone(), at + Duration::from_millis(1))
                .unwrap()
        );
        if tick == 8 {
            assert!(!client.push(initial.clone(), at).unwrap());
        }
        for p in [&mut client, &mut clean] {
            if tick == 8 {
                p.set_predicted_body(OwnBodyPose::from_components(&[
                    130., 90., -2000., 49152., 0., 0., 0.,
                ]));
            } else if tick == 10 {
                p.set_predicted_body(None);
            }
            let units = p.units(at);
            if tick == 9 {
                assert!((units[&victim].pose.position[0] - 1.30).abs() < 0.001);
            }
            if tick == 10 {
                assert!((units[&victim].pose.position[0] - 1.05).abs() < 0.001);
            }
            let _ = p.unit_draws(at, view);
        }
        let weapon = blade(&client);
        assert_eq!(weapon, blade(&clean));
        moved |= (weapon[13] - rest[13]).abs() > 0.05;
        for entity in [attacker, victim] {
            let skin = |p: &Presentation| {
                p.picked_draws()
                    .iter()
                    .filter(|(who, _)| *who == entity)
                    .find_map(|(_, d)| {
                        d.skin
                            .as_ref()
                            .map(|s| (d.model.elements, s.palette.clone()))
                    })
                    .expect("skinned duelist")
            };
            assert_eq!(skin(&client), skin(&clean));
        }
        assert_eq!(client.latest(), Some(&projected));
    }
    println!(
        "began {began} hits {hits:?} health {health} -> {}",
        client.latest().unwrap().viewer.health
    );
    assert!(began && moved);
    assert_eq!(hits.len(), 1);
    assert_eq!(
        health - client.latest().unwrap().viewer.health,
        u32::from(hits[0].2)
    );
    assert!(client.latest().unwrap().cooldowns.is_empty());
}
