//! Where each unit's body is for an attack (#1539, Atlas 5.2.i1539): its head, torso and limbs
//! as `sim-combat`'s measured [`hurt`](sim_combat::hurt) volumes, placed from authoritative
//! state alone.
//!
//! - **Plan and size.** Players, humanoid enemies, NPCs and summoned skeletons take the humanoid
//!   rig's volumes, scaled to their body's height; a Druid in wolf form the wolf's; each beast
//!   family its own model's; a practice dummy its post, body and head. Every other prop keeps its
//!   collision box, as one capsule.
//! - **Pose.** A dodge roll tucks the body low along the roll (its clip is drawn turned to the
//!   roll's travel), a jump lifts it, a basic strike or timed swing leans it into the strike, and
//!   a creature's attack carries it toward its contact pose as the wind-up runs, so a bite's head
//!   reaches out as it lands. Moving bodies take the run's stride; the rest stand.
//! - **Facing and place.** The volumes turn with the unit's authoritative facing and stand on
//!   its body's feet, at its position now or, for a rewound swing (#680), where it stood.
//!
//! Collision and movement keep the physics bodies; only attacks read these volumes. The work
//! the tests do is counted for the work contract ([`HurtCounters`]).

use std::sync::atomic::{AtomicU64, Ordering};

use sim_combat::hurt::{self, BodyPlan, HurtPose, HurtWork, PlacedHurt, PoseBlend};

use crate::entity::body_id;
use crate::physics::Vec3i;
use crate::{CreatureFamily, EntityRef, StrikeVariant, ZoneSimulation};

/// A body moving faster than this (subunits per tick, XZ) takes the run's stride: 1.2 m/s.
const MOVING_SUBUNITS_PER_TICK: i64 = crate::subunits_per_tick(120) as i64;
/// A dodge roll tucks the body over its first quarter.
const ROLL_TUCK_TICKS: u32 = sim_movement::roll::ROLL_TICKS as u32 / 4;
/// A Druid in wolf form (#957) is the wolf's height.
const WOLF_FORM_HEIGHT_UNITS: i32 = 90;
/// How far past a unit's centre its volumes may reach (units), for broad queries: a large
/// creature's head or an ogre's arm.
pub(crate) const HURT_BROAD_UNITS: i32 = 200;
/// A half turn in yaw units.
const HALF_TURN: u16 = 32_768;

/// The body plan creatures of `family` take; `None` for a prop.
#[must_use]
pub const fn family_plan(family: CreatureFamily) -> Option<BodyPlan> {
    Some(match family {
        CreatureFamily::Wolf => BodyPlan::Wolf,
        CreatureFamily::Boar => BodyPlan::Boar,
        CreatureFamily::Vermin => BodyPlan::Rat,
        CreatureFamily::Bear => BodyPlan::Bear,
        CreatureFamily::Spider => BodyPlan::Spider,
        CreatureFamily::Lurker => BodyPlan::Lurker,
        CreatureFamily::Lynx => BodyPlan::Lynx,
        CreatureFamily::Adder => BodyPlan::Adder,
        CreatureFamily::Bat => BodyPlan::Bat,
        CreatureFamily::Crayfish => BodyPlan::Crayfish,
        CreatureFamily::Stag => BodyPlan::Stag,
        CreatureFamily::Badger => BodyPlan::Badger,
        CreatureFamily::Ram => BodyPlan::Ram,
        CreatureFamily::Toad => BodyPlan::Toad,
        CreatureFamily::Marauder
        | CreatureFamily::Mirefin
        | CreatureFamily::Redbrand
        | CreatureFamily::Ogre => BodyPlan::Humanoid,
        CreatureFamily::Prop => return None,
    })
}

/// The hurt tests' work this tick (#1539), counted where the tests only read the zone.
#[derive(Debug, Default)]
pub(crate) struct HurtCounters {
    bodies: AtomicU64,
    volume_tests: AtomicU64,
    distance_evaluations: AtomicU64,
}

impl HurtCounters {
    pub(crate) fn reset(&self) {
        self.bodies.store(0, Ordering::Relaxed);
        self.volume_tests.store(0, Ordering::Relaxed);
        self.distance_evaluations.store(0, Ordering::Relaxed);
    }

