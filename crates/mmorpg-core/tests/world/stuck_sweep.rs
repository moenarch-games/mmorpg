//! Stuck-sample sweeps (opt-in): no drop leaves a body hanging where no input frees it.
//!
//! A body falls onto a sample point and settles for 150 ticks. A body still airborne (a
//! swimmer is not: it swims off) then tries a jump and a walk in each of four directions, 60
//! ticks each from the settled state; it is stuck if it stays airborne after every try. Each
//! batch-stuck point is re-checked alone, so a body caught on a neighbour is not counted. The
//! runs are deterministic (threads only share out the batches) and bounded. Two sweeps share
//! the drops:
//!
//! - **Climbs** (#1526): every half-metre point within 4 m of the vale basin's six climbs'
//!   lanes (`greyhaven_vale::basin`), dropped from 16 m; 23k points, about two minutes in
//!   release on three threads.
//! - **Areas** (#1580): a coarse grid over every named area of `content/greyhaven/areas.json`,
//!   5 m apart, each dropped from 2 m above the highest collider or ground over it, so no body
//!   starts inside a building or a rock; about 196k points, about five minutes in release on
//!   three threads.
//!
//! Run them after a traversal or collision change:
//!
//! ```sh
//! cargo test --release -p mmorpg-core --test world stuck_sweep::climbs -- --ignored --nocapture
//! cargo test --release -p mmorpg-core --test world stuck_sweep::areas -- --ignored --nocapture
//! ```
//!
//! `MMORPG_SWEEP_THREADS` sets the threads (default 3); `MMORPG_SWEEP_OUT=FILE` also writes the
//! counts and stuck points there. The areas sweep takes `MMORPG_SWEEP_STEP` (grid spacing in
//! units, default 500) and `MMORPG_SWEEP_AREA` (one area's name, default all).
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::support::arena;
use mmorpg_core::{WaterMode, ZoneCommand, ZoneContent, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;

/// Ticks a dropped body settles before it counts as stuck.
const SETTLE: usize = 150;
/// Ticks each try runs.
const TRY: usize = 60;
/// Bodies per batch.
const BATCH: usize = 500;

/// One drop: XZ and the height (units) the body's centre starts at.
type Drop = [i32; 3];

fn tries() -> [ZoneCommand; 5] {
    [
        ZoneCommand::Jump,
        arena::walk(0),
        arena::walk(16_384),
        arena::walk(32_768),
        arena::walk(49_152),
    ]
}

/// A zone with one player per drop (IDs from 1), each at its drop.
fn zone(content: &Arc<ZoneContent>, at: &[Drop]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(content)).unwrap();
    for id in 1..=at.len() as u32 {
        zone.add_player(id).unwrap();
    }
    let mut state = zone.snapshot().unwrap();
    for player in &mut state.players {
        let [x, y, z] = at[(player.player_id - 1) as usize];
        player.position = [x as f32, y as f32, z as f32];
    }
    ZoneSimulation::from_snapshot(state, Arc::clone(content)).unwrap()
}

/// Whether each body hangs airborne: off the ground and not swimming, since a swimmer reads as
/// airborne but swims off.
fn airborne(zone: &ZoneSimulation) -> Vec<bool> {
    let mut players = zone.snapshot().unwrap().players;
    players.sort_by_key(|player| player.player_id);
    let waters = zone.content().waters();
    players
        .iter()
        .map(|player| {
            let [x, y, z] = player.position;
            #[allow(clippy::cast_possible_truncation)]
            let feet = [
                x.round() as i32,
                (y - 90.0).round() as i32,
                z.round() as i32,
            ];
            player.combat.landing.airborne && !WaterMode::of_feet(waters, feet).swims()
        })
        .collect()
}

