//! Posture (#1605): how tall a character's collision capsule stands.
//!
//! The capsule shrinks moderately with what the body does: a jump tucks the legs while the body
//! rises ([`Posture::Tucked`], [`TUCKED_HEIGHT_UNITS`]: its bottom comes up), a dodge roll keeps
//! it low ([`Posture::Low`], [`LOW_HEIGHT_UNITS`]: its top comes down). The body's centre, box
//! and feet stay its standing ones, so every gameplay rule and projection reads the same body;
//! only collision meets the shorter capsule (`sim_foundation::physics::Trim`).
//!
//! [`settle`] applies a posture to a body before the world steps. A capsule shrinks at once,
//! which can never reach into anything. It grows back only into room a deterministic cast of the
//! capsule itself finds clear of fixed geometry, so it never pops through a ceiling: under a low
//! one a body stays as low as it must, and grows the rest of the way once it walks clear.
//!
//! Tucked legs reach down once there is room for all of them. In the air the tuck holds until
//! then, so a jump carries it over a low obstacle; a body that stands on its tucked capsule (it
//! landed on something before its legs could reach) is raised onto what they met, its capsule
//! unmoved ([`sim_foundation::physics::World::retrim`]), and the top keeps the difference until
//! there is room above. The posture itself comes from authoritative state (the zone decides it), and a
//! trim is no canonical state: a restored zone sets it again with [`restore`].

use sim_foundation::physics::{BodyId, PhysicsError, Trim, Vec3i, World};

use crate::PLAYER_HALF_EXTENTS_UNITS;

/// A standing character's height (1.8 m).
pub const STANDING_HEIGHT_UNITS: u16 = 2 * PLAYER_HALF_EXTENTS_UNITS[1] as u16;
/// A jumping character's height with its legs tucked (1.5 m).
pub const TUCKED_HEIGHT_UNITS: u16 = 150;
/// A rolling character's height (1.2 m): what it rolls under.
pub const LOW_HEIGHT_UNITS: u16 = 120;
/// What a growing capsule keeps clear of what it grows toward, in units: past the controller's
/// contact offset, so a body grown under a ceiling never starts its move touching it.
const GROW_SKIN_UNITS: f32 = 1.0;
/// How much narrower than the body its clearance cast against a fixed body it already overlaps
/// is, in units: a wall it is pressed a little into beside it is neither ceiling nor floor.
/// Everything else is met by the full capsule (#1660), so growing never sets it inside a face
/// the narrower capsule would pass (an overhang steeper than about 48°).
const GROW_INSET_UNITS: f32 = 2.0;
/// The most fixed bodies one clearance cast sets aside because the capsule already overlaps
/// them; past that it grows no further.
const MAX_PRESSED_BODIES: usize = 4;
/// The most a capsule's top is ever trimmed, in units: a roll's, and a tuck set down under it.
/// With a tuck below it the capsule keeps its segment ([`Trim::fits`]).
pub const MAX_TOP_TRIM_UNITS: u16 =
    STANDING_HEIGHT_UNITS - LOW_HEIGHT_UNITS + (STANDING_HEIGHT_UNITS - TUCKED_HEIGHT_UNITS);

/// What a character's body does, as far as its height goes.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Posture {
    /// Standing, walking, falling, climbing, swimming or dead: the whole capsule.
    #[default]
    Upright,
    /// Rising from a jump or launch: the legs tucked.
    Tucked,
    /// Rolling: low.
    Low,
}

impl Posture {
    /// The posture of a living body by what it does: low while it rolls, else tucked while it
    /// rises free (not climbing, mantling or swimming), else upright.
    #[must_use]
    pub const fn of(alive: bool, rolling: bool, rising_free: bool) -> Self {
        match (alive, rolling, rising_free) {
            (false, _, _) => Self::Upright,
            (true, true, _) => Self::Low,
            (true, false, true) => Self::Tucked,
            (true, false, false) => Self::Upright,
        }
    }

    /// How much of a standing character's box the capsule leaves out.
    #[must_use]
    pub const fn trim(self) -> Trim {
        match self {
            Self::Upright => Trim::NONE,
            Self::Tucked => Trim {
                bottom: STANDING_HEIGHT_UNITS - TUCKED_HEIGHT_UNITS,
                top: 0,
                side: 0,
            },
            Self::Low => Trim {
                bottom: 0,
                top: STANDING_HEIGHT_UNITS - LOW_HEIGHT_UNITS,
                side: 0,
            },
        }
    }
}