    pub(crate) fn add(&self, work: HurtWork) {
        self.volume_tests
            .fetch_add(work.volume_tests, Ordering::Relaxed);
        self.distance_evaluations
            .fetch_add(work.distance_evaluations, Ordering::Relaxed);
    }

    /// Bodies placed, volume tests and distance evaluations so far this tick.
    pub(crate) fn read(&self) -> [u64; 3] {
        [
            self.bodies.load(Ordering::Relaxed),
            self.volume_tests.load(Ordering::Relaxed),
            self.distance_evaluations.load(Ordering::Relaxed),
        ]
    }
}

/// The capsule standing for a prop's collision box `centre ± half`: along its longest axis, as
/// thick as its larger other half extent.
fn box_hurt(centre: Vec3i, half: Vec3i) -> PlacedHurt {
    PlacedHurt::from_box([centre.x, centre.y, centre.z], [half.x, half.y, half.z])
}

impl ZoneSimulation {
    /// `unit`'s plan, height (units) and facing, or `None` for a prop.
    fn body_plan(&self, unit: EntityRef) -> Option<(BodyPlan, i32, u16)> {
        match unit {
            EntityRef::Player(id) => {
                let player = self.players.get(&id)?;
                let wolf = player
                    .auras
                    .iter()
                    .any(|aura| aura.kind() == Some(crate::AuraKind::Shapeshift));
                Some(if wolf {
                    (BodyPlan::Wolf, WOLF_FORM_HEIGHT_UNITS, player.facing)
                } else {
                    (
                        BodyPlan::Humanoid,
                        2 * crate::PLAYER_HALF_EXTENTS_UNITS[1],
                        player.facing,
                    )
                })
            }
            EntityRef::Creature(id) => {
                let creature = self.creatures.get(&id)?;
                let (_, template) = Self::creature_content(&self.content, id).ok()?;
                let plan = match template.prop() {
                    Some(crate::PropKind::TrainingDummy) => BodyPlan::Dummy,
                    Some(_) => return None,
                    None => family_plan(template.family)?,
                };
                Some((plan, 2 * template.half_extents[1], creature.facing))
            }
            EntityRef::Minion(id) => {
                let minion = self.minions.get(&id)?;
                let [_, half, _] = crate::minion_half_extents(minion.ability);
                let plan = if crate::minion::is_companion(minion.ability) {
                    BodyPlan::Wolf
                } else {
                    BodyPlan::Humanoid
                };
                Some((plan, 2 * half, minion.facing))
            }
            EntityRef::Npc(id) => {
                let npc = self.content.npc(id)?;
                Some((
                    BodyPlan::Humanoid,
                    2 * crate::PLAYER_HALF_EXTENTS_UNITS[1],
                    npc.facing,
                ))
            }
        }
    }

    /// Whether `unit`'s body moves at a run or walk.
    fn body_moving(&self, unit: EntityRef) -> bool {
        self.world.body(body_id(unit)).is_some_and(|body| {
            let v = body.velocity();
            let (x, z) = (i64::from(v.x), i64::from(v.z));
            x * x + z * z > MOVING_SUBUNITS_PER_TICK * MOVING_SUBUNITS_PER_TICK
        })
    }

