//! The farmland hamlets' creatures (#859), for the hamlets' quests: grain rats about the western
//! hamlet's barn, young boars in the barley west of the southern hamlet and a timber wolf pack
//! east of the eastern hamlet's pastures, on the existing templates, AI, leash, respawn and loot
//! rules. Each spawn's wander disc keeps clear of the hamlets' structures, roads, fields and every
//! resident's way. Spawn IDs 1400–1419 are the hamlets'. They stand in
//! `content/greyhaven/spawns/farmland-and-hamlets.json` (#1564).

/// The hamlets' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 1_400..=1_419;