/// What one [`settle`] did, for the work contract and tests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Settled {
    /// The trim the body has now.
    pub trim: Trim,
    /// How far the body was raised onto what its tucked legs met, in units.
    pub raised: u16,
    /// Clearance casts it took: one for growing the top and one for the bottom, plus one for
    /// each fixed body the capsule already overlaps and one narrower cast against those (#1660).
    pub casts: u8,
}

/// Gives moving body `body` `posture`'s capsule as far as room allows ([`settle_to`]).
///
/// # Errors
/// Fails when the physics world does, for example for a body that is not moving.
pub fn settle(world: &mut World, body: BodyId, posture: Posture) -> Result<Settled, PhysicsError> {
    settle_to(world, body, posture.trim())
}

/// Gives moving body `body` the capsule `want` trims its box to, as far as room allows: it
/// shrinks at once and grows only into room a cast of its own capsule finds clear of fixed
/// bodies (anything not moving: the ground, terrain, walls, props and platforms). The top and
/// bottom grow first, at the narrower width; then the side, all at once where the wider capsule
/// overlaps no other body, moving ones included ([`side_room`]). A body without a trim that
/// keeps none casts nothing.
///
/// # Errors
/// Fails when the physics world does, for example for a body that is not moving.
pub fn settle_to(world: &mut World, body: BodyId, want: Trim) -> Result<Settled, PhysicsError> {
    let Some(current) = world.body(body).map(|body| body.trim()) else {
        return Ok(Settled::default());
    };
    let mut settled = Settled::default();
    let mut trim = Trim {
        bottom: current.bottom.max(want.bottom),
        top: current.top.max(want.top),
        side: current.side.max(want.side),
    };
    if trim.top > want.top {
        let need = trim.top - want.top;
        world.set_trim(body, trim)?;
        trim.top -= room(world, body, need, 1.0, &mut settled.casts);
    }
    let mut rise = 0;
    if trim.bottom > want.bottom {
        let need = trim.bottom - want.bottom;
        world.set_trim(body, trim)?;
        // The legs reach down once there is room for all of them. In the air the tuck holds
        // until then; a body standing on its tucked capsule reaches as far as there is room and
        // the rest sets it down on what its legs met, its top trimmed as much so its capsule
        // stays put.
        let free = room(world, body, need, -1.0, &mut settled.casts);
        if free == need {
            trim.bottom = want.bottom;
        } else if trim.top + (need - free) <= MAX_TOP_TRIM_UNITS && world.grounded(body) {
            rise = need - free;
            trim.bottom = want.bottom;
            trim.top += rise;
        }
    }
    world.retrim(body, trim, rise)?;
    settled.raised = rise;
    if trim.side > want.side {
        let wider = Trim {
            side: want.side,
            ..trim
        };
        if let Some(lift) = side_room(world, body, wider, &mut settled.casts) {
            trim = wider;
            world.retrim(body, trim, lift)?;
            settled.raised += lift;
        }
    }
    settled.trim = trim;
    Ok(settled)
}

/// Gives a body restored from canonical state (no trim) its posture's capsule as the unbroken
/// run would have it ([`restore_to`]).
///
/// # Errors
/// Fails when the physics world does.
pub fn restore(world: &mut World, body: BodyId, posture: Posture) -> Result<Settled, PhysicsError> {
    restore_to(world, body, posture.trim())
}

/// Gives a body restored from canonical state (no trim) the capsule `want` trims its box to,
/// as the unbroken run would have it: from low, grown as far as room allows, so a body held low
/// under a ceiling when the snapshot was taken stays as low as it was. Its side starts at
/// `want`'s: a body the unbroken run held narrow beside a wall after `want` widened it is
/// restored wide (#1692).
///
/// # Errors
/// Fails when the physics world does.
pub fn restore_to(world: &mut World, body: BodyId, want: Trim) -> Result<Settled, PhysicsError> {
    let low = Posture::Low.trim();
    world.set_trim(
        body,
        Trim {
            bottom: want.bottom,
            top: low.top.max(want.top),
            side: want.side,
        },
    )?;
    settle_to(world, body, want)
}

