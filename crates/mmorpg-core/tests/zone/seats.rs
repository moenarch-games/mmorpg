//! Sitting on the ground and on Greyhaven's seats (#619): a chair moves the sitter to its spot,
//! a held seat refuses, residents take theirs by their routines, and a sit survives recovery.
//! Moved from `seat.rs`'s unit tests (#1633).
use std::sync::Arc;

use mmorpg_core::{
    CanonicalPlayerSnapshot, DAY_TICKS, ErrorCode, NpcId, PlayerId, PostureView, Seat, SeatId,
    Sitting, ZONE_START_TIME, ZoneCommand, ZoneContent, ZoneEvent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

const P: PlayerId = 1;
const OTHER: PlayerId = 2;

fn at(time: u32) -> u64 {
    u64::from((time + DAY_TICKS - ZONE_START_TIME) % DAY_TICKS)
}

/// A zone at `tick` with players standing on the ground at `spots`, settled.
fn zone(tick: u64, spots: &[[i32; 2]]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    for player in 1..=u32::try_from(spots.len()).unwrap() {
        zone.add_player(player).unwrap();
    }
    let mut state = zone.snapshot().unwrap();
    state.tick = tick;
    for (player, &[x, z]) in state.players.iter_mut().zip(spots) {
        let y =
            zone.content().definition().ground_at(x, z) + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1];
        player.position = mmorpg_core::physics::from_units([x, y, z]);
    }
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    for _ in 0..3 {
        zone.advance_tick().unwrap();
    }
    zone
}

fn player(zone: &ZoneSimulation, player: PlayerId) -> CanonicalPlayerSnapshot {
    zone.snapshot()
        .unwrap()
        .players
        .into_iter()
        .find(|state| state.player_id == player)
        .unwrap()
}

fn sitting(zone: &ZoneSimulation, id: PlayerId) -> Sitting {
    player(zone, id).combat.sitting
}

fn errors(zone: &ZoneSimulation, player: PlayerId) -> Vec<ErrorCode> {
    zone.snapshot_for_player(player)
        .unwrap()
        .events
        .into_iter()
        .filter_map(|event| match event {
            ZoneEvent::Error { code, .. } => Some(code),
            _ => None,
        })
        .collect()
}

fn send(zone: &mut ZoneSimulation, player: PlayerId, sequence: u32, command: ZoneCommand) {
    zone.apply_command(player, sequence, command).unwrap();
    zone.advance_tick().unwrap();
}

fn posture(zone: &ZoneSimulation, viewer: PlayerId, entity: mmorpg_core::EntityRef) -> PostureView {
    zone.snapshot_for_player(viewer)
        .unwrap()
        .entities
        .iter()
        .find(|record| record.entity() == entity)
        .unwrap()
        .flags
        .posture
}

/// The seat routine NPC `npc` sits on now: standing still at one of its routine's seats.
fn npc_seat(zone: &ZoneSimulation, npc: NpcId) -> Option<SeatId> {
    let content = zone.content();
    let routine = content.routine(npc)?;
    let placement = zone.npc_placement(npc)?;
    if placement.velocity != [0, 0] {
        return None;
    }
    [routine.home_seat, routine.work_seat]
        .into_iter()
        .chain(routine.errands.iter().map(|errand| errand.seat))
        .flatten()
        .find(|&id| {
            content
                .seat(id)
                .is_some_and(|seat| seat.stand == placement.position)
        })
}

const GROUND: ZoneCommand = ZoneCommand::Sit { seat: None };
const STILL: [i32; 2] = [0, 1_600];

#[test]
fn slash_sit_sits_on_the_ground_projected_and_moving_or_jumping_stands() {
    let mut z = zone(0, &[STILL]);
    send(&mut z, P, 1, GROUND);
    assert_eq!(sitting(&z, P), Sitting::Ground);
    assert_eq!(
        posture(&z, P, mmorpg_core::EntityRef::Player(P)),
        PostureView::Sitting
    );
    send(
        &mut z,
        P,
        2,
        ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 0,
        },
    );
    assert_eq!(sitting(&z, P), Sitting::No);
    send(
        &mut z,
        P,
        3,
        ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: 0,
        },
    );
    for _ in 0..30 {
        z.advance_tick().unwrap();
    }
    send(&mut z, P, 4, GROUND);
    assert_eq!(sitting(&z, P), Sitting::Ground);
    send(&mut z, P, 5, ZoneCommand::Jump);
    assert_eq!(sitting(&z, P), Sitting::No);
    // Asking again stands back up.
    for _ in 0..60 {
        z.advance_tick().unwrap();
    }
    send(&mut z, P, 6, GROUND);
    send(&mut z, P, 7, GROUND);
    assert_eq!(sitting(&z, P), Sitting::No);
}

#[test]
fn a_chair_moves_the_sitter_to_its_spot_and_a_held_seat_refuses() {
    let seat = *z_seat(2);
    let beside = [seat.stand[0] + 100, seat.stand[1]];
    let mut z = zone(0, &[beside, [seat.stand[0] - 100, seat.stand[1]]]);
    let take = ZoneCommand::Sit {
        seat: Some(seat.id),
    };
    send(&mut z, P, 1, take);
    assert_eq!(sitting(&z, P), Sitting::On(seat.id));
    let sitter = player(&z, P);
    let body = mmorpg_core::physics::to_units(sitter.position);
    assert_eq!([body[0], body[2]], seat.stand);
    assert_eq!(sitter.facing, seat.facing);
    // The other player is refused with the clear code and stays standing.
    send(&mut z, OTHER, 1, take);
    assert_eq!(errors(&z, OTHER), [ErrorCode::SeatTaken]);
    assert_eq!(sitting(&z, OTHER), Sitting::No);
    // The projection names the seat by where the body stands.
    assert_eq!(
        posture(&z, OTHER, mmorpg_core::EntityRef::Player(P)),
        PostureView::Sitting
    );
}

