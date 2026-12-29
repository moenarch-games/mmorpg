//! Wide flat ground and its people for the work-counter workloads: each root that includes a
//! workload declares this module once, as `crate::work_ground`.
#![allow(dead_code)]

use std::{error::Error, sync::Arc};

use mmorpg_core::{
    Area, AreaId, CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, CreatureTemplate,
    CreatureTemplateId, NpcId, QuestId, SpawnGrid, StaticCollider, ZoneAreas, ZoneCommand,
    ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation,
};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub const TEMPLATE: CreatureTemplateId = CreatureTemplateId::new(1);

/// 800 m of flat ground with `columns` spawn slots to a row from `origin`.
pub fn definition(origin: [i32; 2], columns: u16) -> Result<ZoneDefinition> {
    Ok(ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin,
            columns,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [40_000, 50, 40_000],
        }],
    )?)
}

/// The road workloads' ground: one area, the spawn slots far south of the roads.
pub fn roads(area: &str) -> Result<(ZoneDefinition, ZoneAreas)> {
    let (min, max) = ([-39_000, -39_000], [39_000, 39_000]);
    let area = Area::new(AreaId::new(1), area, min, max)?;
    let areas = ZoneAreas::new(vec![area])?;
    Ok((definition([-3_200, -15_000], 64)?, areas))
}

pub fn wolf() -> CreatureTemplate {
    CreatureTemplate {
        id: TEMPLATE,
        name: "Work Wolf".into(),
        family: CreatureFamily::Wolf,
        behaviour: CreatureBehaviour::Aggressive,
        min_level: 1,
        max_level: 1,
        elite: false,
        health: 5_000,
        health_per_level: 0,
        damage: [1, 1],
        damage_per_level: 0,
        swing_ticks: 60,
        respawn_ticks: 1_800,
        half_extents: [40, 45, 40],
    }
}

pub fn bandit() -> CreatureTemplate {
    CreatureTemplate {
        name: "Work Bandit".into(),
        family: CreatureFamily::Redbrand,
        health: 50,
        half_extents: [30, 90, 30],
        ..wolf()
    }
}

/// The creature after `index` others, standing still.
pub fn spawn(index: usize, position: [i32; 2], facing: u16) -> Result<CreatureSpawn> {
    Ok(CreatureSpawn {
        id: CreatureId::new(u32::try_from(index)? + 1),
        template: TEMPLATE,
        position,
        facing,
        wander_radius: 0,
        levels: None,
    })
}

/// Where player `index` (from 0) stands: a row along X from `west`, 10 m apart.
pub fn row(index: usize, west: i32) -> Result<[i32; 2]> {
    Ok([i32::try_from(index)? * 1_000 + west, 0])
}

/// Spot `index` of a grid far south, beyond every player's reach and wake radius.
pub fn far_south(index: usize) -> Result<[i32; 2]> {
    let value = i32::try_from(index)?;
    Ok([
        (value % 16) * 1_500 - 12_000,
        -30_000 - (value / 16) * 1_500,
    ])
}

/// `spawns` of `template` on `definition`, without creature abilities.
pub fn creatures(
    definition: ZoneDefinition,
    template: CreatureTemplate,
    spawns: Vec<CreatureSpawn>,
) -> Result<Arc<ZoneContent>> {
    let content = ZoneContent::new(
        definition,
        ZoneAreas::default(),
        vec![template],
        spawns,
        Vec::new(),
        [0, -3_000],
    )?;
    Ok(Arc::new(content.with_creature_abilities(Vec::new())?))
}

/// Restores `zone` with starter `index + 1` at `at(index)` and idle player `starters + 1 + i` far
/// south.
fn place(
    zone: &ZoneSimulation,
    starters: usize,
    at: impl Fn(usize) -> Result<[i32; 2]>,
) -> Result<ZoneSimulation> {
    let mut state = zone.snapshot()?;
    for record in &mut state.players {
        let index = usize::try_from(record.player_id - 1)?;
        let [x, z] = if index < starters {
            at(index)?
        } else {
            let index = i32::try_from(index - starters)?;
            [(index % 64) * 400 - 32 * 400, -32_000 - (index / 64) * 400]
        };
        record.position = mmorpg_core::physics::from_units([x, 90, z]);
        record.velocity = [0.0; 3];
    }
    let content = Arc::clone(zone.content());
    Ok(ZoneSimulation::from_snapshot(state, content)?)
}

/// The zone of a road workload: starter `index + 1` took quest `quest(index)` from `npc(index)`
/// at `beside(index)`, set its run off with the quest action and walked far off, west of every
/// road, `warm_up` ticks ago; `idle` players stand far south.
pub fn started_runs(
    content: Arc<ZoneContent>,
    [starters, idle]: [usize; 2],
    npc: impl Fn(usize) -> Result<NpcId>,
    quest: impl Fn(usize) -> Result<QuestId>,
    beside: impl Fn(usize) -> Result<[i32; 2]>,
    warm_up: usize,
) -> Result<ZoneSimulation> {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content)?;
    for player in 1..=starters + idle {
        zone.add_player(u32::try_from(player)?)?;
    }
    let mut zone = place(&zone, starters, beside)?;
    zone.advance_tick()?;
    for index in 0..starters {
        let accept = ZoneCommand::AcceptQuest {
            npc: npc(index)?,
            quest: quest(index)?.get(),
        };
        zone.apply_command(u32::try_from(index + 1)?, 1, accept)?;
    }
    zone.advance_tick()?;
    for index in 0..starters {
        let start = ZoneCommand::QuestAction { npc: npc(index)? };
        zone.apply_command(u32::try_from(index + 1)?, 2, start)?;
    }
    zone.advance_tick()?;
    let mut zone = place(&zone, starters, |index| {
        Ok([-36_000, -30_000 + i32::try_from(index)? * 400])
    })?;
    for _ in 0..warm_up {
        zone.advance_tick()?;
    }
    Ok(zone)
}
