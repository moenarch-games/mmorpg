//! The Southwood stags (#997): two Southwood Stags graze the open meadow on Southwood's western
//! edge, where the oaks give way to grass, 28 m and more off any road and far from the wood's
//! wolves, boars and lynxes. They are neutral: a player may watch one graze, or hunt it. But
//! each keeps its ground, and a player who comes within 7 m of an idle stag is a threat: it
//! throws its head up in alarm, then lowers its antlers and charges (`creature_attack`), and
//! stands blown after the blow. Stepping aside as it charges dodges it. They are ordinary
//! spawns that respawn in place. Spawn IDs 3180–3199 are theirs.
//! They stand in `content/greyhaven/spawns/southwood.json` (#1564).

/// The stags' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_180..=3_199;
