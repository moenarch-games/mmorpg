//! Character capture that also checks the canonical-snapshot path (#1449): a durable host's
//! storage reads each committed tick's records straight from the snapshot, so it must give
//! exactly the live zone's record.
#![allow(dead_code)]

use mmorpg_core::{CharacterId, CharacterRecord, PlayerId, ZoneSimulation};

/// `zone.capture_character(player, id)`, asserting the zone's canonical snapshot gives the same
/// record.
pub fn character(zone: &ZoneSimulation, player: PlayerId, id: CharacterId) -> CharacterRecord {
    let live = zone.capture_character(player, id.clone()).unwrap();
    let read = zone
        .snapshot()
        .unwrap()
        .capture_character(zone.content(), player, id)
        .unwrap();
    assert_eq!(read, live, "the snapshot's record differs from the zone's");
    live
}