    /// `unit`'s pose now and the facing its volumes turn to.
    fn hurt_pose(&self, unit: EntityRef, facing: u16) -> (PoseBlend, u16) {
        let resting = if self.body_moving(unit) {
            HurtPose::Move
        } else {
            HurtPose::Stand
        };
        match unit {
            EntityRef::Player(id) => {
                let Some(player) = self.players.get(&id) else {
                    return (PoseBlend::at(resting), facing);
                };
                if let crate::Roll::Rolling { yaw, ticks } = player.roll {
                    // The roll's clip tumbles toward the figure's back; both clients draw it
                    // turned to the roll's travel (#516).
                    return (
                        PoseBlend::toward(
                            resting,
                            HurtPose::Roll,
                            u32::from(ticks),
                            ROLL_TUCK_TICKS,
                        ),
                        yaw.wrapping_add(HALF_TURN),
                    );
                }
                if let Some(pending) = player.melee.pending {
                    let whole = crate::PendingStrike::countdown(pending.family, pending.variant);
                    let pose = HurtPose::Strike(pending.variant);
                    // A jumping strike holds its pose through its flight.
                    let done = if pending.variant == StrikeVariant::Jumping {
                        u32::from(whole)
                    } else {
                        u32::from(whole.saturating_sub(pending.contact))
                    };
                    return (
                        PoseBlend::toward(resting, pose, done, u32::from(whole)),
                        facing,
                    );
                }
                if let Some(swing) = player.swing {
                    return (
                        PoseBlend::toward(
                            resting,
                            HurtPose::Strike(StrikeVariant::First),
                            u32::from(swing.elapsed),
                            u32::from(swing.startup.max(1)),
                        ),
                        swing.facing,
                    );
                }
                if player.landing.airborne {
                    return (PoseBlend::at(HurtPose::Air), facing);
                }
                (PoseBlend::at(resting), facing)
            }
            EntityRef::Creature(id) => {
                let Some(creature) = self.creatures.get(&id) else {
                    return (PoseBlend::at(resting), facing);
                };
                let Some(pending) = creature.attack else {
                    return (PoseBlend::at(resting), facing);
                };
                let family = Self::creature_content(&self.content, id)
                    .map_or(CreatureFamily::Prop, |(_, template)| template.family);
                let whole = crate::contact_ticks(family, pending.attack).unwrap_or(1);
                let heavy = pending.attack == crate::CreatureAttack::Heavy;
                (
                    PoseBlend::toward(
                        resting,
                        HurtPose::Attack { heavy },
                        u32::from(whole.saturating_sub(pending.contact)),
                        u32::from(whole),
                    ),
                    facing,
                )
            }
            EntityRef::Minion(_) | EntityRef::Npc(_) => (PoseBlend::at(resting), facing),
        }
    }

    /// `unit`'s hurt volumes with its body centred at `centre` (#1539): where it stands now, or
    /// a rewound position. `None` once its body is gone.
    pub(crate) fn hurt_at(&self, unit: EntityRef, centre: Vec3i) -> Option<PlacedHurt> {
        let body = self.world.body(body_id(unit))?;
        let half = body.half_extents();
        self.hurt_counters.bodies.fetch_add(1, Ordering::Relaxed);
        let Some((plan, height, facing)) = self.body_plan(unit) else {
            return Some(box_hurt(centre, half));
        };
        let (pose, facing) = self.hurt_pose(unit, facing);
        Some(hurt::place(
            plan,
            pose,
            hurt::feet_below(centre, half.y),
            facing,
            height,
        ))
    }

    /// `unit`'s hurt volumes where it stands now.
    pub(crate) fn hurt_of(&self, unit: EntityRef) -> Option<PlacedHurt> {
        let centre = self.world.body(body_id(unit))?.position();
        self.hurt_at(unit, centre)
    }

    /// Counts a test's work.
    pub(crate) fn count_hurt(&self, work: HurtWork) {
        self.hurt_counters.add(work);
    }
}

/// How far past its striking part's own radius a creature's blow carries (units, #1539): the
/// lunge's follow-through, like a blade's forgiving thickness.
pub const BLOW_SLACK_UNITS: i32 = 30;

/// How far ahead of its centre (units) a `plan` body `height` units tall begins a blow, before
/// its target's half width (#1539): its striking part's far end and radius at its quick
/// attack's contact for a beast, the reference sword's tip for a humanoid, less a margin. A body
/// standing still where it began has its torso a hand's breadth inside the blow: the beast's
/// [`BLOW_SLACK_UNITS`], the humanoid's slash thickness. Stepping back further dodges.
#[must_use]
pub const fn blow_reach(plan: BodyPlan, height: i32) -> i32 {
    match hurt::blow_point(plan, false) {
        Some(blow) => (blow.at[2] as i32 + blow.radius as i32) * height / 1_000 - 5,
        None => {
            sim_combat::melee::blade_sweep(crate::WeaponFamily::Sword, StrikeVariant::First)
                .tip_units
                * height
                / (2 * crate::PLAYER_HALF_EXTENTS_UNITS[1])
                - 20
        }
    }
}

