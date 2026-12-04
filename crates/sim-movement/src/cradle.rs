//! Cradled support (#1526): a body wedged between static faces it cannot stand on.
//!
//! Physics grounds a body only on a walkable face (45° or flatter) under it. In a crease of
//! steeper faces (a notch between rock and a terrain step, a cliff's foot on a steep bank, a V
//! between two rocks, a capsule caught on the edge between two of them) the body can neither
//! stand nor fall: each face blocks its slide down the other. Without help it hangs there
//! airborne for good, unable to jump. Such a body is held by the faces together, and a game
//! treats it as standing (it may jump, and its fall ends):
//!
//! - its way straight down is blocked by an upward face, and its slide down that face by
//!   another face turned against the slide;
//! - and either the two faces' summed normal is walkable (a V or trough no steeper than a
//!   slope one may stand on), or the crease between them is blocked too, so it cannot slide
//!   along it either.
//!
//! A body on one steep face alone, or in a crease it can slide down, still slides as physics
//! moves it, so a steep gully is never a stair of jumps.
//!
//! The test is pose-only: at most three short capsule casts from where the body is, against
//! static geometry. A restored world answers as the unbroken run would, and nothing is stored.

use sim_foundation::entity::PLAYER_BODY_BASE;
use sim_foundation::physics::{BodyId, RayHit, Vec3i, World};

/// How far (units) the casts look. A body resting in a crease sits within the controller's
/// contact offset (a quarter unit) of the faces; one this far from them still moves.
pub const CRADLE_REACH_UNITS: f32 = 2.0;
/// The controller's contact offset (units): a moving body's capsule rests this far above its
/// game centre, as [`crate::climb`] probes it.
const CONTACT_OFFSET: f32 = 0.25;
/// The steepest support either physics backend stands on: cos 45°.
const WALKABLE_UP: f32 = core::f32::consts::FRAC_1_SQRT_2;

/// Casts made by cradle reads, for the `cradle-reads` work contract.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CradleWork {
    pub reads: u64,
    pub casts: u64,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    libm::sqrtf(dot(a, a))
}

/// The body's capsule as the controller holds it, cast against static content and terrain.
struct Caster<'a> {
    world: &'a World,
    body: BodyId,
    origin: [f32; 3],
    half_extents: Vec3i,
}

impl Caster<'_> {
    /// The normal of the static face met within [`CRADLE_REACH_UNITS`] along `direction`, if
    /// any: one the capsule starts touching or inside answers nothing.
    fn face(&self, direction: [f32; 3], work: &mut CradleWork) -> Option<[f32; 3]> {
        let size = length(direction);
        if size <= 1.0e-4 {
            return None;
        }
        work.casts += 1;
        let translation = direction.map(|axis| axis / size * CRADLE_REACH_UNITS);
        let own = self.body;
        let world = self.world;
        world
            .cast_shape(self.origin, self.half_extents, translation, |body| {
                body != own
                    && body.0 < PLAYER_BODY_BASE
                    && world.body(body).is_none_or(|body| !body.is_moving())
            })
            .filter(|hit: &RayHit| hit.fraction > 0.0)
            .map(|hit| hit.normal)
    }
}

/// Whether moving `body` rests wedged between static faces it cannot stand on (see the
/// module). Answers `false` for a missing, fixed or weightless body. Call it for a body the
/// world does not ground and that is not rising.
#[must_use]
pub fn cradled(world: &World, body: BodyId) -> bool {
    cradled_counted(world, body, &mut CradleWork::default())
}

