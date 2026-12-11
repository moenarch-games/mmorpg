//! Deterministic work samples of the `blocked-walk` operation (#1873) in
//! `.performance/contract.json`, printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//!
//! `walkers` units stand on a floor and run into a wall with the step-up on, as the zone
//! drives a held run: the velocity is set again every tick. Once they are pressed against the
//! wall, each steady tick's exact shape tests are counted with physics-engine's work counters.
//! Counters only; nothing is timed.
use physics_engine::work::{Counter, get, reset};
use sim_foundation::physics::{
    BodyId, PhysicsError, RigidBody, SUBUNITS_PER_UNIT, StepUp, Vec3i, World,
};

const BODY: Vec3i = Vec3i::new(30, 90, 30);
const STEP_UP: StepUp = StepUp {
    max_height: 30,
    min_width: 10,
};
/// Ticks before measuring: every walker has reached the wall and been blocked there.
const SETTLE_TICKS: usize = 90;
/// Steady ticks measured.
const STEADY_TICKS: usize = 8;
/// The contract's scale points: walkers.
const SCALE_POINTS: [usize; 3] = [16, 64, 256];

fn unit(index: usize) -> BodyId {
    BodyId(10 + index as u64)
}

/// One tick of every walker running east, keeping physics' vertical velocity.
fn run_tick(world: &mut World, walkers: usize) -> Result<(), PhysicsError> {
    for index in 0..walkers {
        let fall = world.body(unit(index)).map_or(0, |body| body.velocity().y);
        world.set_velocity(unit(index), Vec3i::new(10 * SUBUNITS_PER_UNIT, fall, 0))?;
    }
    world.step()?;
    Ok(())
}

fn sample(walkers: usize) -> Result<String, PhysicsError> {
    let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT, 0));
    world.add_body(RigidBody::floor(BodyId(1), 0))?;
    // Walkers stand two metres apart in a row along Z, a wall four metres high to their east.
    let row = i32::try_from(walkers).expect("a small crowd") * 100;
    world.add_body(RigidBody::fixed(
        BodyId(2),
        Vec3i::new(400, 200, row),
        Vec3i::new(100, 200, row + 200),
    ))?;
    for index in 0..walkers {
        let z = i32::try_from(index).expect("a small crowd") * 200;
        world.add_body(RigidBody::dynamic(
            unit(index),
            Vec3i::new(0, 90, z),
            Vec3i::ZERO,
            BODY,
        ))?;
    }
    world.set_step_up(Some(STEP_UP))?;
    for _ in 0..SETTLE_TICKS {
        run_tick(&mut world, walkers)?;
    }
    let before: Vec<_> = (0..walkers)
        .map(|index| world.body(unit(index)).map(|body| body.exact_position()))
        .collect();
    let (mut exact_tests, mut casts) = (0, 0);
    for _ in 0..STEADY_TICKS {
        reset();
        run_tick(&mut world, walkers)?;
        exact_tests = exact_tests.max(get(Counter::ExactTests));
        casts = casts.max(get(Counter::CharacterCasts));
    }
    let after: Vec<_> = (0..walkers)
        .map(|index| world.body(unit(index)).map(|body| body.exact_position()))
        .collect();
    assert_eq!(before, after, "the walkers stay pressed against the wall");
    assert!(
        before.iter().flatten().all(|at| at[0] > 250.0),
        "the walkers reached the wall"
    );
    Ok(format!(
        "{{\"dimensions\":{{\"walkers\":{walkers}}},\"metrics\":{{\"steady_tick_exact_tests\":{exact_tests},\"steady_tick_character_casts\":{casts}}}}}"
    ))
}

fn main() -> Result<(), PhysicsError> {
    let samples = SCALE_POINTS
        .iter()
        .map(|&walkers| sample(walkers))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"blocked-walk\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
