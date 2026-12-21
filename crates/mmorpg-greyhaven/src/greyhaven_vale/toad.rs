//! The bog toads (#1000): two Bog Toads squat on the level rim of the Heron Pool, the shallow
//! pool at the Heron Path's end, 2–3 m beyond its edge on dry, even ground and 50 m and more
//! from the wetlands' boars and wolves. They are aggressive. From up to 12 m and in sight a toad
//! spits a green glob (Bog Spit, a creature ability whose projectile cover or a raised shield
//! stops); close in it crouches and hops onto its target (`creature_attack`), sitting still
//! after the slam. It crawls slowly between them, so the player picks the range: close the gap
//! through its spits, or stand off and trade at range. They are ordinary spawns that respawn in
//! place. Spawn IDs 3240–3259 are theirs.
//! They stand in `content/greyhaven/spawns/marsh-lake-wetlands.json` (#1564).

/// The toads' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_240..=3_259;
/// The Heron Pool's centre (XZ units), [`super::marsh::WATERS`]' "Heron Pool".
pub const HERON_POOL: [i32; 2] = [52_000, 14_000];
