#![cfg(feature = "postgres")]
//! A real handoff host (#404 part 2): a qualified character walks through the Redbrand Hollow
//! threshold on zone 1, is redirected into its private depths slot and walks back out through
//! the depths' exit, all through the fenced transfer and a directory shared over PostgreSQL. An
//! unqualified character standing beside it is refused with a notice and stays put.
//!
//! Needs `MMORPG_CHARACTERS_POSTGRES_URL` (a login that may create databases: the test runs in
//! a database of its own); without it the test does nothing.
mod support;

use std::{process::Command, time::Duration};

use game_server::SnapshotReassembler;
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ErrorCode, PLAYER_HALF_EXTENTS_UNITS,
    WaystoneSet, ZoneCommand, ZoneEvent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{cave::GREYFANG, quests};
use mmorpg_greyhaven::redbrand_depths::{self, ARRIVAL};
use support::{
    CLASS, Frame, Process, Run, arrived, join, migrated_database, next_frame, redirected, seed,
    session_route, tcp_port, udp_port,
};
use wtransport::Connection;

const GREYHAVEN: ZoneId = ZoneId::new(1);
const SLOT: ZoneId = ZoneId::new(redbrand_depths::ZONE_IDS.start);
/// Inside the threshold strip, three metres from the door's Brute.
const STRIP: [i32; 2] = [7_890, -13_620];

fn threshold_record(id: &CharacterId, qualified: bool, offset: i32) -> CharacterRecord {
    let mut simulation =
        ZoneSimulation::with_content(GREYHAVEN, mmorpg_greyhaven::content_for_zone(GREYHAVEN))
            .unwrap();
    simulation.create_character(1, CLASS).unwrap();
    let mut record = simulation.capture_character(1, id.clone()).unwrap();
    record.location = CharacterLocation {
        zone_id: GREYHAVEN,
        position: [
            STRIP[0],
            GREYFANG.floor_y + PLAYER_HALF_EXTENTS_UNITS[1],
            STRIP[1] - offset,
        ],
        facing: 16_384,
    };
    record.waystones = WaystoneSet::EMPTY;
    if qualified {
        record.level = 6;
        record.experience = 0;
        record.health = mmorpg_core::unit::player_max_health(6);
        record.quests.completed = (1..=quests::GARRICK_REDBRAND_QUEST.get())
            .map(mmorpg_core::QuestId::new)
            .collect();
    }
    record
}

/// Waits for `code` among the session's error events.
async fn refused_with(connection: &Connection, code: ErrorCode) {
    let mut reassembler = SnapshotReassembler::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Frame::Projection(snapshot) = next_frame(connection, &mut reassembler).await
                && snapshot.events.iter().any(
                    |event| matches!(event, ZoneEvent::Error { code: found, .. } if *found == code),
                )
            {
                return;
            }
        }
    })
    .await
    .expect("the refusal notice arrived");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_qualified_character_enters_the_depths_and_an_unqualified_one_is_refused() {
    let Some(database) = migrated_database("mmorpg_depths_host") else {
        return;
    };
    let url = database.url.clone();
    let Run {
        number: run,
        directory,
        cert,
        key,
        endpoint,
    } = Run::new("mmorpg-depths-host").await;

    let hero = CharacterId::new(format!("depths-hero-{run}")).unwrap();
    let rook = CharacterId::new(format!("depths-rook-{run}")).unwrap();
    seed(
        &url,
        vec![
            threshold_record(&hero, true, 0),
            threshold_record(&rook, false, 100),
        ],
    )
    .await;

    let (port, link) = (udp_port(), tcp_port());
    let log = directory.0.join("host.log");
    let routes = format!(
        "{}=127.0.0.1:{link}@{},{}=127.0.0.1:{link}@{}",
        GREYHAVEN.get(),
        session_route(port, GREYHAVEN),
        SLOT.get(),
        session_route(port, SLOT),
    );
    let _host = Process(
        Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"))
            .env_remove("MMORPG_CHARACTER_DIR")
            .env_remove("MMORPG_RECOVERY_DIR")
            .env_remove("MMORPG_PERSISTENCE_MODE")
            .env("MMORPG_HANDOFF_DATABASE_URL", &url)
            .env("MMORPG_HOST_ID", format!("depths-test-{run}"))
            .env(
                "MMORPG_ZONE_IDS",
                format!("{},{}", GREYHAVEN.get(), SLOT.get()),
            )
            .env("MMORPG_PORT", port.to_string())
            .env("MMORPG_STATUS_PORT", "0")
            .env("MMORPG_DRAIN_GRACE_MS", "0")
            .env("MMORPG_CERT_PEM", &cert)
            .env("MMORPG_KEY_PEM", &key)
            .env("MMORPG_TRANSFER_LINK", format!("127.0.0.1:{link}"))
            .env("MMORPG_ZONE_ROUTES", routes)
            .env("MMORPG_CHECKPOINT_DIR", directory.0.join("checkpoints"))
            // The default crash-loss policy, `selective`, keeps a local log (ADR 0023).
            .env("MMORPG_WAL_DIR", directory.0.join("wal"))
            .stdout(std::fs::File::create(&log).unwrap())
            .stderr(std::fs::File::create(log.with_extension("stderr")).unwrap())
            .spawn()
            .unwrap(),
    );

    // The unqualified character stands in the strip and is refused.
    let rook_session = join(&endpoint, &session_route(port, GREYHAVEN), &rook).await;
    refused_with(&rook_session, ErrorCode::DepthsLocked).await;

    // The qualified character enters: redirected to its slot, it arrives in the entrance hall.
    let source = join(&endpoint, &session_route(port, GREYHAVEN), &hero).await;
    let notice = redirected(&source, None).await;
    assert_eq!((notice.zone_id, notice.destination), (GREYHAVEN, SLOT));
    assert_eq!(notice.route, session_route(port, SLOT));
    let inside = join(&endpoint, &notice.route, &hero).await;
    let position = arrived(&inside, SLOT).await;
    assert!(
        (position[0] - ARRIVAL[0]).abs() < 300 && position[2].abs() < 300,
        "arrived in the entrance hall: {position:?}"
    );
    drop(source);

    // Walking west through the exit corridor returns the character to the public cave.
    let back = redirected(
        &inside,
        Some(ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 49_152,
        }),
    )
    .await;
    assert_eq!((back.zone_id, back.destination), (SLOT, GREYHAVEN));
    assert_eq!(back.route, session_route(port, GREYHAVEN));
    let outside = join(&endpoint, &back.route, &hero).await;
    let returned = arrived(&outside, GREYHAVEN).await;
    assert!(
        returned[0] > 6_000 && returned[0] < 6_800 && returned[2] < -14_500,
        "back at the public cave's mouth: {returned:?}"
    );
}
