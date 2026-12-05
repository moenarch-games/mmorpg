//! Stuck-sample sweep (#1526, opt-in): no drop near the vale basin's climbs leaves a body
//! hanging where no input frees it.
//!
//! One body falls from 16 m onto every half-metre point within 4 m of the six climbs' lanes
//! (`greyhaven_vale::basin`) and settles for 150 ticks. A body still airborne then tries a
//! jump and a walk in each of four directions, 60 ticks each from the settled state; it is
//! stuck if it stays airborne after every try. Batches hold bodies 4 m apart, and each
//! batch-stuck point is re-checked alone, so a body caught on a neighbour is not counted.
//! The run is deterministic (threads only share out the batches) and bounded (23k points,
//! about two minutes in release on three threads). Run it after a traversal or collision change:
//!
//! ```sh
//! cargo test --release -p mmorpg-core --test world stuck_sweep:: -- --ignored --nocapture
//! ```
//!
//! `MMORPG_SWEEP_THREADS` sets the threads (default 3); `MMORPG_SWEEP_OUT=FILE` also writes the
//! counts and stuck points there.
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::support::arena;
use mmorpg_core::{ZoneCommand, ZoneContent, ZoneId, ZoneSimulation, greyhaven_vale};

/// Drop height (units).
const DROP_Y: f32 = 1_600.0;
/// Ticks a dropped body settles before it counts as stuck.
const SETTLE: usize = 150;
/// Ticks each try runs.
const TRY: usize = 60;
/// Sample spacing and the reach around each lane (units).
const STEP: i32 = 50;
const REACH: i32 = 400;
/// Bodies per batch.
const BATCH: usize = 500;

/// Every sample point, ascending.
fn points() -> Vec<[i32; 2]> {
    use greyhaven_vale::basin::{CLIMB, HOLLOW, LAKESHORE, SOUTH, STEPS, WOLFRUN};
    let mut set = BTreeSet::new();
    let lanes = CLIMB
        .iter()
        .chain(&STEPS)
        .chain(&LAKESHORE)
        .chain(&WOLFRUN)
        .chain(&HOLLOW)
        .chain(&SOUTH);
    for lane in lanes {
        let (x0, x1) = (lane.min[0] - REACH, lane.max[0] + REACH);
        let (z0, z1) = (lane.min[1] - REACH, lane.max[1] + REACH);
        for x in (x0.div_euclid(STEP) * STEP..=x1).step_by(STEP as usize) {
            for z in (z0.div_euclid(STEP) * STEP..=z1).step_by(STEP as usize) {
                set.insert([x, z]);
            }
        }
    }
    set.into_iter().collect()
}

fn tries() -> [ZoneCommand; 5] {
    [
        ZoneCommand::Jump,
        arena::walk(0),
        arena::walk(16_384),
        arena::walk(32_768),
        arena::walk(49_152),
    ]
}

/// A zone with one player per point (IDs from 1), each dropped from `DROP_Y`.
fn zone(content: &Arc<ZoneContent>, at: &[[i32; 2]]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(content)).unwrap();
    for id in 1..=at.len() as u32 {
        zone.add_player(id).unwrap();
    }
    let mut state = zone.snapshot().unwrap();
    for player in &mut state.players {
        let [x, z] = at[(player.player_id - 1) as usize];
        player.position = [x as f32, DROP_Y, z as f32];
    }
    ZoneSimulation::from_snapshot(state, Arc::clone(content)).unwrap()
}

fn airborne(zone: &ZoneSimulation) -> Vec<bool> {
    let mut players = zone.snapshot().unwrap().players;
    players.sort_by_key(|player| player.player_id);
    players
        .iter()
        .map(|player| player.combat.landing.airborne)
        .collect()
}

/// The indices of `at` still airborne after settling and after every try.
fn stuck(content: &Arc<ZoneContent>, at: &[[i32; 2]]) -> Vec<usize> {
    let mut settling = zone(content, at);
    for _ in 0..SETTLE {
        settling.advance_tick().unwrap();
    }
    let mut stuck = airborne(&settling);
    if !stuck.contains(&true) {
        return Vec::new();
    }
    let settled = settling.snapshot().unwrap();
    for command in tries() {
        let mut trying =
            ZoneSimulation::from_snapshot(settled.clone(), Arc::clone(content)).unwrap();
        for (index, _) in stuck.iter().enumerate().filter(|(_, stuck)| **stuck) {
            trying.apply_command(index as u32 + 1, 1, command).unwrap();
        }
        for _ in 0..TRY {
            trying.advance_tick().unwrap();
        }
        for (stuck, airborne) in stuck.iter_mut().zip(airborne(&trying)) {
            *stuck &= airborne;
        }
    }
    (0..stuck.len()).filter(|index| stuck[*index]).collect()
}

#[test]
#[ignore = "opt-in sweep (#1526): about two minutes in release"]
fn no_drop_near_the_basin_climbs_leaves_a_body_stuck() {
    let content = greyhaven_vale::content();
    let all = points();
    // Bodies 4 m apart share a batch: 64 phases of an 8 × 8 grid of samples.
    let mut phases = vec![Vec::new(); 64];
    for point in &all {
        let (i, j) = (
            (point[0] / STEP).rem_euclid(8),
            (point[1] / STEP).rem_euclid(8),
        );
        phases[(i * 8 + j) as usize].push(*point);
    }
    let batches: Vec<Vec<[i32; 2]>> = phases
        .iter()
        .flat_map(|phase| phase.chunks(BATCH).map(<[_]>::to_vec))
        .collect();
    let threads = std::env::var("MMORPG_SWEEP_THREADS")
        .ok()
        .and_then(|threads| threads.parse().ok())
        .unwrap_or(3_usize);
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(batch) = batches.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let hits = stuck(&content, batch).into_iter().map(|index| batch[index]);
                    found.lock().unwrap().extend(hits);
                }
            });
        }
    });
    let mut batch_stuck = found.into_inner().unwrap();
    batch_stuck.sort_unstable();
    let alone: Vec<[i32; 2]> = batch_stuck
        .iter()
        .copied()
        .filter(|point| !stuck(&content, &[*point]).is_empty())
        .collect();
    let mut report = format!(
        "samples {} batch_stuck {} stuck {}\n",
        all.len(),
        batch_stuck.len(),
        alone.len()
    );
    for [x, z] in &alone {
        report.push_str(&format!("{x} {z}\n"));
    }
    print!("{report}");
    if let Ok(out) = std::env::var("MMORPG_SWEEP_OUT") {
        std::fs::write(out, &report).unwrap();
    }
    assert!(alone.is_empty(), "stuck drops (x z):\n{report}");
}
