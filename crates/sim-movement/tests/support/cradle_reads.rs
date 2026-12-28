//! The `cradle-reads` workload (#1526, `.performance/contract.json`): `units` bodies of each of
//! three kinds, standing on the floor, falling through open air and resting in a steep V of two
//! 60° ramps. After the V's bodies settle, each of `ticks` ticks steps the world and reads every
//! body as a zone's movement pass does: a grounded or rising body is never asked, any other is
//! asked whether it is cradled. Shared by `sim-movement`'s `cradle_work` test and `movement_work`
//! example. Counters only; nothing is timed.
#![allow(dead_code)]

use sim_foundation::RampRise;
use sim_foundation::entity::PLAYER_BODY_BASE;
use sim_foundation::physics::{BodyId, PhysicsError, RigidBody, SUBUNITS_PER_UNIT, Vec3i, World};
use sim_movement::cradle::{CradleWork, cradled_counted};

const BODY: Vec3i = Vec3i::new(30, 90, 30);
/// Ticks before measuring: every V's body has fallen in and come to rest.
pub const SETTLE_TICKS: usize = 120;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CradleRun {
    /// Casts in the tick that cast most.
    pub tick_casts: u64,
    /// Cradle reads in the tick that read most.
    pub tick_reads: u64,
    /// Bodies cradled after the last measured tick.
    pub cradled: usize,
}

fn body(kind: u64, index: usize) -> BodyId {
    BodyId(PLAYER_BODY_BASE + kind * 10_000 + index as u64)
}

fn x(index: usize) -> i32 {
    1_000 * i32::try_from(index).expect("small workload")
}

pub fn measure(units: usize, ticks: usize) -> Result<CradleRun, PhysicsError> {
    let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT / 4, 0));
    world.add_body(RigidBody::floor(BodyId(1), 0))?;
    let mut ramp = 10;
    for index in 0..units {
        for (z, rises) in [(-25, RampRise::NegZ), (25, RampRise::PosZ)] {
            ramp += 1;
            world.add_body(RigidBody::ramp(
                BodyId(ramp),
                Vec3i::new(x(index), 44, z),
                Vec3i::new(300, 44, 25),
                rises,
            ))?;
        }
        world.add_body(RigidBody::dynamic(
            body(0, index),
            Vec3i::new(x(index), 250, 0),
            Vec3i::ZERO,
            BODY,
        ))?;
        world.add_body(RigidBody::dynamic(
            body(1, index),
            Vec3i::new(x(index), 100, 2_000),
            Vec3i::ZERO,
            BODY,
        ))?;
    }
    for _ in 0..SETTLE_TICKS {
        world.step()?;
    }
    for index in 0..units {
        world.add_body(RigidBody::dynamic(
            body(2, index),
            Vec3i::new(x(index), 1_000_000, 4_000),
            Vec3i::ZERO,
            BODY,
        ))?;
    }
    let mut run = CradleRun::default();
    for _ in 0..ticks {
        world.step()?;
        let mut work = CradleWork::default();
        for kind in 0..3 {
            for index in 0..units {
                let id = body(kind, index);
                let rising = world.body(id).is_some_and(|body| body.velocity().y > 0);
                if !world.grounded(id) && !rising {
                    let _ = cradled_counted(&world, id, &mut work);
                }
            }
        }
        run.tick_casts = run.tick_casts.max(work.casts);
        run.tick_reads = run.tick_reads.max(work.reads);
    }
    run.cradled = (0..units)
        .filter(|&index| sim_movement::cradle::cradled(&world, body(0, index)))
        .count();
    Ok(run)
}

/// One `coding-tooling/work-evidence/v1` sample.
pub fn sample(units: usize, ticks: usize) -> Result<String, PhysicsError> {
    let run = measure(units, ticks)?;
    Ok(format!(
        "{{\"dimensions\":{{\"units\":{units},\"ticks\":{ticks}}},\"metrics\":{{\"tick_casts\":{},\"tick_reads\":{}}}}}",
        run.tick_casts, run.tick_reads
    ))
}

/// The contract's scale points: (units, ticks).
pub const SCALE_POINTS: [(usize, usize); 4] = [(4, 8), (16, 8), (64, 8), (64, 32)];
