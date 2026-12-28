//! The `grounded-reads` workload (#1148, #1869, `.performance/contract.json`): `units` bodies
//! standing still on a flat floor away from one platform, and [`BESIDE`] more standing on the
//! floor right beside it. After they settle, each of `ticks` steady ticks steps the world and
//! reads every unit's grounded once; then one tick raises the platform (a rising platform moves
//! after the units, so the static geometry changes after their moves) and reads them again; then
//! one more steady tick. Shared by `sim-foundation`'s `grounded_work` test and
//! `foundation_work` example. Counters only; nothing is timed.
#![allow(dead_code)]

use sim_foundation::physics::{
    BodyId, GroundedWork, PhysicsError, RigidBody, SUBUNITS_PER_UNIT, Vec3i, World,
};

const FLOOR: BodyId = BodyId(1);
const PLATFORM: BodyId = BodyId(2);
const BODY: Vec3i = Vec3i::new(30, 90, 30);
/// The platform's centre and half extents: ten metres from the nearest unit of the grid.
const PLATFORM_CENTRE: Vec3i = Vec3i::new(-1_000, 10, -1_000);
const PLATFORM_HALF: Vec3i = Vec3i::new(100, 10, 100);
/// Units standing on the floor half a metre from the platform's sides: within its reach.
pub const BESIDE: usize = 4;
/// Ticks before measuring: every unit has landed and made a move.
pub const SETTLE_TICKS: usize = 30;

/// The measured reads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GroundedRun {
    /// Support casts in the steady tick that cast most, the one after the change included.
    pub steady_tick_casts: u64,
    /// Support casts in the tick whose platform rose.
    pub geometry_change_casts: u64,
    /// Casts that asked whether a unit stands on the platform in the tick it rose
    /// (`StepStats::platform_casts`).
    pub platform_support_casts: usize,
    /// The same casts over every steady tick: the platform rests, so none.
    pub steady_platform_casts: usize,
    /// Reads answered from the cache over every measured tick.
    pub cached_reads: u64,
    /// Units still grounded after the last measured tick.
    pub grounded: usize,
}

fn unit(index: usize) -> BodyId {
    BodyId(10 + index as u64)
}

/// `units` units resting on the floor in a grid 200 units apart, the platform away from them,
/// and [`BESIDE`] more units on the floor round the platform (the last unit indexes).
pub fn settled_world(units: usize) -> Result<World, PhysicsError> {
    let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT, 0));
    world.add_body(RigidBody::floor(FLOOR, 0))?;
    world.add_body(RigidBody::platform(
        PLATFORM,
        PLATFORM_CENTRE,
        PLATFORM_HALF,
    ))?;
    for index in 0..units {
        let column = i32::try_from(index % 16).expect("small grid");
        let row = i32::try_from(index / 16).expect("small grid");
        world.add_body(RigidBody::dynamic(
            unit(index),
            Vec3i::new(200 * column, 100, 200 * row),
            Vec3i::ZERO,
            BODY,
        ))?;
    }
    // Half a metre of floor between each one's capsule and the platform's side.
    let aside = PLATFORM_HALF.x + BODY.x + 50;
    for (index, (dx, dz)) in [(aside, 0), (-aside, 0), (0, aside), (0, -aside)]
        .into_iter()
        .enumerate()
    {
        world.add_body(RigidBody::dynamic(
            unit(units + index),
            Vec3i::new(PLATFORM_CENTRE.x + dx, 100, PLATFORM_CENTRE.z + dz),
            Vec3i::ZERO,
            BODY,
        ))?;
    }
    for _ in 0..SETTLE_TICKS {
        world.step()?;
    }
    Ok(world)
}

/// Steps once and reads every unit's grounded once: the tick's support casts, and the step's
/// platform support casts.
fn read_tick(world: &mut World, units: usize) -> Result<(GroundedWork, usize), PhysicsError> {
    let stats = world.step()?;
    world.take_query_failure()?;
    let before = world.grounded_work();
    for index in 0..units + BESIDE {
        let _ = world.grounded(unit(index));
    }
    world.take_query_failure()?;
    let after = world.grounded_work();
    Ok((
        GroundedWork {
            cached: after.cached - before.cached,
            casts: after.casts - before.casts,
        },
        stats.platform_casts,
    ))
}

pub fn measure(units: usize, ticks: usize) -> Result<GroundedRun, PhysicsError> {
    let mut world = settled_world(units)?;
    let mut run = GroundedRun::default();
    let record_steady = |run: &mut GroundedRun, (work, platform): (GroundedWork, usize)| {
        run.steady_tick_casts = run.steady_tick_casts.max(work.casts);
        run.steady_platform_casts += platform;
        run.cached_reads += work.cached;
    };
    for _ in 0..ticks {
        let work = read_tick(&mut world, units)?;
        record_steady(&mut run, work);
    }
    let platform = world.body(PLATFORM).expect("the platform").position();
    world.move_platform(
        PLATFORM,
        Vec3i::new(platform.x, platform.y + 20, platform.z),
    )?;
    let (change, platform_casts) = read_tick(&mut world, units)?;
    run.geometry_change_casts = change.casts;
    run.platform_support_casts = platform_casts;
    run.cached_reads += change.cached;
    let work = read_tick(&mut world, units)?;
    record_steady(&mut run, work);
    run.grounded = (0..units + BESIDE)
        .filter(|&index| world.grounded(unit(index)))
        .count();
    Ok(run)
}

/// One `coding-tooling/work-evidence/v1` sample.
pub fn sample(units: usize, ticks: usize) -> Result<String, PhysicsError> {
    let run = measure(units, ticks)?;
    Ok(format!(
        "{{\"dimensions\":{{\"units\":{units},\"ticks\":{ticks}}},\"metrics\":{{\"steady_tick_casts\":{},\"geometry_change_casts\":{},\"platform_support_casts\":{}}}}}",
        run.steady_tick_casts, run.geometry_change_casts, run.platform_support_casts
    ))
}

/// The contract's scale points: (units, ticks).
pub const SCALE_POINTS: [(usize, usize); 5] = [(8, 16), (32, 16), (128, 16), (128, 4), (128, 64)];