impl ZoneSimulation {
    /// Where creature `id`'s `heavy` or quick attack strikes from if its contact were now
    /// (#1539): its striking part's ball at the attack's contact pose, placed on its body and
    /// facing, widened by [`BLOW_SLACK_UNITS`]. `None` for a humanoid, whose weapon strikes.
    pub(crate) fn creature_blow_ball(
        &self,
        id: crate::CreatureId,
        heavy: bool,
    ) -> Option<([i32; 3], i32)> {
        let unit = EntityRef::Creature(id);
        let (plan, height, facing) = self.body_plan(unit)?;
        let point = hurt::blow_point(plan, heavy)?;
        let body = self.world.body(body_id(unit))?;
        let feet = hurt::feet_below(body.position(), body.half_extents().y);
        let (centre, radius) = hurt::place_blow(point, feet, facing, height);
        Some((centre, radius + BLOW_SLACK_UNITS))
    }

    /// Whether `source`'s blow (a creature's `heavy` or quick attack, or a minion's swing) lands
    /// on `target`'s body now (#1539): its striking part's ball, or for a humanoid its reference
    /// sword's slash aimed at the body, meets one of the target's volumes.
    pub(crate) fn blow_lands(&self, source: EntityRef, target: EntityRef, heavy: bool) -> bool {
        let Some(body) = self.hurt_of(target) else {
            return false;
        };
        let mut work = HurtWork::default();
        let ball = match source {
            EntityRef::Creature(id) => self.creature_blow_ball(id, heavy),
            _ => None,
        };
        let lands = if let Some((centre, radius)) = ball {
            body.touches_ball(centre, radius, &mut work)
        } else if let (Some((plan, height, facing)), Some(striker)) =
            (self.body_plan(source), self.world.body(body_id(source)))
        {
            let feet = hurt::feet_below(striker.position(), striker.half_extents().y);
            match plan {
                BodyPlan::Humanoid => crate::combat::BasicTrace::humanoid_blow(height)
                    .covers(feet, facing, None, &body, &mut work),
                // A companion beast bites with its own head.
                _ => hurt::blow_point(plan, false).is_some_and(|point| {
                    let (centre, radius) = hurt::place_blow(point, feet, facing, height);
                    body.touches_ball(centre, radius + BLOW_SLACK_UNITS, &mut work)
                }),
            }
        } else {
            false
        };
        self.count_hurt(work);
        lands
    }

    /// How close (XZ centre distance) `source` begins a blow at a unit, before that unit's own
    /// half width: its [`blow_reach`].
    pub(crate) fn unit_blow_reach(&self, source: EntityRef) -> Option<i32> {
        let (plan, height, _) = self.body_plan(source)?;
        Some(blow_reach(plan, height))
    }
}

impl ZoneSimulation {
    /// The squared XZ distance from `centre` to the nearest surface of `unit`'s volumes (#1539),
    /// zero inside one: how far an area attack must reach to catch its body. `None` once its
    /// body is gone.
    pub(crate) fn hurt_xz_distance_squared(
        &self,
        unit: EntityRef,
        centre: [i32; 2],
    ) -> Option<i64> {
        let body = self.hurt_of(unit)?;
        let mut work = HurtWork::default();
        let distance = body.xz_distance_squared(centre, &mut work);
        self.count_hurt(work);
        Some(distance)
    }

    /// Whether an area of `radius` about `centre` (XZ) reaches one of `unit`'s volumes (#1539).
    pub(crate) fn hurt_within_xz(&self, unit: EntityRef, centre: [i32; 2], radius: i32) -> bool {
        self.hurt_near(unit, centre, radius)
            && self
                .hurt_xz_distance_squared(unit, centre)
                .is_some_and(|distance| distance <= i64::from(radius).pow(2))
    }
}

impl ZoneSimulation {
    /// Whether `unit`'s centre lies within `reach` plus [`HURT_BROAD_UNITS`] of `centre` (XZ):
    /// the cheap test before its volumes are placed, as an interest query hands back whole cells.
    pub(crate) fn hurt_near(&self, unit: EntityRef, centre: [i32; 2], reach: i32) -> bool {
        self.world.body(body_id(unit)).is_some_and(|body| {
            let at = body.position();
            let reach = i64::from(reach.saturating_add(HURT_BROAD_UNITS));
            crate::reach::xz_distance_squared(centre, [at.x, at.z]) <= reach * reach
        })
    }
}
