//! The highland rams (#999): two Highland Rams graze a smooth grass slope on the Crown
//! Foothills' eastern flank, about a 1-in-6 grade with even footing, some 40 m off the nearest
//! road and 30 m and more from the foothills' other creatures, so the slope has open approach
//! and retreat routes. They are neutral: a player may watch them graze. But each keeps its
//! ground, and a player who comes within 7 m of an idle ram is a threat: it lowers its head and
//! stamps, then rushes and butts (`creature_attack`), shoving what it strikes, and stands
//! winded after. Stepping aside as it rushes dodges it. They are ordinary spawns that respawn
//! in place. Spawn IDs 3220–3239 are theirs.
//! They stand in `content/greyhaven/spawns/crown-foothills.json` (#1564).

/// The rams' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_220..=3_239;
