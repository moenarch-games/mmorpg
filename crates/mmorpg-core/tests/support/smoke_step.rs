//! The `smoke-step` workload (#949, `.performance/contract.json`): on wide flat ground, `clouds`
//! players each stand 10 m from the next with an engaged wolf beside them, blinded by the smoke
//! cloud its player threw over it, while `idle` wolves sleep far away. Each measured tick counts
//! the smoke work: clouds the smoke step visited and threat entries the creature decisions looked
//! up against the clouds. Shared by `mmorpg-core`'s `smoke_step` test and `smoke_step_work`
//! example. Counters only; nothing is timed.
#![allow(dead_code)]

use std::{error::Error, sync::Arc};

use mmorpg_core::{
    CreatureAi, CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, CreatureTemplate,
    CreatureTemplateId, EntityRef, SmokeCloud, SpawnGrid, StaticCollider, ThreatEntry, ZoneAreas,
    ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation,
};

const WOLF: CreatureTemplateId = CreatureTemplateId::new(1);
/// Warm ticks before the measurement: every body has settled on the ground.
pub const WARM_UP_TICKS: usize = 4;
/// Measured ticks; each metric is the largest of them. Warm-up and measurement stay well inside
/// the clouds' 4 s.
pub const MEASURED_TICKS: usize = 16;

/// The largest per-tick work of the measured ticks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SmokeStepRun {
    pub smoke_clouds_visited: usize,
    pub smoke_entries_checked: usize,
    /// Smoked wolves still engaged after the last measured tick: blinded, none evaded.
    pub engaged: usize,
}

/// Where player `index` (from 0) stands: a row along X, 10 m apart.
fn spot(index: usize) -> Result<[i32; 2], Box<dyn Error>> {
    Ok([i32::try_from(index)? * 1_000 - 8_000, 0])
}

fn content(clouds: usize, idle: usize) -> Result<Arc<ZoneContent>, Box<dyn Error>> {
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [-3_200, -3_200],
            columns: 64,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [40_000, 50, 40_000],
        }],
    )?;
    let wolf = CreatureTemplate {
        id: WOLF,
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
    };
    let spawn = |id: usize, position: [i32; 2]| -> Result<CreatureSpawn, Box<dyn Error>> {
        Ok(CreatureSpawn {
            id: CreatureId::new(u32::try_from(id)? + 1),
            template: WOLF,
            position,
            facing: 0,
            wander_radius: 0,
            levels: None,
        })
    };
    let mut spawns = Vec::new();
    // One wolf 1.5 m north of each player.
    for index in 0..clouds {
        let [x, z] = spot(index)?;
        spawns.push(spawn(spawns.len(), [x, z + 150])?);
    }
    // Sleepers far south, beyond every player's wake radius.
    for index in 0..idle {
        let value = i32::try_from(index)?;
        let at = [
            (value % 16) * 1_500 - 12_000,
            -30_000 - (value / 16) * 1_500,
        ];
        spawns.push(spawn(spawns.len(), at)?);
    }
    Ok(Arc::new(
        ZoneContent::new(
            definition,
            ZoneAreas::default(),
            vec![wolf],
            spawns,
            Vec::new(),
            [0, -3_000],
        )?
        .with_creature_abilities(Vec::new())?,
    ))
}

/// The zone of the workload, warmed up: player `i + 1` fights wolf `i + 1` under its own cloud.
pub fn warm_zone(clouds: usize, idle: usize) -> Result<ZoneSimulation, Box<dyn Error>> {
    let content = content(clouds, idle)?;
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))?;
    for player in 1..=clouds {
        zone.add_player(u32::try_from(player)?)?;
    }
    zone.advance_tick()?;
    let mut state = zone.snapshot()?;
    for index in 0..clouds {
        let player = u32::try_from(index + 1)?;
        let [x, z] = spot(index)?;
        #[allow(clippy::cast_precision_loss)]
        let (x, z) = (x as f32, z as f32);
        state.players[index].position = [x, 90.0, z];
        let wolf = &mut state.creatures[index];
        wolf.position = [x, 45.0, z + 150.0];
        wolf.ai = CreatureAi::Engaged;
        wolf.threat = vec![ThreatEntry {
            entity: EntityRef::Player(player),
            threat: 10,
        }];
        state.smoke.push(SmokeCloud {
            caster: player,
            centre: [x as i32, 15, z as i32 + 150],
            radius: 300,
            until: state.tick + u64::from(mmorpg_core::ability::smoke_bomb_ticks()),
            released: Vec::new(),
        });
    }
    let mut zone = ZoneSimulation::from_snapshot(state, content)?;
    for _ in 0..WARM_UP_TICKS {
        zone.advance_tick()?;
    }
    Ok(zone)
}

/// Measures [`MEASURED_TICKS`] warm ticks of the workload.
pub fn measure(clouds: usize, idle: usize) -> Result<SmokeStepRun, Box<dyn Error>> {
    let mut zone = warm_zone(clouds, idle)?;
    let mut run = SmokeStepRun::default();
    for _ in 0..MEASURED_TICKS {
        zone.advance_tick()?;
        let work = zone.tick_work();
        run.smoke_clouds_visited = run.smoke_clouds_visited.max(work.smoke_clouds_visited);
        run.smoke_entries_checked = run.smoke_entries_checked.max(work.smoke_entries_checked);
    }
    let state = zone.snapshot()?;
    run.engaged = state.creatures[..clouds]
        .iter()
        .filter(|wolf| wolf.ai == CreatureAi::Engaged)
        .count();
    Ok(run)
}

/// One `smoke-step` sample in the work-evidence shape.
pub fn sample(clouds: usize, idle: usize) -> Result<String, Box<dyn Error>> {
    let run = measure(clouds, idle)?;
    Ok(format!(
        "{{\"dimensions\":{{\"clouds\":{clouds},\"idle\":{idle}}},\"metrics\":{{\"smoke_clouds_visited\":{},\"smoke_entries_checked\":{}}}}}",
        run.smoke_clouds_visited, run.smoke_entries_checked
    ))
}

/// The contract's scale points: (clouds, idle). At most [`mmorpg_core::MAX_SMOKE_CLOUDS`] clouds
/// stand in a zone.
pub const SCALE_POINTS: [(usize, usize); 5] = [(2, 16), (4, 16), (16, 16), (4, 64), (4, 160)];
