//! The `crossing-step` workload (#1019, `.performance/contract.json`): on wide flat ground,
//! `crossings` carters drive their carts north along their own straight roads for the whole
//! measurement, each started by its own player who then walks far off, while three raiders of each
//! run for its cart and `idle` players stand far south. Each measured tick counts the crossing
//! step's work: crossings visited and raiders visited. Shared by `mmorpg-core`'s `crossing_step`
//! test and `step_work` example. Counters only; nothing is timed.
#![allow(dead_code)]

use std::{error::Error, sync::Arc};

use crate::work_ground;

use mmorpg_core::{
    CreatureId, CreatureSpawn, CrossingRaider, Npc, NpcId, NpcRole, Quest, QuestId, QuestObjective,
    QuestRewards, WagonCrossing, ZoneContent, ZoneSimulation,
};

/// Each cart's road runs north along its own X, 20 m apart.
const SPACING: i32 = 2_000;
/// Where every cart sets out and where its road ends, far beyond the measurement.
const START_Z: i32 = -8_000;
const BANK_Z: i32 = 16_000;
const RAIDERS: usize = 3;
/// Ticks after the starters walked off: every raider stands and runs for its cart.
pub const WARM_UP_TICKS: usize = 4;
/// Measured ticks; each metric is the largest of them.
pub const MEASURED_TICKS: usize = 16;

/// The largest per-tick work of the measured ticks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrossingStepRun {
    pub crossings_visited: usize,
    pub raiders_visited: usize,
    /// Crossings still under way after the last measured tick.
    pub rolling: usize,
}

fn road(index: usize) -> Result<i32, Box<dyn Error>> {
    Ok(i32::try_from(index)? * SPACING - 4 * SPACING)
}

fn carter(index: usize) -> Result<NpcId, Box<dyn Error>> {
    Ok(NpcId::new(1_000 + u32::try_from(index)?))
}

fn quest(index: usize) -> Result<QuestId, Box<dyn Error>> {
    Ok(QuestId::new(1 + u32::try_from(index)?))
}

fn raider(index: usize, place: usize) -> Result<CreatureId, Box<dyn Error>> {
    Ok(CreatureId::new(u32::try_from(index * RAIDERS + place)? + 1))
}

fn content(crossings: usize) -> Result<Arc<ZoneContent>, Box<dyn Error>> {
    let (definition, areas) = work_ground::roads("Work Ford")?;
    let mut spawns = Vec::new();
    let mut npcs = Vec::new();
    let mut quests = Vec::new();
    let mut carts = Vec::new();
    for index in 0..crossings {
        let x = road(index)?;
        let mut raiders = Vec::new();
        for place in 0..RAIDERS {
            let id = raider(index, place)?;
            // Beside the road, a few metres ahead of the cart.
            spawns.push(CreatureSpawn {
                id,
                template: work_ground::TEMPLATE,
                position: [x + 600, START_Z + 400 * i32::try_from(place)?],
                facing: 49_152,
                wander_radius: 0,
                levels: None,
            });
            raiders.push(CrossingRaider {
                creature: id,
                after_ticks: 0,
            });
        }
        npcs.push(Npc {
            id: carter(index)?,
            name: "Work Carter".into(),
            role: NpcRole::QuestGiver,
            level: 1,
            position: [x, START_Z],
            facing: 32_768,
        });
        quests.push(Quest {
            id: quest(index)?,
            name: "Work Crossing".into(),
            text: "See it over.".into(),
            giver: carter(index)?,
            ender: carter(index)?,
            prerequisite: None,
            objectives: vec![QuestObjective::Crossing {
                npc: carter(index)?,
            }],
            rewards: QuestRewards::default(),
            supplies: Vec::new(),
            requires: Vec::new(),
            decision: Vec::new(),
        });
        carts.push(WagonCrossing {
            npc: carter(index)?,
            route: vec![[x, START_Z], [x, 0], [x, BANK_Z]],
            health: 100_000,
            raiders,
            radius: 500,
        });
    }
    let content = ZoneContent::new(
        definition,
        areas,
        vec![work_ground::bandit()],
        spawns,
        npcs,
        [0, -30_000],
    )?
    .with_quests(quests)?
    .with_crossings(carts)?;
    Ok(Arc::new(content))
}

/// The zone of the workload: every cart started and rolling with its raiders standing, its
/// starter far off, warmed up.
pub fn warm_zone(crossings: usize, idle: usize) -> Result<ZoneSimulation, Box<dyn Error>> {
    let beside = |index| Ok([road(index)? - 100, START_Z - 100]);
    let content = content(crossings)?;
    work_ground::started_runs(
        content,
        [crossings, idle],
        carter,
        quest,
        beside,
        WARM_UP_TICKS,
    )
}

/// Measures [`MEASURED_TICKS`] warm ticks of the workload.
pub fn measure(crossings: usize, idle: usize) -> Result<CrossingStepRun, Box<dyn Error>> {
    let mut zone = warm_zone(crossings, idle)?;
    let mut run = CrossingStepRun::default();
    for _ in 0..MEASURED_TICKS {
        zone.advance_tick()?;
        let work = zone.tick_work();
        run.crossings_visited = run.crossings_visited.max(work.crossings_visited);
        run.raiders_visited = run.raiders_visited.max(work.crossing_raiders_visited);
    }
    run.rolling = (0..crossings)
        .map(carter)
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|npc| {
            zone.crossing_run(*npc)
                .is_some_and(|run| run.rests_until == 0)
        })
        .count();
    Ok(run)
}

/// One `crossing-step` sample in the work-evidence shape.
pub fn sample(crossings: usize, idle: usize) -> Result<String, Box<dyn Error>> {
    let run = measure(crossings, idle)?;
    Ok(format!(
        "{{\"dimensions\":{{\"crossings\":{crossings},\"idle\":{idle}}},\"metrics\":{{\"crossings_visited\":{},\"crossing_raiders_visited\":{}}}}}",
        run.crossings_visited, run.raiders_visited
    ))
}

/// The contract's scale points: (crossings, idle).
pub const SCALE_POINTS: [(usize, usize); 5] = [(1, 16), (2, 16), (4, 16), (4, 64), (4, 160)];
