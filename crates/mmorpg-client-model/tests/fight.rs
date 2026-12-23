//! A fresh fight seen from its projections alone (#1945): the bodies a client rebuilds are the
//! ones the zone strikes with, and the viewer's own fighter is predicted over a slow link.

use std::collections::VecDeque;
use std::sync::Arc;

use mmorpg_client_model::prediction::PredictedMovement;
use mmorpg_core::projected_fight::{Standing, skeletons};
use mmorpg_core::sim_fight::figure::Capsule;
use mmorpg_core::{
    EntityKind, FightAim, FightInput, FightSkeleton, FoeSkeleton, ZoneCommand, ZoneContent,
    ZoneSimulation, ZoneSnapshot,
};
use mmorpg_greyhaven::sandbox;

const RANGER: u8 = 1;
const WARDEN: u8 = 0;

/// A zone with a player of each of `classes`, IDs from 1, who look where the foes stand.
fn zone(content: &Arc<ZoneContent>, classes: &[u8]) -> ZoneSimulation {
    let mut zone =
        ZoneSimulation::with_world_seed(sandbox::ZONE_ID, Arc::clone(content), 7).unwrap();
    for (id, &class) in (1..).zip(classes) {
        zone.add_player(id).unwrap();
        zone.apply_command(id, 1, ZoneCommand::ChooseClass { class, sex: 0 })
            .unwrap();
        zone.apply_command(id, 2, look(sandbox::START_FACING, 0))
            .unwrap();
    }
    for _ in 0..40 {
        zone.advance_tick().unwrap();
    }
    zone
}

const fn look(facing: u16, forward: i8) -> ZoneCommand {
    ZoneCommand::Move {
        forward,
        strafe: 0,
        facing,
    }
}

fn press(input: FightInput, yaw: u16) -> ZoneCommand {
    ZoneCommand::Fight {
        input,
        aim: FightAim { yaw, pitch: -900 },
    }
}

/// The yaw from player `id` to the nearest living foe it sees.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn toward_a_foe(zone: &ZoneSimulation, id: u32) -> u16 {
    let entities = zone.snapshot_for_player(id).unwrap().entities;
    let own = entities[0].position;
    entities
        .iter()
        .filter(|unit| unit.kind == EntityKind::Creature && !unit.flags.dead)
        .map(|unit| [0, 2].map(|axis| f64::from(unit.position[axis] - own[axis])))
        .min_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])))
        .map_or(sandbox::START_FACING, |[x, z]| {
            (x.atan2(z) / std::f64::consts::TAU * 65_536.) as i64 as u16
        })
}

/// How far apart two bodies' capsules are, at their worst end, in units.
fn apart(a: &[Capsule], b: &[Capsule]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .flat_map(|(a, b)| [(a.a, b.a), (a.b, b.b)])
        .map(|(a, b)| {
            [0, 1, 2]
                .map(|axis| (a[axis] - b[axis]).powi(2))
                .iter()
                .sum::<f32>()
                .sqrt()
        })
        .fold(0., f32::max)
}

fn same_fighter(zone: &FightSkeleton, seen: &FightSkeleton) {
    assert_eq!((zone.arms, zone.models), (seen.arms, seen.models));
    assert_eq!(zone.clip.is_some(), seen.clip.is_some());
    // The record's whole units and the pose's steps, no more.
    assert!(apart(&zone.parts.capsules, &seen.parts.capsules) < 2.);
    assert_eq!(
        zone.swept.len(),
        seen.swept.len(),
        "the cut shows in its ticks"
    );
    assert!((zone.sweep_radius - seen.sweep_radius).abs() < 1e-3);
}

fn same_foe(zone: &FoeSkeleton, seen: &FoeSkeleton) {
    assert_eq!(
        (zone.foe, zone.alive, zone.lunge),
        (seen.foe, seen.alive, seen.lunge)
    );
    assert!(apart(&zone.capsules, &seen.capsules) < 2.);
    assert_eq!(zone.swept.len(), seen.swept.len());
    assert_eq!(zone.ring.is_some(), seen.ring.is_some());
}

