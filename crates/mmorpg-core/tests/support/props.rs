//! Arenas of the world's props: rolling and sliding ones on clear ground, and a watch post whose
//! pieces break.
#![allow(dead_code)]

use std::sync::Arc;

use mmorpg_core::{
    CreatureBehaviour, CreatureFamily, CreatureSpawn, CreatureTemplate, CreatureTemplateId, Npc,
    PieceId, PropKind, StaticCollider, StructurePiece, StructureSite, ZoneAreas, ZoneContent,
};

use super::arena::{self, BOAR};

pub const BOULDER: CreatureTemplateId = CreatureTemplateId::new(6);

pub fn boulder() -> CreatureTemplate {
    CreatureTemplate {
        id: BOULDER,
        name: "Test Boulder".into(),
        family: CreatureFamily::Prop,
        behaviour: CreatureBehaviour::Prop(PropKind::Boulder),
        half_extents: [70, 70, 70],
        ..arena::wolf(1, [1, 1])
    }
}

/// Flat ground and `walls`, the player spawn slots 70 m off the origin, without creature
/// abilities.
pub fn clear_ground(
    walls: Vec<StaticCollider>,
    templates: Vec<CreatureTemplate>,
    spawns: Vec<CreatureSpawn>,
    npcs: Vec<Npc>,
) -> ZoneContent {
    ZoneContent::new(
        arena::ground_with([-5_000, -5_000], walls),
        ZoneAreas::default(),
        templates,
        spawns,
        npcs,
        arena::GRAVEYARD,
    )
    .unwrap()
    .with_creature_abilities(Vec::new())
    .unwrap()
}

/// Flat ground, a sturdy neutral boar 14.5 m south between two weak walls and a deck on both.
/// Wall 1 leaves `rubble` where it breaks.
pub fn watch_post(
    npcs: Vec<Npc>,
    regrowth_ticks: u32,
    rubble: Option<([i32; 3], [i32; 3])>,
) -> ZoneContent {
    let wall = |id: u32, x: i32, rubble| StructurePiece {
        id: PieceId::new(id),
        site: 1,
        body: 50 + id,
        position: [x, 125, -1_450],
        half_extents: [20, 125, 150],
        health: 10,
        supports: Vec::new(),
        name: format!("wall {id}"),
        rubble,
        material: mmorpg_core::PieceMaterial::Timber,
    };
    let deck = StructurePiece {
        position: [0, 265, -1_450],
        half_extents: [320, 15, 160],
        supports: vec![PieceId::new(1), PieceId::new(2)],
        name: "deck".into(),
        ..wall(3, 0, None)
    };
    let boar = CreatureTemplate {
        health: 400,
        ..arena::boar()
    };
    let spawns = vec![arena::spawn(1, BOAR, [0, -1_450])];
    Arc::unwrap_or_clone(arena::arena(vec![boar], spawns, npcs))
        .with_creature_abilities(Vec::new())
        .unwrap()
        .with_structures(
            vec![StructureSite {
                id: 1,
                name: "Test Post".into(),
                regrowth_ticks,
            }],
            vec![wall(1, -300, rubble), wall(2, 300, None), deck],
        )
        .unwrap()
}
