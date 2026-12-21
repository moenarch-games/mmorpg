//! The missing family and the granary (#1019, slice 4c): the western hamlet's last four stories.
//!
//! - **The Tollys**: Hal, Wenna and young Bram Tolly left their cottage, the one east of the lane
//!   beside Ena's farmhouse, before dawn and hid in the hollow by the plateau's west wall. They stand
//!   there, by their handcart, until a player leads them home: Hal follows the player's trail and
//!   Wenna and Bram walk behind him in a line ([`mmorpg_core::EscortCompanion`]), to Goodwife Ena.
//! - **The granary**: Ena's barn, the hamlet's grain store, is a second raid site
//!   ([`mmorpg_core::RaidSite`]) that only *The Granary Stand*'s defence raids. Redbrands stand up north
//!   of the hamlet and south of it, out of its sight, and walk to the barn's west and south walls.
//!   Three granary hands guard the stores at its doors; two must stand. Survivors withdraw north
//!   of the west fields toward the plateau's north-west corner and leave the world there.
//!   Raiders are the hamlets' spawns 1420-1431.
//!
//! The Tollys and the granary hands stand in `content/greyhaven/spawns/farmland-and-hamlets.json`
//! (#1564).

use mmorpg_core::CreatureSpawn;
use mmorpg_core::{AidKind, AidTask, Civilian, EscortCompanion, NpcId, RaidSite};

use super::raid::{ApproachRow, raid_approaches, staged_raiders};

/// Goodwife Ena, who keeps the granary and gives the four quests.
pub const GOODWIFE_ENA: NpcId = NpcId::new(36);
/// The Tollys: Hal leads, Wenna follows him and Bram follows her.
pub const HAL_TOLLY: NpcId = NpcId::new(54);
pub const WENNA_TOLLY: NpcId = NpcId::new(55);
pub const BRAM_TOLLY: NpcId = NpcId::new(56);
/// The granary hands who guard the stores in a defence.
pub const GRANARY_HANDS: [NpcId; 3] = [NpcId::new(57), NpcId::new(58), NpcId::new(59)];
/// Ena's barn, the western hamlet's fifth farmland building.
pub const GRANARY: u32 = *super::ids::FARMLAND_BUILDINGS.start() + 4;
/// The granary raiders' spawn IDs.
pub const RAIDER_IDS: std::ops::RangeInclusive<u32> = 1_420..=1_431;
/// What a granary hand can take, as Millbrook's farmfolk.
pub const HAND_HEALTH: u32 = 240;

/// Wenna follows Hal and Bram follows his mother.
#[must_use]
pub fn companions() -> Vec<EscortCompanion> {
    vec![
        EscortCompanion {
            npc: WENNA_TOLLY,
            follows: HAL_TOLLY,
        },
        EscortCompanion {
            npc: BRAM_TOLLY,
            follows: WENNA_TOLLY,
        },
    ]
}

#[rustfmt::skip]
const APPROACHES: [ApproachRow; 2] = [
    // North: out of sight beyond the hamlet's north edge, then down past Ploughman Garr's furrows,
    // west of the houses, to the barn's west wall.
    (1_420, [-12_200, 28_200], [120, 0], 0, &[[-11_900, 31_000], [-11_900, 34_400], [-11_520, 35_100]], [0, 110], &[[-11_900, 34_400]]),
    // South: up from the rolling land south of the hamlet to the barn's south wall.
    (1_426, [-11_300, 40_600], [120, 0], 32_768, &[[-10_900, 38_200], [-11_050, 36_520]], [110, 0], &[[-11_000, 37_800], [-11_900, 37_600]]),
];

/// From the barn round the hamlet's west side and north of the west fields, last point the
/// hollow in the plateau's north-west corner where survivors gather before they leave.
#[rustfmt::skip]
const RETREAT: [[i32; 2]; 3] = [
    [-12_000, 29_800],
    [-15_000, 29_200],
    [-18_400, 28_800],
];

/// The reserved raiders' content spawns at their staging slots.
pub(super) fn raider_spawns() -> Vec<CreatureSpawn> {
    staged_raiders(&APPROACHES)
}

/// The granary as a quest defence site: Ena starts its defence, the hands guard its stores, and a
/// defence leaves breaches in its west and south walls to mend.
#[must_use]
pub fn site() -> RaidSite {
    RaidSite {
        name: "Ena's granary".to_owned(),
        objective: GRANARY,
        footprint: [[-11_400, 34_800], [-10_200, 36_400]],
        approaches: raid_approaches(&APPROACHES),
        retreat: RETREAT.to_vec(),
        camp_spread: [0, 100],
        aid: vec![
            AidTask {
                kind: AidKind::MendBreach,
                at: [-11_550, 35_000],
            },
            AidTask {
                kind: AidKind::MendBreach,
                at: [-10_700, 36_550],
            },
        ],
        // No night raid comes here, so nothing is forewarned or braced: the tracks and the
        // lookout are only ever the night raid target's.
        tracks: RETREAT[0],
        lookout: GRANARY_HANDS[0],
        braces: Vec::new(),
        civilians: GRANARY_HANDS
            .map(|npc| Civilian {
                npc,
                at: super::spawns::npc(npc).position,
                health: HAND_HEALTH,
            })
            .to_vec(),
        steward: Some(GOODWIFE_ENA),
        night_only: false,
    }
}