#[test]
fn a_projection_rebuilds_every_body_the_zone_strikes_with() {
    let content = sandbox::hosted();
    let mut state = zone(&content, &[WARDEN, RANGER]).snapshot().unwrap();
    // Between the bandit and the wolf, and before the brute.
    state.players[0].position = [-300., 90., -1_350.];
    state.players[1].position = [1_300., 90., -800.];
    // Two of them fall to the first blow, so their fall is compared too; the brute fights on.
    for foe in &mut state.creatures[..2] {
        foe.health = 1;
    }
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    let (mut blended, mut cuts, mut foe_attacks, mut fallen) = (false, 0, 0, 0);
    let mut sequence = [2, 2];
    for tick in 0..900_u32 {
        for (index, sequence) in sequence.iter_mut().enumerate() {
            let id = u32::try_from(index + 1).unwrap();
            let yaw = toward_a_foe(&zone, id);
            let input = match tick % 90 {
                0 => press(FightInput::Basic, yaw),
                45 => press(FightInput::Hold, yaw),
                70 => press(FightInput::Release, yaw),
                80 => ZoneCommand::Roll,
                82 => look(yaw, i8::from(index == 0)),
                88 => look(yaw, 0),
                _ => continue,
            };
            *sequence += 1;
            zone.apply_command(id, *sequence, input).unwrap();
        }
        zone.advance_tick().unwrap();
        let view = zone.snapshot_for_player(1).unwrap();
        let figures = &view.fight.as_ref().unwrap().figures;
        assert_eq!(figures.len(), view.entities.len());
        let shown = skeletons(
            &content,
            view.entities
                .iter()
                .zip(figures)
                .map(|(entity, figure)| (entity, figure, Standing::projected(entity))),
        );
        // The other player is seen as the viewer sees itself.
        assert_eq!(shown.fighters.len(), 2);
        for (id, seen) in &shown.fighters {
            let own = zone.fight_skeleton(*id).unwrap();
            same_fighter(&own, seen);
            cuts += usize::from(!seen.swept.is_empty());
        }
        let foes = zone.foe_skeletons();
        assert_eq!(foes.len(), shown.foes.len());
        for (id, seen) in &shown.foes {
            let (_, own) = foes.iter().find(|(other, _)| other == id).unwrap();
            same_foe(own, seen);
            foe_attacks += usize::from(!seen.swept.is_empty() || seen.lunge.is_some());
            fallen += usize::from(!seen.alive);
        }
        blended |= view.fight.unwrap().figures.iter().any(|figure| {
            matches!(figure, mmorpg_core::projected_fight::Figure::Fighter(fighter)
                if fighter.act.is_some_and(|act| act.from.is_some()))
        });
    }
    assert!(
        blended && cuts > 0 && foe_attacks > 0 && fallen > 0,
        "blended {blended}, cuts {cuts}, foe attacks {foe_attacks}, fallen {fallen}"
    );
}

