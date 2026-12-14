//! The `foe-step` workload (#1916, `.performance/contract.json`): on wide flat ground under the
//! fresh fighting rules, `fighters` players each stand 10 m from the next, and `near` brutes that
//! fight on their skeletons stand round each, close enough to fight it at once; `far` brutes
//! stand beyond every player's aggro range. Each measured tick counts what the foes' attack side
//! did: foes ticked, samples of their clubs' lines and bodies placed for those samples.
//! Shared by `mmorpg-core`'s `foe_step` test and `foe_step_work` example.
//! Counters only; nothing is timed.
#![allow(dead_code)]

use std::{error::Error, sync::Arc};

use mmorpg_core::{
    CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, CreatureTemplate,
    CreatureTemplateId, EntityRef, SpawnGrid, StaticCollider, ZoneAreas, ZoneContent,
    ZoneDefinition, ZoneEvent, ZoneId, ZoneSimulation,
};

const BRUTE: CreatureTemplateId = CreatureTemplateId::new(1);
/// Warm ticks before the measurement: every body has settled and every brute engaged.
pub const WARM_UP_TICKS: usize = 4;
/// Measured ticks; each metric is the largest of them: past every brute's first attack and into
/// its second.
pub const MEASURED_TICKS: usize = 420;

/// The largest per-tick work of the measured ticks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FoeStepRun {
    /// Foes whose attack side ticked.
    pub foe_attacks_ticked: usize,
    /// Samples of the cutting clubs' lines.
    pub foe_sweep_samples: usize,
    /// Bodies placed for the cutting foes.
    pub foe_cut_bodies: usize,
    /// Blows the foes landed over the measured ticks.
    pub landed: usize,
}

/// Where player `index` (from 0) stands: a row along X, 10 m apart.
fn spot(index: usize) -> Result<[i32; 2], Box<dyn Error>> {
    Ok([i32::try_from(index)? * 1_000 - 16_000, 0])
}

/// Where the brutes stand round a player (units from its feet): before it and to its sides,
/// within their reach.
pub const NEAR: [[i32; 2]; 4] = [[0, 180], [-170, 60], [170, 60], [0, -180]];

fn content(fighters: usize, near: usize, far: usize) -> Result<Arc<ZoneContent>, Box<dyn Error>> {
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
    let brute = CreatureTemplate {
        id: BRUTE,
        name: "Work Brute".into(),
        family: CreatureFamily::Redbrand,
        behaviour: CreatureBehaviour::Aggressive,
        min_level: 1,
        max_level: 1,
        elite: false,
        health: 50_000,
        health_per_level: 0,
        damage: [1, 1],
        damage_per_level: 0,
        swing_ticks: 60,
        respawn_ticks: 1_800,
        half_extents: [40, 100, 40],
    };
    let spawn = |id: usize, position: [i32; 2]| -> Result<CreatureSpawn, Box<dyn Error>> {
        Ok(CreatureSpawn {
            id: CreatureId::new(u32::try_from(id)? + 1),
            template: BRUTE,
            position,
            facing: 32_768,
            wander_radius: 0,
            levels: None,
        })
    };
    let mut spawns = Vec::new();
    for index in 0..fighters {
        let [x, z] = spot(index)?;
        for [dx, dz] in NEAR.iter().take(near) {
            spawns.push(spawn(spawns.len(), [x + dx, z + dz])?);
        }
    }
    // The rest stand far south, beyond every player's aggro range.
    for index in 0..far {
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
            vec![brute],
            spawns,
            Vec::new(),
            [0, -3_000],
        )?
        .with_creature_abilities(Vec::new())?
        .with_fight_rules(mmorpg_core::fight_rules())
        .with_foes(vec![(BRUTE, "brute".to_owned())])?,
    ))
}

/// Measures [`MEASURED_TICKS`] warm ticks of the workload.
pub fn measure(fighters: usize, near: usize, far: usize) -> Result<FoeStepRun, Box<dyn Error>> {
    let content = content(fighters, near, far)?;
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))?;
    for player in 1..=fighters {
        zone.add_player(u32::try_from(player)?)?;
    }
    zone.advance_tick()?;
    let mut state = zone.snapshot()?;
    for (index, player) in state.players.iter_mut().enumerate() {
        let [x, z] = spot(index)?;
        #[allow(clippy::cast_precision_loss)]
        let (x, z) = (x as f32, z as f32);
        player.position = [x, 90.0, z];
    }
    let mut zone = ZoneSimulation::from_snapshot(state, content)?;
    for _ in 0..WARM_UP_TICKS {
        zone.advance_tick()?;
    }
    let mut run = FoeStepRun::default();
    for _ in 0..MEASURED_TICKS {
        zone.advance_tick()?;
        let work = zone.tick_work();
        run.foe_attacks_ticked = run.foe_attacks_ticked.max(work.foe_attacks_ticked);
        run.foe_sweep_samples = run.foe_sweep_samples.max(work.foe_sweep_samples);
        run.foe_cut_bodies = run.foe_cut_bodies.max(work.foe_cut_bodies);
        for player in 1..=fighters {
            let view = zone.snapshot_for_player(u32::try_from(player)?)?;
            run.landed += view
                .events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        ZoneEvent::DamageTaken {
                            source: EntityRef::Creature(_),
                            ..
                        }
                    )
                })
                .count();
        }
    }
    Ok(run)
}

/// One `foe-step` sample in the work-evidence shape.
pub fn sample(fighters: usize, near: usize, far: usize) -> Result<String, Box<dyn Error>> {
    let run = measure(fighters, near, far)?;
    Ok(format!(
        "{{\"dimensions\":{{\"fighters\":{fighters},\"near\":{near},\"far\":{far}}},\"metrics\":{{\"foe_attacks_ticked\":{},\"foe_sweep_samples\":{},\"foe_cut_bodies\":{}}}}}",
        run.foe_attacks_ticked, run.foe_sweep_samples, run.foe_cut_bodies
    ))
}

/// The contract's scale points: (fighters, near, far).
pub const SCALE_POINTS: [(usize, usize, usize); 6] = [
    (1, 2, 16),
    (8, 2, 16),
    (32, 2, 16),
    (8, 1, 16),
    (8, 4, 16),
    (8, 2, 64),
];
