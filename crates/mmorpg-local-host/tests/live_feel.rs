//! A dev feel panel's live tuning (#1763) reaches the browser's local zone at the next tick. Its
//! own test binary: the live feel is process-wide.

use mmorpg_local_host::host::LocalZoneHost;

#[test]
fn a_live_feel_retunes_the_local_zone_from_the_next_tick_and_back() {
    let mut host = LocalZoneHost::new().unwrap();
    host.join().unwrap();
    host.tick().unwrap();
    let before = host.content_revision();
    let (movement, combat) = mmorpg_core::feel_sources();
    let slow = movement.replacen("\"accelerate_ms\": 100", "\"accelerate_ms\": 500", 1);
    assert_ne!(slow, movement);
    let combat = mmorpg_core::parse_combat_feel(combat).unwrap();
    mmorpg_core::set_live_feel(
        Some(mmorpg_core::parse_movement_feel(&slow).unwrap()),
        Some(combat),
    );
    host.tick().unwrap();
    assert_ne!(
        host.content_revision(),
        before,
        "the zone plays the panel's walk"
    );

    // The panel's Revert plays the files again: the zone is back on its own revision.
    let file = mmorpg_core::parse_movement_feel(movement).unwrap();
    mmorpg_core::set_live_feel(Some(file), Some(combat));
    host.tick().unwrap();
    assert_eq!(host.content_revision(), before);
}
