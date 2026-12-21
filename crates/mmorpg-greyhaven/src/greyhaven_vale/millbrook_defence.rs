//! Millbrook Farm's defence (#1019, *Barricades at Millbrook* and *Hold Until Dawn*): two
//! timber barricades players raise across the raiders' north and east approaches, the timber
//! pile they carry the timber from, and the farmfolk who hold the barn's doors in a defence.
//!
//! The north barricade stands across the Rim Trail's descent into the farmyard, the east one
//! across the open rim east of the barn; both are 4 m of knee-high timber the raiders must walk
//! round. They start unbuilt and stand for a while once raised ([`mmorpg_core::ConstructionSite`]).
//! Marta Mill keeps the barn's west door; Farmhands Cole and Edda the east wall's two doors.
//! They stand at their doors in `content/greyhaven/spawns/millbrook-farm.json` (#1564).

use mmorpg_core::{
    Civilian, ConstructionSite, LoadSpotId, NpcId, PieceId, StructurePiece, StructureSite,
};

/// The barricades' site: a broken one regrows its damage, never itself from nothing.
pub const SITE: u32 = 2;
/// The north and east barricades.
pub const NORTH_BARRICADE: PieceId = PieceId::new(4);
pub const EAST_BARRICADE: PieceId = PieceId::new(5);
/// Millbrook's timber pile, between the farmhouse and the barn: a load source in
/// `content/greyhaven/quests/`.
pub const TIMBER_PILE: LoadSpotId = LoadSpotId::new(2);
/// Timber loads one barricade takes.
pub const TIMBER_PER_BARRICADE: u8 = 2;

/// The farmfolk (#1019): Osric's wife and his two farmhands.
pub const MARTA_MILL: NpcId = NpcId::new(46);
pub const FARMHAND_COLE: NpcId = NpcId::new(47);
pub const FARMHAND_EDDA: NpcId = NpcId::new(48);
/// What a civilian can take: about a minute and a half of one raider's blows.
pub const CIVILIAN_HEALTH: u32 = 240;

/// The barricades' site.
#[must_use]
pub fn site() -> StructureSite {
    StructureSite {
        id: SITE,
        name: "Millbrook Farm".to_owned(),
        regrowth_ticks: mmorpg_core::long_ticks_from_ms(300_000),
    }
}

/// The two barricades: 4 m long, 1.2 m high and 0.5 m thick, on the ground.
#[must_use]
pub fn barricades() -> Vec<StructurePiece> {
    let piece =
        |id: PieceId, body: u32, [x, z]: [i32; 2], half: [i32; 2], name: &str| StructurePiece {
            id,
            site: SITE,
            body,
            position: [x, super::VALE_DEFINITION.ground_at(x, z) + 60, z],
            half_extents: [half[0], 60, half[1]],
            health: 90,
            supports: Vec::new(),
            name: name.to_owned(),
            rubble: None,
            material: mmorpg_core::PieceMaterial::Timber,
        };
    let [north, east] = [
        *super::ids::MILLBROOK_BARRICADES.start(),
        *super::ids::MILLBROOK_BARRICADES.end(),
    ];
    vec![
        // Across the Rim Trail's descent, between its two last bends.
        piece(
            NORTH_BARRICADE,
            north,
            [6_650, 3_350],
            [200, 25],
            "the north barricade",
        ),
        // Across the open rim east of the barn.
        piece(
            EAST_BARRICADE,
            east,
            [9_050, 3_850],
            [25, 200],
            "the east barricade",
        ),
    ]
}

/// Both barricades take two loads of the timber pile's.
#[must_use]
pub fn constructions() -> Vec<ConstructionSite> {
    [NORTH_BARRICADE, EAST_BARRICADE]
        .map(|piece| ConstructionSite {
            piece,
            source: TIMBER_PILE,
            materials: TIMBER_PER_BARRICADE,
        })
        .to_vec()
}

/// The farmfolk as the raid site's civilians, at their doors.
#[must_use]
pub fn civilians() -> Vec<Civilian> {
    [MARTA_MILL, FARMHAND_COLE, FARMHAND_EDDA]
        .map(|npc| Civilian {
            npc,
            at: super::spawns::npc(npc).position,
            health: CIVILIAN_HEALTH,
        })
        .to_vec()
}