/// The own fighter over a link four ticks long each way, reconciled to every projection: once the
/// zone has answered, each tick's move and body are the ones the zone came to by itself.
#[test]
fn the_own_fighter_is_predicted_over_a_slow_link() {
    const DELAY: u64 = 4;
    let content = sandbox::content_with(&[], true).unwrap();
    let mut zone = zone(&content, &[WARDEN]);
    let mut client = PredictedMovement::new(sandbox::ZONE_ID, Arc::clone(&content)).unwrap();
    client.enable_solo_combat(&content);
    let first = zone.snapshot_for_player(1).unwrap();
    client.reconcile_snapshot(&first).unwrap();
    let mut sequence = 2;
    let mut up: VecDeque<(u64, u32, ZoneCommand)> = VecDeque::new();
    let mut down: VecDeque<(u64, ZoneSnapshot)> = VecDeque::new();
    let mut predicted = VecDeque::new();
    let (mut compared, mut moved) = (0, 0);
    for clock in 0..400_u64 {
        let command = match clock {
            20 => Some(press(FightInput::Basic, sandbox::START_FACING)),
            // Pressed while the first cut runs, so it waits for the chain.
            32 => Some(press(FightInput::Basic, sandbox::START_FACING)),
            90 => Some(look(sandbox::START_FACING, 1)),
            110 => Some(press(FightInput::Basic, sandbox::START_FACING)),
            170 => Some(ZoneCommand::Roll),
            230 => Some(press(FightInput::Hold, sandbox::START_FACING)),
            290 => Some(press(FightInput::Release, sandbox::START_FACING)),
            _ => None,
        };
        if let Some(command) = command {
            sequence += 1;
            client.sent(sequence, command).unwrap();
            up.push_back((clock + DELAY, sequence, command));
        }
        while up.front().is_some_and(|(at, ..)| *at <= clock) {
            let (_, sequence, command) = up.pop_front().unwrap();
            zone.apply_command(1, sequence, command).unwrap();
        }
        zone.advance_tick().unwrap();
        down.push_back((clock + DELAY, zone.snapshot_for_player(1).unwrap()));
        client.step().unwrap();
        while down.front().is_some_and(|(at, _)| *at <= clock) {
            let (_, view) = down.pop_front().unwrap();
            client.reconcile_snapshot(&view).unwrap();
        }
        let (centre, facing) = client.position().unwrap();
        let standing = Standing { centre, facing };
        let figure = client.predictor().fight_figure().unwrap();
        let own = skeletons(&content, [(&first.entities[0], &figure, standing)]);
        predicted.push_back(own.fighters.into_iter().next().unwrap().1);
        // The zone runs a command `DELAY` ticks after the client did.
        if predicted.len() as u64 > DELAY {
            let seen = predicted.pop_front().unwrap();
            let own = zone.fight_skeleton(1).unwrap();
            if clock > 20 {
                assert!(
                    apart(&own.parts.capsules, &seen.parts.capsules) < 3.,
                    "tick {clock}: {}",
                    apart(&own.parts.capsules, &seen.parts.capsules)
                );
                compared += 1;
                moved += usize::from(!own.swept.is_empty());
            }
        }
    }
    assert!(compared > 300 && moved > 0);
    // The bar and the reticle answer from the same fighter.
    let view = zone.snapshot_for_player(1).unwrap();
    assert_eq!(
        client.predictor().fight_view().unwrap().arms,
        zone.fight_view(1).unwrap().arms
    );
    let eye = [0., 1.7, 0.];
    assert!(
        client
            .predictor()
            .fight_reticle(&view, eye, [0., 0., 1.])
            .is_some()
    );
}

/// Two fighters who land their blows on each other in one tick (#1912): the projection of that
/// tick tells the viewer's client that its fighter is held, so the next tick it predicts, and
/// every other of the exchange, is the zone's.
#[test]
fn a_traded_blow_holds_the_predicted_fighter_as_it_holds_the_zones() {
    let content = sandbox::content_with(&[], true).unwrap();
    for viewer in [1, 2] {
        let mut state = zone(&content, &[WARDEN, WARDEN]).snapshot().unwrap();
        let places = [(60., sandbox::START_FACING), (-60., 0)];
        for (player, (z, facing)) in state.players.iter_mut().zip(places) {
            player.position = [0., 90., z];
            player.facing = facing;
            player.combat.fight.aim = None;
        }
        let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
        let mut client = PredictedMovement::new(sandbox::ZONE_ID, Arc::clone(&content)).unwrap();
        client.enable_solo_combat(&content);
        client
            .reconcile_snapshot(&zone.snapshot_for_player(viewer).unwrap())
            .unwrap();
        // Wardens hold a sword, whose third cut throws whoever it meets: the chain is held.
        for (id, (_, facing)) in (1..).zip(places) {
            let command = press(FightInput::Basic, facing);
            zone.apply_command(id, 3, command).unwrap();
            if id == viewer {
                client.sent(3, command).unwrap();
            }
        }
        let (mut traded, mut held) = (0, 0);
        for tick in 0..240 {
            zone.advance_tick().unwrap();
            client.step().unwrap();
            let own = zone.fight_skeleton(viewer).unwrap();
            let (centre, facing) = client.position().unwrap();
            let figure = client.predictor().fight_figure().unwrap();
            let view = zone.snapshot_for_player(viewer).unwrap();
            let seen = skeletons(
                &content,
                [(&view.entities[0], &figure, Standing { centre, facing })],
            );
            traded += view
                .events
                .iter()
                .filter(|event| matches!(event, mmorpg_core::ZoneEvent::MutualImpact { .. }))
                .count();
            let hold = zone.hold(mmorpg_core::EntityRef::Player(viewer)).is_some();
            // The blow's own tick is the zone's alone; every tick after it is predicted.
            if hold && held > 0 {
                let off = apart(&own.parts.capsules, &seen.fighters[0].1.parts.capsules);
                assert!(off < 3., "viewer {viewer}, tick {tick}: {off}");
            }
            held = if hold { held + 1 } else { 0 };
            client.reconcile_snapshot(&view).unwrap();
        }
        assert!(traded > 0, "viewer {viewer}");
    }
}
