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
