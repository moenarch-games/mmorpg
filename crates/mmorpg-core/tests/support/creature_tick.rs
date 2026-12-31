//! The `creature-tick` workload (#1086, `.performance/contract.json`): one player on wide flat
//! ground, `active` aggressive wolves fighting it and `idle` wolves asleep far beyond its wake
//! radius. After a warm-up, each measured tick counts the creature systems' visits, the looks at
//! a wolf's chase (#1882), the interest
//! query results that outgrew their buffers and, through a counting allocator, every heap
//! allocation of `advance_tick`. Shared by `mmorpg-core`'s `creature_tick_work` test and example.
//! Counters only; nothing is timed.
#![allow(dead_code)]

use std::{error::Error, sync::Arc};

#[path = "counting_alloc.rs"]
mod counting_alloc;

use crate::work_ground::{self, spawn};
use counting_alloc::allocations;

use mmorpg_core::{ZoneContent, ZoneId, ZoneSimulation};

/// Ticks before measuring: every wolf has rested or engaged, and buffers are warm.
pub const WARM_UP_TICKS: usize = 40;
/// Measured ticks; each metric is the largest of them.
pub const MEASURED_TICKS: usize = 16;

/// The largest per-tick work of the measured ticks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CreatureTickRun {
    pub creatures_visited: usize,
    /// Looks at an engaged wolf's chase (#1882) over one [`mmorpg_core::PURSUIT_CHECK_TICKS`].
    pub pursuit_checks: usize,
    pub interest_query_allocations: usize,
    pub warm_tick_allocations: usize,
    /// Creatures the decision step visits after the last measured tick.
    pub awake: usize,
}

fn content(idle: usize, active: usize) -> Result<Arc<ZoneContent>, Box<dyn Error>> {
    let mut spawns = Vec::new();
    // Fighters within aggro range of the player at the origin.
    for index in 0..active {
        let offset = i32::try_from(index)? * 150;
        spawns.push(spawn(spawns.len(), [offset - 600, -600], 0)?);
    }
    // Sleepers far east, beyond every cell the player's wake radius reaches.
    for index in 0..idle {
        let value = i32::try_from(index)?;
        let at = [15_000 + (value % 16) * 1_500, (value / 16) * 1_500 - 30_000];
        spawns.push(spawn(spawns.len(), at, 0)?);
    }
    work_ground::creatures(
        work_ground::definition([0, 0], 8)?,
        work_ground::wolf(),
        spawns,
    )
}

/// The zone of the workload, warmed up.
pub fn warm_zone(idle: usize, active: usize) -> Result<ZoneSimulation, Box<dyn Error>> {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content(idle, active)?)?;
    zone.add_player(1)?;
    for _ in 0..WARM_UP_TICKS {
        zone.advance_tick()?;
    }
    Ok(zone)
}

/// Measures [`MEASURED_TICKS`] warm ticks of the workload.
pub fn measure(idle: usize, active: usize) -> Result<CreatureTickRun, Box<dyn Error>> {
    let mut zone = warm_zone(idle, active)?;
    let mut run = CreatureTickRun::default();
    for tick in 0..MEASURED_TICKS {
        let before = allocations();
        zone.advance_tick()?;
        let allocated = allocations() - before;
        let work = zone.tick_work();
        run.creatures_visited = run.creatures_visited.max(work.creatures_visited);
        if tick < usize::from(mmorpg_core::PURSUIT_CHECK_TICKS) {
            run.pursuit_checks += work.pursuit_checks;
        }
        run.interest_query_allocations = run
            .interest_query_allocations
            .max(work.interest_query_allocations);
        run.warm_tick_allocations = run.warm_tick_allocations.max(allocated);
    }
    run.awake = zone.awake_creatures();
    Ok(run)
}

/// One `creature-tick` sample in the work-evidence shape.
pub fn sample(idle: usize, active: usize) -> Result<String, Box<dyn Error>> {
    let run = measure(idle, active)?;
    Ok(format!(
        "{{\"dimensions\":{{\"idle\":{idle},\"active\":{active}}},\"metrics\":{{\"creatures_visited\":{},\"pursuit_checks\":{},\"interest_query_allocations\":{},\"warm_tick_allocations\":{}}}}}",
        run.creatures_visited,
        run.pursuit_checks,
        run.interest_query_allocations,
        run.warm_tick_allocations
    ))
}

/// The contract's scale points: (idle, active).
pub const SCALE_POINTS: [(usize, usize); 5] = [(64, 4), (128, 4), (256, 4), (256, 8), (256, 16)];