/// Whether body `body`'s capsule can widen to `wider`'s (#1692), and how many whole units it
/// is raised to: the wider capsule, raised as far as it widens plus [`GROW_SKIN_UNITS`], is cast
/// down that far against every other body. Where it starts overlapping one (a wall, or a player
/// or creature beside it, which a wider capsule would start its next move inside) there is no
/// room, and the body stays narrow; else it comes up only as far as the wider capsule needs to
/// clear the ground under it (none on the flat, a little on a slope). One cast.
fn side_room(world: &World, body: BodyId, wider: Trim, casts: &mut u8) -> Option<u16> {
    let current = world.body(body)?;
    let (half_segment, radius) = wider.capsule(current.half_extents());
    let need = f32::from(current.trim().side - wider.side) + GROW_SKIN_UNITS;
    let [x, y, z] = current.collider_centre();
    // A whole-unit capsule at least as large as the wider one.
    #[allow(clippy::cast_possible_truncation)]
    let half = |value: f32| value.ceil() as i32;
    let shape = Vec3i::new(half(radius), half(half_segment + radius), half(radius));
    let other = |other: BodyId| other != body && world.body(other).is_some();
    *casts += 1;
    let Some(hit) = world.cast_shape([x, y + need, z], shape, [0.0, -need, 0.0], other) else {
        return Some(0);
    };
    if hit.fraction <= 0.0 {
        return None;
    }
    // The wider capsule meets the ground `hit.fraction * need` below where it was raised to.
    let depth = need * (1.0 - hit.fraction);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((depth - 1.0e-3).ceil().max(0.0) as u16)
}

