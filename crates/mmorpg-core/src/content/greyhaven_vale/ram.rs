//! The highland rams (#999): two Highland Rams graze a smooth grass slope on the Crown
//! Foothills' eastern flank, about a 1-in-6 grade with even footing, some 40 m off the nearest
//! road and 30 m and more from the foothills' other creatures, so the slope has open approach
//! and retreat routes. They are neutral: a player may watch them graze. But each keeps its
//! ground, and a player who comes within 7 m of an idle ram is a threat: it lowers its head and
//! stamps, then rushes and butts (`creature_attack`), shoving what it strikes, and stands
//! winded after. Stepping aside as it rushes dodges it. They are ordinary spawns that respawn
//! in place. Spawn IDs 3220–3239 are theirs.

use crate::CreatureId;
use crate::content::CreatureSpawn;
use crate::trig::facing::{EAST, NORTH};

use super::units::templates::HIGHLAND_RAM;

/// The rams' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_220..=3_239;
/// A ram grazes within 4 m of its spot on the slope.
const WANDER: i32 = 400;

/// `(id, feet XZ in metres, facing)`: 28 m apart along the slope.
const RAMS: [(u32, [i32; 2], u16); 2] = [(3_220, [-860, -520], EAST), (3_221, [-880, -540], NORTH)];

/// The rams' creature spawns.
pub(super) fn spawns() -> Vec<CreatureSpawn> {
    RAMS.iter()
        .map(|&(id, [x, z], facing)| CreatureSpawn {
            id: CreatureId::new(id),
            template: HIGHLAND_RAM,
            position: [x * 100, z * 100],
            facing,
            wander_radius: WANDER,
            levels: None,
        })
        .collect()
}