#[test]
fn a_seat_out_of_reach_is_refused() {
    let seat = *z_seat(2);
    let mut z = zone(0, &[[seat.stand[0] + 400, seat.stand[1]]]);
    send(
        &mut z,
        P,
        1,
        ZoneCommand::Sit {
            seat: Some(seat.id),
        },
    );
    assert_eq!(errors(&z, P), [ErrorCode::OutOfRange]);
    assert_eq!(sitting(&z, P), Sitting::No);
}

#[test]
fn the_market_bench_seats_match_where_the_square_places_the_bench() {
    use greyhaven_vale::market;
    let content = greyhaven_vale::content();
    let house = content
        .definition()
        .colliders()
        .iter()
        .find(|collider| collider.id == market::HOUSE)
        .unwrap()
        .position;
    let bench = market::placements([house[0], house[2]])
        .into_iter()
        .find(|placement| placement.item == market::Item::Bench)
        .unwrap();
    assert_eq!([bench.position[0], bench.position[2]], market::BENCH);
    assert_eq!(bench.yaw, 0, "its front faces +Z, as the seats sit");
}

fn z_seat(id: u32) -> &'static Seat {
    // The hosted content lives for the process, so tests can hold its seats.
    let content: &'static Arc<ZoneContent> = Box::leak(Box::new(greyhaven_vale::content()));
    content.seat(SeatId::new(id)).unwrap()
}

#[test]
fn residents_sit_at_their_seats_by_their_routines_and_a_held_seat_is_theirs() {
    let content = greyhaven_vale::content();
    let finn = NpcId::new(21);
    let hilda = NpcId::new(2);
    // Finn is on the bench from the morning, and refuses a player his place.
    let seat = *content.seat(SeatId::new(1)).unwrap();
    let mut z = zone(0, &[[seat.stand[0] + 60, seat.stand[1] + 60]]);
    assert_eq!(npc_seat(&z, finn), Some(seat.id));
    assert_eq!(
        posture(&z, P, mmorpg_core::EntityRef::Npc(finn)),
        PostureView::Sitting
    );
    send(
        &mut z,
        P,
        1,
        ZoneCommand::Sit {
            seat: Some(seat.id),
        },
    );
    assert_eq!(errors(&z, P), [ErrorCode::SeatTaken]);
    // Hilda takes her chair for the night …
    let chair = *content.seat(SeatId::new(3)).unwrap();
    let beside = [chair.stand[0] + 80, chair.stand[1]];
    let night = at(mmorpg_core::DUSK + mmorpg_core::HOUR_TICKS);
    assert_eq!(
        npc_seat(&zone(night, &[beside]), hilda),
        Some(chair.id),
        "she is home by this hour"
    );
    // … and a player on it stands up as she arrives: taken while she walks home at dusk.
    let mut z = zone(at(mmorpg_core::DUSK), &[beside]);
    assert_eq!(npc_seat(&z, hilda), None, "she is on her way");
    send(
        &mut z,
        P,
        1,
        ZoneCommand::Sit {
            seat: Some(chair.id),
        },
    );
    assert_eq!(sitting(&z, P), Sitting::On(chair.id));
    let mut walked = 0;
    while npc_seat(&z, hilda).is_none() {
        assert!(
            walked < mmorpg_core::HOUR_TICKS,
            "she reaches her chair by night"
        );
        if walked % 250 == 0 {
            assert_eq!(sitting(&z, P), Sitting::On(chair.id), "until she arrives");
        }
        z.advance_tick().unwrap();
        walked += 1;
    }
    z.advance_tick().unwrap();
    assert_eq!(sitting(&z, P), Sitting::No);
    // By day she is at her tannery and sits on nothing.
    assert_eq!(npc_seat(&zone(0, &[STILL]), hilda), None);
}

#[test]
fn a_sit_survives_a_snapshot_restore() {
    let seat = *z_seat(2);
    let mut z = zone(0, &[[seat.stand[0] + 100, seat.stand[1]]]);
    send(
        &mut z,
        P,
        1,
        ZoneCommand::Sit {
            seat: Some(seat.id),
        },
    );
    let snapshot = z.snapshot().unwrap();
    let mut restored = ZoneSimulation::from_snapshot(snapshot, Arc::clone(z.content())).unwrap();
    assert_eq!(sitting(&restored, P), Sitting::On(seat.id));
    for _ in 0..20 {
        z.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        assert_eq!(z.snapshot().unwrap(), restored.snapshot().unwrap());
    }
    // Two sitters on one seat in a recovered state fail closed.
    let mut bad = z.snapshot().unwrap();
    let held = bad.players[0].clone();
    bad.players.push(CanonicalPlayerSnapshot {
        player_id: OTHER,
        ..held
    });
    assert!(ZoneSimulation::from_snapshot(bad, Arc::clone(z.content())).is_err());
}
