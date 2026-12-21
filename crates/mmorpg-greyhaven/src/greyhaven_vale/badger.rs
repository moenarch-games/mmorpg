//! The Millbrook badger (#998): one Millbrook Badger keeps a sett at the foot of the tree
//! hedgerow off the south-east corner of Millbrook Farm's field, some 20 m from the field's
//! marauders and well off the farm's roads. It is neutral: a player may watch it nose about its
//! sett from a few metres, or pass by on the field's edge. A player who crowds the sett, within
//! 3 m ([`mmorpg_core::SETT_RADIUS_UNITS`]), or strikes it is a threat. It hunkers low and faces them
//! behind its guard (a shielded template), rises into a claw-and-bite flurry from its reach
//! (`creature_attack`), and stands open through the bite's recovery before it hunkers again.
//! It shuffles after a target only slowly, so walking away ends the fight. It is an ordinary
//! spawn that respawns in place. Spawn IDs 3200–3219 are the badger's.
//! It stands in `content/greyhaven/spawns/millbrook-farm.json` (#1564).

/// The badger's creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_200..=3_219;
/// The sett's mouth (XZ units): the bank behind it backs into the hedgerow and its opening
/// faces west, toward the field. `content/greyhaven/dressing/millbrook-sett.json` places the
/// den kit's mouth here.
pub const SETT: [i32; 2] = [10_010, 8_880];
