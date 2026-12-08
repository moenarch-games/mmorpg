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
//!   another face turned against the slide: one the slide meets, or one the body already
//!   touches through its contact offset ahead of it (a face nearly parallel to the slide, which
//!   the slide would take far longer than its reach to meet: two near-parallel walls of a
//!   narrow slot);
//! - and either the two faces' summed normal is walkable (a V or trough no steeper than a
//!   slope one may stand on), or the crease between them is blocked too, so it cannot slide
//!   along it either.
//!
//! A body on one steep face alone, or in a crease it can slide down, still slides as physics
//! moves it, so a steep gully is never a stair of jumps.
//!
//! The test is pose-only: at most four short capsule casts from where the body is, against
//! static geometry. A restored world answers as the unbroken run would, and nothing is stored.

use sim_foundation::entity::PLAYER_BODY_BASE;
use sim_foundation::physics::{BodyId, RayHit, World};

/// How far (units) the casts look. A body resting in a crease sits within the controller's
/// contact offset (a quarter unit) of the faces; one this far from them still moves.
pub const CRADLE_REACH_UNITS: f32 = 2.0;
/// The controller's contact offset (units): how far a body resting against a face keeps from it.
const CONTACT_OFFSET: f32 = 0.25;
/// How far (units) the cast for a face the body already touches looks: the contact offset,
/// with as much again to spare.
const TOUCH_REACH_UNITS: f32 = 2.0 * CONTACT_OFFSET;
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

/// The body's capsule as the controller holds it, trimmed by its posture (#1605), cast against
/// static content and terrain. A body held low under an overhang rests in a crease on its
/// shorter capsule; its whole box would start inside the overhang and meet nothing (#1667).
struct Caster<'a> {
    world: &'a World,
    body: BodyId,
}

impl Caster<'_> {
    /// The normal of the static face met within `reach` units along `direction`, if any: one
    /// the capsule starts touching or inside answers nothing.
    fn face(&self, direction: [f32; 3], reach: f32, work: &mut CradleWork) -> Option<[f32; 3]> {
        let size = length(direction);
        if size <= 1.0e-4 {
            return None;
        }
        work.casts += 1;
        let translation = direction.map(|axis| axis / size * reach);
        let own = self.body;
        let world = self.world;
        world
            .cast_body(own, translation, 0.0, |body| {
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
    if !world
        .body(body)
        .is_some_and(|rigid| rigid.is_moving() && !rigid.weightless())
    {
        return false;
    }
    let caster = Caster { world, body };
    // Straight down onto an upward face.
    let Some(under) = caster
        .face([0.0, -1.0, 0.0], CRADLE_REACH_UNITS, work)
        .filter(|normal| normal[1] > 0.0)
    else {
        return false;
    };
    // Down that face (gravity less its part into the face), against another face: one the
    // slide meets, else one the body already touches ahead of it (the slide's way across).
    let slide = [
        under[1] * under[0],
        under[1] * under[1] - 1.0,
        under[1] * under[2],
    ];
    let against = |normal: &[f32; 3]| dot(*normal, slide) < 0.0;
    let Some(other) = caster
        .face(slide, CRADLE_REACH_UNITS, work)
        .filter(against)
        .or_else(|| {
            caster
                .face([slide[0], 0.0, slide[2]], TOUCH_REACH_UNITS, work)
                .filter(against)
        })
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
    down[1] < 0.0 && caster.face(down, CRADLE_REACH_UNITS, work).is_some()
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

    /// A body held low (#1605) rests in the V on its shorter capsule under a slab its whole box
    /// would reach into (#1667): the casts are of the capsule it has, so it is cradled.
    #[test]
    fn a_body_held_low_under_a_slab_is_cradled_on_its_capsule() {
        let mut world = world(vec![
            ramp(1, 100, 173, RampRise::NegZ),
            ramp(2, 100, 173, RampRise::PosZ),
        ]);
        drop_in(&mut world, [0, 300, 0], 0);
        let low = sim_foundation::physics::Trim {
            bottom: 0,
            top: 60,
            side: 0,
        };
        world.set_trim(BODY, low).unwrap();
        for _ in 0..120 {
            world.step().unwrap();
        }
        let resting = world.body(BODY).unwrap().exact_position();
        // The slab's underside 20 units below the box's top, 40 above the capsule's.
        #[allow(clippy::cast_possible_truncation)]
        let underside = resting[1] as i32 + 90 - 20;
        world
            .add_body(RigidBody::fixed(
                BodyId(3),
                Vec3i::new(0, underside + 50, 0),
                Vec3i::new(300, 50, 300),
            ))
            .unwrap();
        world.step().unwrap();
        assert_eq!(world.body(BODY).unwrap().exact_position(), resting);
        assert!(!world.grounded(BODY), "physics stands on no steep face");
        assert!(cradled(&world, BODY), "at {resting:?}");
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

    /// A 10 m wide face along Z through the given (x, y) points, its normal toward +X if
    /// `east`, else toward −X.
    fn face(id: u32, [low, high]: [[i32; 2]; 2], east: bool) -> RigidBody {
        let corner = |[x, y]: [i32; 2], z| [x, y, z];
        let mut triangles = vec![[0, 1, 2], [0, 2, 3]];
        if !east {
            triangles.iter_mut().for_each(|t| t.swap(1, 2));
        }
        RigidBody::static_mesh(&sim_foundation::StaticMesh {
            id,
            position: [0, 0, 0],
            vertices: vec![
                corner(low, -500),
                corner(high, -500),
                corner(high, 500),
                corner(low, 500),
            ],
            triangles,
        })
        .unwrap()
    }

    /// A narrow slot (#1526): an 82° face leaning back and an overhanging 84° one, nearly
    /// parallel and closing downward over a level crease. The body wedges between them,
    /// touching the overhang only through its contact offset, which the slide down the 82°
    /// face would take far longer than its reach to meet: the body is cradled all the same.
    #[test]
    fn a_body_wedged_in_a_slot_of_near_parallel_faces_is_cradled() {
        let mut world = world(vec![
            face(1, [[56, -400], [-84, 600]], true),
            face(2, [[118, -400], [11, 600]], false),
        ]);
        drop_in(&mut world, [0, 300, 0], 150);
        let resting = world.body(BODY).unwrap().exact_position();
        world.step().unwrap();
        assert_eq!(world.body(BODY).unwrap().exact_position(), resting);
        assert!(resting[1] > -400.0, "wedged in the slot, not below it");
        assert!(!world.grounded(BODY), "physics stands on no steep face");
        let mut work = CradleWork::default();
        assert!(cradled_counted(&world, BODY, &mut work), "at {resting:?}");
        assert_eq!(work, CradleWork { reads: 1, casts: 3 });
    }

    fn world_without_bodies() -> World {
        world(Vec::new())
    }
}
