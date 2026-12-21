//! The Southwood lynxes (#989): three Forest Lynxes lie up along the wood's eastern and
//! southern edge, where the oaks give onto the open slope, 90 m and more off the Southwood
//! Trail. Each holds a short beat of its own and ambushes a player who comes within 4 m: it
//! stalks in at a walk and pounces from a leap out (`creature_attack`). They are ordinary
//! spawns that respawn in place, so a player can seek one out or give the edge a wide berth.
//! Spawn IDs 3100–3119 are theirs.
//! They stand in `content/greyhaven/spawns/southwood.json` (#1564).

/// The lynxes' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_100..=3_119;
