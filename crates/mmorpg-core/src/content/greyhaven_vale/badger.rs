//! The Millbrook badger (#998): one Millbrook Badger keeps a sett at the foot of the tree
//! hedgerow off the south-east corner of Millbrook Farm's field, some 20 m from the field's
//! marauders and well off the farm's roads. It is neutral: a player may watch it nose about its
//! sett from a few metres, or pass by on the field's edge. A player who crowds the sett, within
//! 3 m ([`crate::SETT_RADIUS_UNITS`]), or strikes it is a threat. It hunkers low and faces them
//! behind its guard (a shielded template), rises into a claw-and-bite flurry from its reach
//! (`creature_attack`), and stands open through the bite's recovery before it hunkers again.
//! It shuffles after a target only slowly, so walking away ends the fight. It is an ordinary
//! spawn that respawns in place. Spawn IDs 3200–3219 are the badger's.

use crate::CreatureId;
use crate::content::CreatureSpawn;
use crate::trig::facing::WEST;

use super::units::templates::MILLBROOK_BADGER;

/// The badger's creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_200..=3_219;
/// The sett's mouth (XZ units): the bank behind it backs into the hedgerow and its opening
/// faces west, toward the field. `content/greyhaven/dressing/millbrook-sett.json` places the
/// den kit's mouth here.
pub const SETT: [i32; 2] = [10_010, 8_880];
/// The badger keeps within 0.8 m of its spot before the sett's mouth, clear of the bank.
const WANDER: i32 = 80;
/// `(id, feet XZ in units)`: 1.5 m west of the sett's centre, 3.9 m and more from the
/// hedgerow's trees.
const BADGERS: [(u32, [i32; 2]); 1] = [(3_200, [SETT[0] - 150, SETT[1]])];

/// The badger's creature spawns.
pub(super) fn spawns() -> Vec<CreatureSpawn> {
    BADGERS
        .iter()
        .map(|&(id, position)| CreatureSpawn {
            id: CreatureId::new(id),
            template: MILLBROOK_BADGER,
            position,
            facing: WEST,
            wander_radius: WANDER,
            levels: None,
        })
        .collect()
}
