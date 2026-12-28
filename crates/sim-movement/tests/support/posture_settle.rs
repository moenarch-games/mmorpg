//! The `posture-settle` workload (#1605, `.performance/contract.json`): `units` bodies of each of
//! three kinds, standing in the open, rolling (low) in the open and held low under a slab after
//! a roll. Each of `ticks` ticks settles every body's posture as a zone's movement pass does,
//! then steps the world: a body that keeps its height casts nothing, one held low casts once to
//! see whether it may grow. Shared by `sim-movement`'s `posture_work` test and `movement_work`
//! example. Counters only; nothing is timed.
#![allow(dead_code)]

use sim_foundation::entity::PLAYER_BODY_BASE;
use sim_foundation::physics::{BodyId, PhysicsError, RigidBody, SUBUNITS_PER_UNIT, Vec3i, World};
use sim_movement::posture::{Posture, settle};

const BODY: Vec3i = Vec3i::new(30, 90, 30);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PostureRun {
    /// Clearance casts in the tick that cast most.
    pub tick_casts: u64,
    /// Bodies still held low after the last measured tick.
    pub held: usize,
}

fn body(kind: u64, index: usize) -> BodyId {
    BodyId(PLAYER_BODY_BASE + kind * 10_000 + index as u64)
}

fn x(index: usize) -> i32 {
    1_000 * i32::try_from(index).expect("small workload")
}

pub fn measure(units: usize, ticks: usize) -> Result<PostureRun, PhysicsError> {
    let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT / 4, 0));
    world.add_body(RigidBody::floor(BodyId(1), 0))?;
    for index in 0..units {
        // A slab 1.5 m up over the held bodies: room for a roll, not for a stand.
        world.add_body(RigidBody::fixed(
            BodyId(10 + index as u64),
            Vec3i::new(x(index), 200, 4_000),
            Vec3i::new(200, 50, 200),
        ))?;
        for (kind, z) in [(0, 0), (1, 2_000), (2, 4_000)] {
            world.add_body(RigidBody::dynamic(
                body(kind, index),
                Vec3i::new(x(index), 90, z),
                Vec3i::ZERO,
                BODY,
            ))?;
        }
        // The held bodies rolled in under the slab.
        settle(&mut world, body(2, index), Posture::Low)?;
    }
    let mut run = PostureRun::default();
    for _ in 0..ticks {
        let mut casts = 0;
        for index in 0..units {
            for (kind, posture) in [
                (0, Posture::Upright),
                (1, Posture::Low),
                (2, Posture::Upright),
            ] {
                casts += u64::from(settle(&mut world, body(kind, index), posture)?.casts);
            }
        }
        world.step()?;
        run.tick_casts = run.tick_casts.max(casts);
    }
    run.held = (0..units)
        .filter(|&index| {
            world
                .body(body(2, index))
                .is_some_and(|body| body.trim().top > 0)
        })
        .count();
    Ok(run)
}

/// One `coding-tooling/work-evidence/v1` sample.
pub fn sample(units: usize, ticks: usize) -> Result<String, PhysicsError> {
    let run = measure(units, ticks)?;
    Ok(format!(
        "{{\"dimensions\":{{\"units\":{units},\"ticks\":{ticks}}},\"metrics\":{{\"tick_casts\":{}}}}}",
        run.tick_casts
    ))
}

/// The contract's scale points: (units, ticks).
pub const SCALE_POINTS: [(usize, usize); 4] = [(4, 8), (16, 8), (64, 8), (64, 32)];