/// The indices of `at` still airborne after settling and after every try.
fn stuck(content: &Arc<ZoneContent>, at: &[Drop]) -> Vec<usize> {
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

/// Runs `batches` on the sweep's threads, re-checks each batch-stuck drop alone, and reports
/// and asserts none is left.
fn sweep(content: &Arc<ZoneContent>, batches: &[Vec<Drop>], label: &str) {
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
                    let hits = stuck(content, batch).into_iter().map(|index| batch[index]);
                    found.lock().unwrap().extend(hits);
                }
            });
        }
    });
    let mut batch_stuck = found.into_inner().unwrap();
    batch_stuck.sort_unstable();
    let alone: Vec<Drop> = batch_stuck
        .iter()
        .copied()
        .filter(|drop| !stuck(content, &[*drop]).is_empty())
        .collect();
    let samples: usize = batches.iter().map(Vec::len).sum();
    let mut report = format!(
        "{label}: samples {samples} batch_stuck {} stuck {}\n",
        batch_stuck.len(),
        alone.len()
    );
    for [x, y, z] in &alone {
        let area = greyhaven_vale::area_at(*x, *z).map_or("-", |area| area.name());
        report.push_str(&format!("{x} {z} (drop {y}, {area})\n"));
    }
    print!("{report}");
    if let Ok(out) = std::env::var("MMORPG_SWEEP_OUT") {
        std::fs::write(out, &report).unwrap();
    }
    assert!(alone.is_empty(), "stuck drops (x z):\n{report}");
}

/// Climbs sweep: from 16 m, every half-metre point within 4 m of the six climbs' lanes.
#[test]
#[ignore = "opt-in sweep (#1526): about two minutes in release"]
fn climbs() {
    use greyhaven_vale::basin::{CLIMB, HOLLOW, LAKESHORE, SOUTH, STEPS, WOLFRUN};
    const DROP_Y: i32 = 1_600;
    const STEP: i32 = 50;
    const REACH: i32 = 400;
    let content = greyhaven_vale::content();
    let mut all = BTreeSet::new();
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
                all.insert([x, z]);
            }
        }
    }
    // Bodies 4 m apart share a batch: 64 phases of an 8 × 8 grid of samples.
    let mut phases = vec![Vec::new(); 64];
    for [x, z] in all {
        let (i, j) = ((x / STEP).rem_euclid(8), (z / STEP).rem_euclid(8));
        phases[(i * 8 + j) as usize].push([x, DROP_Y, z]);
    }
    let batches: Vec<Vec<Drop>> = phases
        .iter()
        .flat_map(|phase| phase.chunks(BATCH).map(<[_]>::to_vec))
        .collect();
    sweep(&content, &batches, "climbs");
}

/// Areas sweep: a coarse grid over every named area, each point dropped from 2 m above the
/// highest collider or ground over it, so no body starts inside a building or a rock.
#[test]
#[ignore = "opt-in sweep (#1580): about five minutes in release"]
fn areas() {
    /// Height above the highest surface a body's feet start at.
    const CLEARANCE: i32 = 200;
    let content = greyhaven_vale::content();
    let step = std::env::var("MMORPG_SWEEP_STEP")
        .ok()
        .and_then(|step| step.parse().ok())
        .unwrap_or(500_i32);
    let only = std::env::var("MMORPG_SWEEP_AREA").ok();
    let definition = content.definition();
    let terrain = definition.terrain().expect("Greyhaven has terrain");
    // The ground slab under the whole zone stands below the terrain; skip it.
    let colliders: Vec<_> = definition
        .colliders()
        .iter()
        .filter(|collider| collider.half_extents[0] < 50_000 || collider.half_extents[2] < 50_000)
        .collect();
    let mut all = BTreeSet::new();
    for area in greyhaven_vale::areas().areas() {
        if only.as_deref().is_some_and(|only| only != area.name()) {
            continue;
        }
        let [x0, z0] = area.min_xz();
        let [x1, z1] = area.max_xz();
        for x in (x0.div_euclid(step) * step..=x1).step_by(step as usize) {
            for z in (z0.div_euclid(step) * step..=z1).step_by(step as usize) {
                if area.contains(x, z) {
                    all.insert([x, z]);
                }
            }
        }
    }
    let feet = |[x, z]: [i32; 2]| {
        colliders
            .iter()
            .filter(|c| {
                (x - c.position[0]).abs() <= c.half_extents[0] + 30
                    && (z - c.position[2]).abs() <= c.half_extents[2] + 30
            })
            .map(|c| c.position[1] + c.half_extents[1])
            .fold(terrain.height_at(x, z), i32::max)
    };
    let drops: Vec<Drop> = all
        .into_iter()
        .map(|[x, z]| [x, feet([x, z]) + CLEARANCE + 90, z])
        .collect();
    // Grid points stand at least `step` apart, so neighbours in a batch rarely meet.
    let batches: Vec<Vec<Drop>> = drops.chunks(BATCH).map(<[_]>::to_vec).collect();
    sweep(&content, &batches, "areas");
}
