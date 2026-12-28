//! Shared builders for core integration tests.
pub mod arena;
pub mod capture;
pub mod classes;

/// `content` with players on the instant walk (#1763): for tests whose scripted moves are about
/// other rules than the movement feel's ramps.
#[allow(dead_code)]
pub fn instant(
    content: &std::sync::Arc<mmorpg_core::ZoneContent>,
) -> std::sync::Arc<mmorpg_core::ZoneContent> {
    std::sync::Arc::new(
        (**content)
            .clone()
            .with_movement_feel(mmorpg_core::WalkFeel::INSTANT),
    )
}

/// `creature`'s record in the zone's canonical snapshot.
#[allow(dead_code)]
pub fn creature(
    zone: &mmorpg_core::ZoneSimulation,
    creature: mmorpg_core::CreatureId,
) -> mmorpg_core::CanonicalCreatureSnapshot {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|record| record.creature_id == creature)
        .unwrap()
}

/// `zone` restored from its canonical snapshot changed by `edit`, as recovery would.
#[allow(dead_code)]
pub fn restored(
    zone: &mmorpg_core::ZoneSimulation,
    edit: impl FnOnce(&mut mmorpg_core::CanonicalZoneSnapshot),
) -> mmorpg_core::ZoneSimulation {
    let mut state = zone.snapshot().unwrap();
    edit(&mut state);
    mmorpg_core::ZoneSimulation::from_snapshot(state, std::sync::Arc::clone(zone.content()))
        .unwrap()
}
