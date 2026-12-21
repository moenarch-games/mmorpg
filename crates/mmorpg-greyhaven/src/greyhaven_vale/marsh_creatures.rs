//! The Marsh-Lake Wetlands' creatures (#506, follows #426): Mirefin Lurkers in the lake and the
//! two swimmable pools, Young Boars on the hummocks and a Timber Wolf pack along the Marsh Trail
//! and the Heron Path, on the existing templates, AI, leash, respawn and loot rules, and Marsh
//! Lurkers (#889) in ambush beside the trails. The rows are content,
//! `content/greyhaven/spawns/marsh-lake-wetlands.json` (#1575).
//!
//! The templates' level ranges are inherited, so the region sits beyond the Vale only at their
//! top end: wolves and boars roll level 2, lurkers their only level, 3. Spawn IDs 1100–1199 are
//! the region's, after the Highlands garrison.
//!
//! Lurkers swim as at Stillwater and the Sunken Shrine (#274): each wander disc lies wholly in
//! water deep enough to float in, off the basins' slopes (physics-engine #394), so they never
//! touch the bed. Three float beside the Causeway, clear of its raised way, and the approach and
//! the island hold nothing else: the drowned watchtower looks dangerous without the walk being
//! blocked. A viewer anywhere in the region keeps room for other players inside the protocol's
//! 35-entity packet budget (`tests/content/marsh_creatures.rs`).

/// The wetlands' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 1_100..=1_199;
/// Lurkers idle within 2 m of their spawn point, staying over deep water.
pub const LURKER_WANDER_RADIUS_UNITS: i32 = 200;