/// How many whole units of `need` the body's capsule can grow along `direction` (1 up, -1
/// down) without meeting a fixed body, keeping [`GROW_SKIN_UNITS`] clear; `casts` counts the
/// clearance casts it takes.
///
/// The capsule itself is cast, at its full width (#1660): a narrower one passes an overhang
/// steeper than about 48° by more than the skin, and the capsule grown into it would start its
/// next move inside the rock, where the two physics backends part (`docs/PHYSICS_AB.md`,
/// embedded starts). A fixed body the capsule already overlaps (a wall it is pressed a little
/// into) meets that cast at once, so it is set aside and met by a cast [`GROW_INSET_UNITS`]
/// narrower instead. A body clear of everything, the usual case, casts once. The room is
/// rounded to the nearest whole unit where the capsule grown that far overlaps none of those
/// bodies, which the casts swept clear, else down (#1640): a restored body grows
/// back as high as the unbroken run kept it.
fn room(world: &World, body: BodyId, need: u16, direction: f32, casts: &mut u8) -> u16 {
    let reach = f32::from(need) + GROW_SKIN_UNITS;
    let fixed = |other: BodyId| world.body(other).is_some_and(|other| !other.is_moving());
    let translation = [0.0, direction * reach, 0.0];
    let mut pressed: Vec<BodyId> = Vec::new();
    let full = loop {
        *casts += 1;
        let hit = world.cast_body(body, translation, 0.0, |other| {
            fixed(other) && !pressed.contains(&other)
        });
        match hit {
            Some(hit) if hit.fraction <= 0.0 && pressed.len() < MAX_PRESSED_BODIES => {
                pressed.push(hit.body);
            }
            hit => break hit,
        }
    };
    let narrow = if pressed.is_empty() {
        None
    } else {
        *casts += 1;
        world.cast_body(body, translation, GROW_INSET_UNITS, |other| {
            pressed.contains(&other)
        })
    };
    let Some(hit) = [full, narrow]
        .into_iter()
        .flatten()
        .min_by(|a, b| a.fraction.total_cmp(&b.fraction))
    else {
        return need;
    };
    let free = (hit.fraction * reach - GROW_SKIN_UNITS).max(0.0);
    // `free` is below `need` here, so the casts are in range.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (whole, nearest) = (free as u16, (free + 0.5) as u16);
    // To the nearest whole unit where the capsule grown that far overlaps no fixed body the
    // casts met (#1640): the casts swept it clear up to the hit, `free` plus the skin, so
    // growing less than half a unit past `free` keeps it short of the rock (#1660), and a
    // restored body grows back as high as the unbroken run kept it beside an overhang.
    let distance = hit.fraction * reach;
    if f32::from(nearest) < distance {
        nearest.min(need)
    } else {
        whole.min(need)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_foundation::physics::{RigidBody, Vec3i};

    const BODY: BodyId = BodyId(10);
    const CEILING: BodyId = BodyId(2);
    const HALF: Vec3i = Vec3i::new(30, 90, 30);

    /// A body standing on a floor at 0, under a slab whose underside is `ceiling` units up.
    fn world(ceiling: Option<i32>) -> World {
        let mut world = World::new(Vec3i::new(0, -64, 0));
        world.add_body(RigidBody::floor(BodyId(1), 0)).unwrap();
        if let Some(underside) = ceiling {
            world
                .add_body(RigidBody::fixed(
                    CEILING,
                    Vec3i::new(0, underside + 50, 0),
                    Vec3i::new(300, 50, 300),
                ))
                .unwrap();
        }
        world
            .add_body(RigidBody::dynamic(
                BODY,
                Vec3i::new(0, 90, 0),
                Vec3i::ZERO,
                HALF,
            ))
            .unwrap();
        world
    }

    fn top(world: &World) -> f32 {
        let body = world.body(BODY).unwrap();
        let (half_segment, radius) = body.capsule();
        body.collider_centre()[1] + half_segment + radius
    }

    fn bottom(world: &World) -> f32 {
        let body = world.body(BODY).unwrap();
        let (half_segment, radius) = body.capsule();
        body.collider_centre()[1] - half_segment - radius
    }

    #[test]
    fn heights_are_moderate_and_keep_a_capsule() {
        assert_eq!(STANDING_HEIGHT_UNITS, 180);
        for posture in [Posture::Upright, Posture::Tucked, Posture::Low] {
            assert!(posture.trim().fits(HALF), "{posture:?}");
        }
        let both = Trim {
            bottom: Posture::Tucked.trim().bottom,
            top: MAX_TOP_TRIM_UNITS,
            side: 0,
        };
        assert!(both.fits(HALF), "the deepest trim a body can reach");
        assert_eq!(Posture::of(false, true, true), Posture::Upright);
        assert_eq!(Posture::of(true, true, true), Posture::Low);
        assert_eq!(Posture::of(true, false, true), Posture::Tucked);
    }

    #[test]
    fn a_roll_lowers_the_top_and_the_body_stands_again_in_the_open() {
        let mut world = world(None);
        let settled = settle(&mut world, BODY, Posture::Low).unwrap();
        assert_eq!(settled.trim, Posture::Low.trim());
        assert_eq!(settled.casts, 0, "shrinking casts nothing");
        assert_eq!(top(&world), 120.0);
        assert_eq!(bottom(&world), 0.0, "the feet stay");
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert_eq!(settled.trim, Trim::NONE);
        assert_eq!(settled.casts, 1);
        assert_eq!(top(&world), 180.0);
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert_eq!(settled.casts, 0, "a standing body casts nothing");
    }

    #[test]
    fn a_low_ceiling_holds_the_body_low_until_it_is_clear() {
        let mut world = world(Some(150));
        settle(&mut world, BODY, Posture::Low).unwrap();
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert!(settled.trim.top > 0, "{settled:?}");
        assert!(
            top(&world) < 150.0,
            "never through the ceiling: {}",
            top(&world)
        );
        assert!(
            top(&world) > 147.0,
            "grows as far as there is room: {}",
            top(&world)
        );
        // Settling again grows nothing and stays put: deterministic and stable.
        let again = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert_eq!(again.trim, settled.trim);
        // A body restored there (no trim) takes the same height.
        let mut restored = super::tests::world(Some(150));
        let after = restore(&mut restored, BODY, Posture::Upright).unwrap();
        assert_eq!(after.trim, settled.trim);
        // Clear of the slab, it stands.
        world.remove_body(CEILING);
        assert_eq!(
            settle(&mut world, BODY, Posture::Upright).unwrap().trim,
            Trim::NONE
        );
    }

    #[test]
    fn a_wall_beside_the_body_is_no_ceiling_or_floor() {
        let mut world = world(None);
        // A wall whose face the body's side touches.
        world
            .add_body(RigidBody::fixed(
                BodyId(3),
                Vec3i::new(80, 300, 0),
                Vec3i::new(50, 300, 300),
            ))
            .unwrap();
        settle(&mut world, BODY, Posture::Low).unwrap();
        assert_eq!(
            settle(&mut world, BODY, Posture::Upright).unwrap().trim,
            Trim::NONE
        );
        world.set_position(BODY, Vec3i::new(0, 200, 0)).unwrap();
        settle(&mut world, BODY, Posture::Tucked).unwrap();
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert_eq!((settled.trim, settled.raised), (Trim::NONE, 0));
    }

    #[test]
    fn an_overhang_over_the_side_holds_the_body_low() {
        // #1660: a slab 150 up whose edge reaches 1 unit in over the capsule's side, as a
        // buttress overhangs a body that rolled in under it. A narrower cast passes the edge;
        // the capsule grown that far would start its next move inside the slab.
        let mut world = world(None);
        world
            .add_body(RigidBody::fixed(
                CEILING,
                Vec3i::new(29 + 300, 200, 0),
                Vec3i::new(300, 50, 300),
            ))
            .unwrap();
        settle(&mut world, BODY, Posture::Low).unwrap();
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert!(settled.trim.top > 0, "held low: {settled:?}");
        // The capsule's top meets the edge 7.7 units above its upper sphere's centre.
        let reach = top(&world) - 30.0 + (30.0_f32 * 30.0 - 29.0 * 29.0).sqrt();
        assert!(reach < 150.0, "never into the slab: {reach}");
        assert!(reach > 147.0, "grows as far as there is room: {reach}");
    }

    #[test]
    fn tucked_legs_set_down_on_what_they_meet() {
        let mut world = world(None);
        world.set_position(BODY, Vec3i::new(0, 110, 0)).unwrap();
        settle(&mut world, BODY, Posture::Tucked).unwrap();
        assert_eq!(bottom(&world), 50.0, "legs tucked 30");
        // 50 units of room below: the legs reach down fully.
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert_eq!((settled.trim, settled.raised), (Trim::NONE, 0));
        assert_eq!(bottom(&world), 20.0);

        // Tucked 20 units over the floor in the air: no room for the legs, so they stay tucked.
        world.set_trim(BODY, Trim::NONE).unwrap();
        world.set_position(BODY, Vec3i::new(0, 80, 0)).unwrap();
        settle(&mut world, BODY, Posture::Tucked).unwrap();
        assert_eq!(bottom(&world), 20.0);
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert_eq!(settled.trim, Posture::Tucked.trim(), "{settled:?}");
        assert_eq!(settled.raised, 0);

        // Standing on its tucked capsule 2 units over the floor: the legs reach 1 and the body
        // comes up 29 onto the floor, its capsule where it was.
        world.set_trim(BODY, Trim::NONE).unwrap();
        world.set_position(BODY, Vec3i::new(0, 62, 0)).unwrap();
        settle(&mut world, BODY, Posture::Tucked).unwrap();
        let before = (bottom(&world), top(&world));
        assert_eq!(before.0, 2.0);
        let settled = settle(&mut world, BODY, Posture::Upright).unwrap();
        assert_eq!(settled.raised, 29, "{settled:?}");
        assert_eq!(
            settled.trim,
            Trim {
                bottom: 0,
                top: 29,
                side: 0
            }
        );
        let after = (bottom(&world), top(&world));
        assert!((after.0 - 1.0).abs() < 1e-3, "{before:?} {after:?}");
        assert!((after.1 - before.1).abs() < 1e-3, "{before:?} {after:?}");
        assert_eq!(world.body(BODY).unwrap().position().y, 91);
        // With room above, the top grows back.
        assert_eq!(
            settle(&mut world, BODY, Posture::Upright).unwrap().trim,
            Trim::NONE
        );
    }

    /// A body narrowed inside its box (#1692, a Druid in wolf form) collides at its narrower
    /// capsule as tall as its trim leaves it, and widens again only where the wider capsule
    /// meets no wall: beside one it grows its top and stays narrow until it walks clear.
    #[test]
    fn a_narrowed_body_widens_again_only_clear_of_a_wall() {
        let narrow = Trim {
            bottom: 0,
            top: 90,
            side: 12,
        };
        assert!(narrow.fits(HALF));
        let mut world = world(None);
        let settled = settle_to(&mut world, BODY, narrow).unwrap();
        assert_eq!(settled.trim, narrow);
        assert_eq!(world.body(BODY).unwrap().capsule(), (27.0, 18.0));
        assert_eq!((bottom(&world), top(&world)), (0.0, 90.0));

        // A wall 5 units beside the narrow capsule, 7 inside the wider one.
        let wall = BodyId(3);
        world
            .add_body(RigidBody::fixed(
                wall,
                Vec3i::new(18 + 5 + 50, 90, 0),
                Vec3i::new(50, 200, 300),
            ))
            .unwrap();
        let held = settle_to(&mut world, BODY, Trim::NONE).unwrap();
        assert_eq!(
            held.trim,
            Trim {
                side: 12,
                ..Trim::NONE
            },
            "{held:?}"
        );
        assert_eq!(top(&world), 180.0);

        world.remove_body(wall);
        let grown = settle_to(&mut world, BODY, Trim::NONE).unwrap();
        assert_eq!(grown.trim, Trim::NONE, "{grown:?}");
        assert_eq!(grown.raised, 0, "the floor is flat");
        assert_eq!(world.body(BODY).unwrap().capsule(), (60.0, 30.0));
    }
}
