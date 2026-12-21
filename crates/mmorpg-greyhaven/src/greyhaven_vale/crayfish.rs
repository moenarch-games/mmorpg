//! The Fenwater river crayfish (#996): three River Crayfish lie on the Fenwater's north bank in
//! the alders, some 100 m upstream (west) of Fenford's ford, each on the low margin a metre or
//! so beyond the channel's edge, where the bank is barely above the water. None needs to swim.
//! A player who comes within 4 m is its target: it scuttles after them, raises a claw slowly
//! and pinches on its clip's contact, holding the pinch after it (`creature_attack`). Its
//! front shell and claws turn blows from inside its front arc, like the Redbrand Brute's
//! shield (#953, `guard`); it turns at the bounded engaged rate, so a blow from its side or
//! rear lands. They are ordinary spawns that respawn in place. Spawn IDs 3160–3179 are theirs.
//! They stand in `content/greyhaven/spawns/fenwater-crossing.json` (#1564).

/// The crayfish' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_160..=3_179;
