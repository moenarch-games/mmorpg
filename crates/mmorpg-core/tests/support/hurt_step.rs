//! The `hurt-test` workload (#1539, `.performance/contract.json`): on wide flat ground, `pairs`
//! players each stand 10 m from the next, swinging their fists every tick at a wolf standing
//! before them, all in step, while `idle` wolves sleep far away. Each measured tick counts the
//! hurt-volume work every attack's resolution did: bodies placed, volume tests and distance
//! evaluations. Shared by `mmorpg-core`'s `hurt_step` test and `hurt_step_work` example.
//! Counters only; nothing is timed.
#![allow(dead_code)]

use std::{error::Error, sync::Arc};

use mmorpg_core::{
    CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, CreatureTemplate,
    CreatureTemplateId, SpawnGrid, StaticCollider, ZoneAreas, ZoneCommand, ZoneContent,
    ZoneDefinition, ZoneId, ZoneSimulation,
};

const WOLF: CreatureTemplateId = CreatureTemplateId::new(1);
/// Warm ticks before the measurement: every body has settled on the ground.
pub const WARM_UP_TICKS: usize = 4;
/// Measured ticks; each metric is the largest of them: through the fighters' first strikes'
/// contact, which every fighter reaches in the same tick against an untouched wolf.
pub fn measured_ticks() -> usize {
    usize::from(
        mmorpg_core::FamilyMelee::of(mmorpg_core::WeaponFamily::Unarmed).chain[0].contact_ticks,
    ) + 2
}
/// Yaw 0 faces +Z, where each wolf stands.
const NORTH: u16 = 0;
const SOUTH: u16 = 32_768;

/// The largest per-tick work of the measured ticks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HurtStepRun {
    pub hurt_bodies_placed: usize,
    pub hurt_volume_tests: usize,
    pub hurt_distance_evaluations: usize,
    /// Hit reactions the reaction step advanced (#1627): the struck wolves' flinches.
    pub reactions_advanced: usize,
    /// Strikes that landed over the measured ticks.
    pub landed: usize,
}

/// Where player `index` (from 0) stands: a row along X, 10 m apart.
fn spot(index: usize) -> Result<[i32; 2], Box<dyn Error>> {
    Ok([i32::try_from(index)? * 1_000 - 8_000, 0])
}

fn content(pairs: usize, idle: usize) -> Result<Arc<ZoneContent>, Box<dyn Error>> {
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
        behaviour: CreatureBehaviour::Neutral,
        min_level: 1,
        max_level: 1,
        elite: false,
        health: 50_000,
        health_per_level: 0,
        damage: [1, 1],
        damage_per_level: 0,
        swing_ticks: 60,
        respawn_ticks: 1_800,
        half_extents: [40, 45, 40],
    };
    let spawn =
        |id: usize, position: [i32; 2], facing: u16| -> Result<CreatureSpawn, Box<dyn Error>> {
            Ok(CreatureSpawn {
                id: CreatureId::new(u32::try_from(id)? + 1),
                template: WOLF,
                position,
                facing,
                wander_radius: 0,
                levels: None,
            })
        };
    let mut spawns = Vec::new();
    // One wolf 1.1 m north of each player, facing it: in the player's fists.
    for index in 0..pairs {
        let [x, z] = spot(index)?;
        spawns.push(spawn(spawns.len(), [x, z + 110], SOUTH)?);
    }
    // Sleepers far south, beyond every player's wake radius.
    for index in 0..idle {
        let value = i32::try_from(index)?;
        let at = [
            (value % 16) * 1_500 - 12_000,
            -30_000 - (value / 16) * 1_500,
        ];
        spawns.push(spawn(spawns.len(), at, NORTH)?);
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

/// The zone of the workload, warmed up: player `i + 1` fights wolf `i + 1`.
pub fn warm_zone(pairs: usize, idle: usize) -> Result<ZoneSimulation, Box<dyn Error>> {
    let content = content(pairs, idle)?;
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))?;
    for player in 1..=pairs {
        zone.add_player(u32::try_from(player)?)?;
    }
    zone.advance_tick()?;
    let mut state = zone.snapshot()?;
    for index in 0..pairs {
        let player = u32::try_from(index + 1)?;
        let [x, z] = spot(index)?;
        #[allow(clippy::cast_precision_loss)]
        let (x, z) = (x as f32, z as f32);
        state.players[index].position = [x, 90.0, z];
        state.players[index].facing = NORTH;
        let _ = player;
        state.creatures[index].position = [x, 45.0, z + 110.0];
    }
    let mut zone = ZoneSimulation::from_snapshot(state, content)?;
    for _ in 0..WARM_UP_TICKS {
        zone.advance_tick()?;
    }
    Ok(zone)
}

/// Measures [`measured_ticks`] warm ticks of the workload.
pub fn measure(pairs: usize, idle: usize) -> Result<HurtStepRun, Box<dyn Error>> {
    let mut zone = warm_zone(pairs, idle)?;
    let mut run = HurtStepRun::default();
    for tick in 0..measured_ticks() {
        // Every fighter presses its swing each tick; the swing timer paces its strikes.
        for player in 1..=pairs {
            let player = u32::try_from(player)?;
            zone.apply_command(
                player,
                u32::try_from(tick)? + 1,
                ZoneCommand::Swing {
                    facing: NORTH,
                    aim: None,
                },
            )?;
        }
        zone.advance_tick()?;
        let work = zone.tick_work();
        run.hurt_bodies_placed = run.hurt_bodies_placed.max(work.hurt_bodies_placed);
        run.hurt_volume_tests = run.hurt_volume_tests.max(work.hurt_volume_tests);
        run.hurt_distance_evaluations = run
            .hurt_distance_evaluations
            .max(work.hurt_distance_evaluations);
        run.reactions_advanced = run.reactions_advanced.max(work.reactions_advanced);
        for player in 1..=pairs {
            let view = zone.snapshot_for_player(u32::try_from(player)?)?;
            run.landed += view
                .events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        mmorpg_core::ZoneEvent::AttackPerformed {
                            source: mmorpg_core::EntityRef::Player(_),
                            target: Some(_),
                        }
                    )
                })
                .count();
        }
    }
    Ok(run)
}

/// One `hurt-test` sample in the work-evidence shape.
pub fn sample(pairs: usize, idle: usize) -> Result<String, Box<dyn Error>> {
    let run = measure(pairs, idle)?;
    Ok(format!(
        "{{\"dimensions\":{{\"pairs\":{pairs},\"idle\":{idle}}},\"metrics\":{{\"hurt_bodies_placed\":{},\"hurt_volume_tests\":{},\"hurt_distance_evaluations\":{},\"reactions_advanced\":{}}}}}",
        run.hurt_bodies_placed,
        run.hurt_volume_tests,
        run.hurt_distance_evaluations,
        run.reactions_advanced
    ))
}

/// The contract's scale points: (pairs, idle).
pub const SCALE_POINTS: [(usize, usize); 5] = [(1, 16), (4, 16), (16, 16), (4, 64), (4, 160)];
