//! The bog toads (#1000): two Bog Toads squat on the level rim of the Heron Pool, the shallow
//! pool at the Heron Path's end, 2–3 m beyond its edge on dry, even ground and 50 m and more
//! from the wetlands' boars and wolves. They are aggressive. From up to 12 m and in sight a toad
//! spits a green glob (Bog Spit, a creature ability whose projectile cover or a raised shield
//! stops); close in it crouches and hops onto its target (`creature_attack`), sitting still
//! after the slam. It crawls slowly between them, so the player picks the range: close the gap
//! through its spits, or stand off and trade at range. They are ordinary spawns that respawn in
//! place. Spawn IDs 3240–3259 are theirs.

use crate::CreatureId;
use crate::content::CreatureSpawn;
use crate::trig::facing::{SOUTH, WEST};

use super::units::templates::BOG_TOAD;

/// The toads' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_240..=3_259;
/// The Heron Pool's centre (XZ units), [`super::marsh::WATERS`]' "Heron Pool".
pub const HERON_POOL: [i32; 2] = [52_000, 14_000];
/// A toad squats within 1.5 m of its spot on the rim, never down the bank or into the pool.
const WANDER: i32 = 150;

/// `(id, feet XZ in units, facing)`: on the pool's north-east rim, 23 m from its centre and 17 m
/// apart, facing the pool.
const TOADS: [(u32, [i32; 2], u16); 2] = [
    (3_240, [54_124, 14_880], WEST),
    (3_241, [52_880, 16_124], SOUTH),
];

/// The toads' creature spawns.
pub(super) fn spawns() -> Vec<CreatureSpawn> {
    TOADS
        .iter()
        .map(|&(id, position, facing)| CreatureSpawn {
            id: CreatureId::new(id),
            template: BOG_TOAD,
            position,
            facing,
            wander_radius: WANDER,
            levels: None,
        })
        .collect()
}