/// [`cradled`], adding its casts to `work`.
#[must_use]
pub fn cradled_counted(world: &World, body: BodyId, work: &mut CradleWork) -> bool {
    work.reads += 1;
    let Some(rigid) = world
        .body(body)
        .filter(|rigid| rigid.is_moving() && !rigid.weightless())
    else {
        return false;
    };
    let [x, y, z] = rigid.exact_position();
    let caster = Caster {
        world,
        body,
        origin: [x, y + CONTACT_OFFSET, z],
        half_extents: rigid.half_extents(),
    };
    // Straight down onto an upward face.
    let Some(under) = caster
        .face([0.0, -1.0, 0.0], work)
        .filter(|normal| normal[1] > 0.0)
    else {
        return false;
    };
    // Down that face (gravity less its part into the face), against another face.
    let slide = [
        under[1] * under[0],
        under[1] * under[1] - 1.0,
        under[1] * under[2],
    ];
    let Some(other) = caster
        .face(slide, work)
        .filter(|normal| dot(*normal, slide) < 0.0)
    else {
        return false;
    };
    // A V or trough one could stand in holds the body …
    let sum = [
        under[0] + other[0],
        under[1] + other[1],
        under[2] + other[2],
    ];
    if sum[1] >= WALKABLE_UP * length(sum) {
        return true;
    }
    // … and so does a steeper crease it cannot slide down either.
    let crease = [
        under[1] * other[2] - under[2] * other[1],
        under[2] * other[0] - under[0] * other[2],
        under[0] * other[1] - under[1] * other[0],
    ];
    let down = if crease[1] > 0.0 {
        crease.map(|axis| -axis)
    } else {
        crease
    };
    down[1] < 0.0 && caster.face(down, work).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_foundation::RampRise;
    use sim_foundation::physics::{RigidBody, SUBUNITS_PER_UNIT, Vec3i};

    const BODY: BodyId = BodyId(PLAYER_BODY_BASE + 1);
    const HALF: Vec3i = Vec3i::new(30, 90, 30);

    /// A 4 m long ramp along X whose top rises `rise` units over `run` toward `rises` (±Z), its
    /// low edge on z = 0 at height 0.
    fn ramp(id: u64, run: i32, rise: i32, rises: RampRise) -> RigidBody {
        let z = if rises == RampRise::PosZ {
            run / 2
        } else {
            -run / 2
        };
        RigidBody::ramp(
            BodyId(id),
            Vec3i::new(0, rise / 2, z),
            Vec3i::new(200, rise / 2, run / 2),
            rises,
        )
    }

    fn world(bodies: Vec<RigidBody>) -> World {
        let mut world = World::new(Vec3i::new(0, -SUBUNITS_PER_UNIT / 4, 0));
        for body in bodies {
            world.add_body(body).unwrap();
        }
        world
    }

    fn drop_in(world: &mut World, at: [i32; 3], ticks: usize) {
        world
            .add_body(RigidBody::dynamic(
                BODY,
                Vec3i::new(at[0], at[1], at[2]),
                Vec3i::ZERO,
                HALF,
            ))
            .unwrap();
        for _ in 0..ticks {
            world.step().unwrap();
        }
    }

    /// Two 60° faces meeting in a level V: the body stops in it, ungrounded, and is cradled.
    #[test]
    fn a_body_in_a_steep_v_is_cradled() {
        let mut world = world(vec![
            ramp(1, 100, 173, RampRise::NegZ),
            ramp(2, 100, 173, RampRise::PosZ),
        ]);
        drop_in(&mut world, [0, 300, 0], 120);
        let resting = world.body(BODY).unwrap().exact_position();
        world.step().unwrap();
        assert_eq!(world.body(BODY).unwrap().exact_position(), resting);
        assert!(!world.grounded(BODY), "physics stands on no steep face");
        let mut work = CradleWork::default();
        assert!(cradled_counted(&world, BODY, &mut work), "at {resting:?}");
        assert_eq!(work, CradleWork { reads: 1, casts: 2 });
    }

    /// One steep face alone keeps the body sliding, and a body in free fall meets nothing:
    /// neither is cradled.
    #[test]
    fn one_steep_face_or_free_fall_cradles_nothing() {
        let mut world = world(vec![ramp(1, 400, 693, RampRise::NegZ)]);
        drop_in(&mut world, [0, 600, -200], 0);
        let mut sliding = 0;
        for _ in 0..40 {
            world.step().unwrap();
            assert!(!cradled(&world, BODY));
            sliding += usize::from(world.body(BODY).unwrap().exact_position()[2] > -200.0);
        }
        assert!(sliding > 0, "slid down the face");
        let mut world = world_without_bodies();
        drop_in(&mut world, [0, 500, 0], 1);
        let mut work = CradleWork::default();
        assert!(!cradled_counted(&world, BODY, &mut work));
        assert_eq!(work, CradleWork { reads: 1, casts: 1 });
    }

    fn world_without_bodies() -> World {
        world(Vec::new())
    }
}
