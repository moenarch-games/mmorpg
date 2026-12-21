//! The Bandit Highlands' Redbrand garrison (#502, follows #425): groups at the stronghold, along
//! the Highland Trail and a crossbowman at the Lookout tower, on the existing Redbrand templates,
//! figures, AI, leash, respawn and loot rules. The rows are content,
//! `content/greyhaven/spawns/bandit-highlands.json` (#1575).
//!
//! The templates' level ranges are inherited, so the region is hard only at their top end: the
//! stronghold and the lookout roll level 5, the trail levels 4–5. Spawn IDs 1000–1099 are the
//! region's, after the night raiders.
//!
//! Spawn points are set so no highland tree or rock moves, with the whole wander disc clear of
//! every collider. A viewer anywhere in the yard must stay well inside the protocol's
//! 35-entity packet budget with room for other players (`tests/content/highland_bandits.rs`).

use mmorpg_core::CreatureId;

/// The garrison's creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 1_000..=1_099;
/// Garrison creatures idle within 3 m of their spawn point, clear of the camp's structures.
pub const WANDER_RADIUS_UNITS: i32 = 300;
/// The crossbowman at the Lookout tower's foot.
pub const LOOKOUT: CreatureId = CreatureId::new(1_030);
/// The Lookout crossbowman keeps to the tower's foot.
pub const LOOKOUT_WANDER_RADIUS_UNITS: i32 = 200;
