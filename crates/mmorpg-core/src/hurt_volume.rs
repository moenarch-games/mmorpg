//! Where each unit's body is for an attack (#1539, Atlas 5.2.i1539): its head, torso and limbs
//! as `sim-combat`'s measured [`hurt`](sim_combat::hurt) volumes, placed from authoritative
//! state alone.
//!
//! - **Plan and size.** Players, humanoid enemies, NPCs and summoned skeletons take the humanoid
//!   rig's volumes, scaled to their body's height; a Druid in wolf form the wolf's; each beast
//!   family its own model's; a practice dummy its post, body and head. Every other prop keeps its
//!   collision box, as one capsule.
//! - **Pose.** A humanoid player follows measured tracks tick by tick (#1604, #1645,
//!   [`ZoneSimulation::hurt_track`]): its dodge roll tumbling along its travel (both clients
//!   draw it turned that way, #516), a basic strike from its press through its contact and
//!   recovery, a class cast or channel from its first tick, a jump from its take-off and its
//!   landing from touchdown, and otherwise the loop it stands, walks or runs in, each way from
//!   its facing, holding its weapon drawn or not. A loop's phase is the zone tick's
//!   ([`hurt::loop_phase`]), which both clients phase the drawn clip by too, so the volumes
//!   swing with the drawn legs. A jumping strike reaches its touchdown frame over its wind-up, a
//!   timed swing leans into its family's first strike, and a creature's attack follows its
//!   measured clip from the wind-up to its contact (#1645), so a bite's head reaches out as it
//!   lands. Other moving bodies take the run's stride; the rest stand. A dead body has none: no
//!   attack reaches a corpse. A hit reaction's flinch, stagger or throw (#1627) follows its own
//!   measured track on any humanoid, over a loop, and a stagger or throw over the action it
//!   cut short; on the wolf, rat, boar, bear, spider and marsh lurker (#1672) its own beast's,
//!   whose clip both clients play on the whole body, standing or on the move.
//! - **Facing and place.** The volumes turn with the unit's authoritative facing and stand on
//!   its body's feet, at its position now or, for a rewound swing (#680), where it stood.
//! - **Held low.** A body its capsule keeps low under a ceiling after a roll (#1605) is pressed
//!   down to that capsule's top, its volumes drawn toward its feet.
//!
//! Collision and movement keep the physics bodies; only attacks read these volumes. The work
//! the tests do is counted for the work contract ([`HurtCounters`]).

use std::sync::atomic::{AtomicU64, Ordering};

use sim_combat::hurt::{
    self, BodyPlan, Heading, HurtLoop, HurtPose, HurtTrack, HurtWork, LoopMotion, PlacedHurt,
    PoseBlend,
};

use crate::entity::body_id;
use crate::physics::Vec3i;
use crate::{CreatureFamily, EntityRef, StrikeVariant, ZoneSimulation};

/// A body moving faster than this (subunits per tick, XZ) takes the run's stride: 1.2 m/s.
const MOVING_SUBUNITS_PER_TICK: i64 = crate::subunits_per_tick(120) as i64;

/// Ticks since a jump's take-off for a body rising or falling at `vertical` subunits per tick
/// (#1645): gravity takes the same speed off every tick from the jump's launch, so the speed
/// it has lost tells how long it has flown, without a clock of its own. A body that walked off
/// a ledge reads as past its apex, as it falls like one.
#[must_use]
pub fn jump_ticks(vertical: i32) -> u64 {
    let gravity = i64::from(-crate::STANDARD_GRAVITY[1]).max(1);
    let lost = i64::from(crate::JUMP_VELOCITY_SUBUNITS_PER_TICK) - i64::from(vertical);
    u64::try_from((lost + gravity / 2) / gravity).unwrap_or(0)
}

/// What a humanoid travelling at `velocity` (whole units per tick, as projected) while facing
/// `facing` loops (#1645), as both clients pick its clip from the projected motion: standing
/// still, or walking or running in its heading, the run faster than
/// [`hurt::RUN_GAIT_UNITS_PER_SECOND`].
#[must_use]
pub fn loop_motion(velocity: Vec3i, facing: u16) -> LoopMotion {
    let (x, z) = (i64::from(velocity.x), i64::from(velocity.z));
    if x == 0 && z == 0 {
        return LoopMotion::Idle;
    }
    let (sin, cos) = sim_foundation::trig::direction(facing);
    let (sin, cos) = (i64::from(sin), i64::from(cos));
    let heading = Heading::of(x * sin + z * cos, x * cos - z * sin);
    let per_second = (x * x + z * z) * i64::from(crate::TICK_HZ).pow(2);
    if per_second > i64::from(hurt::RUN_GAIT_UNITS_PER_SECOND).pow(2) {
        LoopMotion::Run(heading)
    } else {
        LoopMotion::Walk(heading)
    }
}
/// A Druid in wolf form (#957) is the wolf's height.
const WOLF_FORM_HEIGHT_UNITS: i32 = 90;
/// How far past a unit's centre its volumes may reach (units), for broad queries: a large
/// creature's head or an ogre's arm.
pub(crate) const HURT_BROAD_UNITS: i32 = 200;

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
    pub(crate) fn body_plan(&self, unit: EntityRef) -> Option<(BodyPlan, i32, u16)> {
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

    /// The measured track a humanoid body follows now, the tick it is at and the yaw its frame
    /// turns to (#1604, #1645, #1627): a running hit reaction's from the blow's tick on any
    /// humanoid player or creature, else the player's action or loop ([`Self::action_track`]).
    /// A thrown body (a knockback or shove) follows its reaction over everything else, as the
    /// clients draw it over a strike; a stagger over the action it cut short; a flinch over a
    /// loop alone, never over a roll, strike, cast, jump or landing. A flinch or stagger moves
    /// the whole body only while it stands still on the ground, where the clients move the
    /// whole body with it; on the move it keeps the loop. A beast with reactions of its own
    /// (#1672) follows its running one whatever it does, as both clients play the clip on its
    /// whole body; its attack ends a flinch or stagger and never starts under one. Pure
    /// authoritative state.
    #[must_use]
    pub fn hurt_track(&self, unit: EntityRef) -> Option<(HurtTrack, u64, u16)> {
        let (plan, _, facing) = self.body_plan(unit)?;
        let reaction = self.reaction(unit);
        let along = |state: crate::ReactionState| {
            (
                HurtTrack::Reaction(plan, state.reaction),
                u64::from(state.elapsed),
                facing,
            )
        };
        if plan != BodyPlan::Humanoid {
            return reaction
                .filter(|state| {
                    !hurt::track_keys(HurtTrack::Reaction(plan, state.reaction)).is_empty()
                })
                .map(along);
        }
        if let Some(state) = reaction.filter(|state| state.reaction.throws()) {
            return Some(along(state));
        }
        let action = self.action_track(unit);
        let airborne = match unit {
            EntityRef::Player(id) => self
                .players
                .get(&id)
                .is_some_and(|player| player.landing.airborne),
            _ => false,
        };
        let still = !airborne && !self.body_moving(unit);
        let looping = matches!(action, None | Some((HurtTrack::Loop(_), _, _)));
        match reaction {
            Some(state) if still && (state.reaction.interrupts() || looping) => Some(along(state)),
            _ => action,
        }
    }

    /// The measured track a humanoid player's body follows now apart from a hit reaction, the
    /// tick it is at and the yaw its frame turns to (#1604, #1645): a dodge roll from its first
    /// tick; a basic standing or running strike from its press, through its wind-up (the
    /// countdown to its contact) and its recovery (the swing timer, then the chain window, both
    /// set at the press); a cast or channel from its first tick; a jump from its take-off, read
    /// from the body's rise ([`jump_ticks`]); a landing from its touchdown; otherwise the loop
    /// it stands, walks or runs in, keyed by the zone tick, which phases the drawn clip too.
    /// `None` for any other body, a timed swing, a jumping strike, a climb, a swim or a seat;
    /// an action the tables have not measured keeps its [`HurtPose`]. The yaw is the roll's
    /// travel, which both clients draw a roll along (#516), else the facing. A blend of two
    /// keys ([`PoseBlend::along`]) is all a tick costs.
    pub(crate) fn action_track(&self, unit: EntityRef) -> Option<(HurtTrack, u64, u16)> {
        let EntityRef::Player(id) = unit else {
            return None;
        };
        if self.body_plan(unit)?.0 != BodyPlan::Humanoid {
            return None;
        }
        let player = self.players.get(&id)?;
        if let crate::Roll::Rolling { yaw, ticks } = player.roll {
            return Some((HurtTrack::Roll, u64::from(ticks), yaw));
        }
        if let Some(pending) = player.melee.pending {
            if pending.variant == StrikeVariant::Jumping {
                return None;
            }
            let whole = crate::PendingStrike::countdown(pending.family, pending.variant);
            return Some((
                HurtTrack::Strike(pending.family, pending.variant),
                u64::from(whole.saturating_sub(pending.contact)),
                player.facing,
            ));
        }
        if let Some(recovery) = Self::strike_recovery(player) {
            return Some(recovery);
        }
        let family = crate::melee::weapon_family(player);
        if let Some(cast) = player.cast {
            return Some((
                HurtTrack::Cast(cast.ability.get(), family),
                u64::from(cast.elapsed),
                player.facing,
            ));
        }
        if player.swing.is_some()
            || player.swimming
            || player.traversal.holds()
            || player.sitting != crate::Sitting::No
        {
            return None;
        }
        let body = self.world.body(body_id(unit))?;
        if player.landing.airborne {
            return Some((
                HurtTrack::Jump,
                jump_ticks(body.velocity().y),
                player.facing,
            ));
        }
        if player.landing.recovery > 0 {
            let whole = if player.landing.attacked_airborne {
                crate::stance::OVERHEAD_LANDING_TICKS
            } else {
                crate::stance::LANDING_RECOVERY_TICKS
            };
            return Some((
                HurtTrack::Land,
                u64::from(whole.saturating_sub(player.landing.recovery)),
                player.facing,
            ));
        }
        let track = HurtLoop {
            motion: loop_motion(body.velocity_units(), player.facing),
            family,
            drawn: player.weapon_drawn,
        };
        Some((HurtTrack::Loop(track), self.tick, player.facing))
    }

    /// A basic strike's recovery: its track from the press while the swing timer or the chain
    /// window it set still runs.
    fn strike_recovery(player: &crate::zone::PlayerState) -> Option<(HurtTrack, u64, u16)> {
        let variant = player
            .melee
            .last
            .filter(|&variant| variant != StrikeVariant::Jumping && player.swing.is_none())?;
        let family = crate::melee::weapon_family(player);
        let interval = crate::aura::hasted_swing(
            crate::melee::strike_profile_of(player, family, variant).interval_ticks,
            &player.auras,
        );
        let since_press = if player.melee.window > 0 {
            u32::from(interval) + u32::from(crate::CHAIN_WINDOW_TICKS)
                - u32::from(player.melee.window)
        } else if player.swing_timer > 0 {
            u32::from(interval.saturating_sub(player.swing_timer))
        } else {
            return None;
        };
        Some((
            HurtTrack::Strike(family, variant),
            u64::from(since_press),
            player.facing,
        ))
    }

    /// `unit`'s pose now and the facing its volumes turn to.
    fn hurt_pose(&self, unit: EntityRef, plan: BodyPlan, facing: u16) -> (PoseBlend, u16) {
        let resting = hurt::hurt_volumes(
            plan,
            if self.body_moving(unit) {
                HurtPose::Move
            } else {
                HurtPose::Stand
            },
        );
        let rest = (PoseBlend::of(resting), facing);
        // A roll or strike follows its measured track (#1604).
        if let Some((track, tick, yaw)) = self.hurt_track(unit)
            && let Some(pose) = PoseBlend::along(track, tick)
        {
            return (pose, yaw);
        }
        match unit {
            EntityRef::Player(id) => {
                let Some(player) = self.players.get(&id) else {
                    return rest;
                };
                if plan != BodyPlan::Humanoid {
                    return rest;
                }
                if let Some(pending) = player.melee.pending
                    && pending.variant == StrikeVariant::Jumping
                {
                    // A jumping strike's touchdown frame, which the clients hold through its
                    // flight, reached over its wind-up.
                    let whole = u32::from(
                        sim_combat::melee::FamilyMelee::of(pending.family)
                            .jumping
                            .contact_ticks,
                    );
                    let flown = u32::from(
                        crate::PendingStrike::countdown(pending.family, pending.variant)
                            .saturating_sub(pending.contact),
                    );
                    let pose = hurt::hurt_volumes(plan, HurtPose::JumpStrike(pending.family));
                    return (PoseBlend::toward(resting, pose, flown, whole), facing);
                }
                if let Some(swing) = player.swing {
                    // A timed swing leans toward its family's first strike at its contact.
                    let family = crate::melee::weapon_family(player);
                    let contact = sim_combat::melee::FamilyMelee::of(family).chain[0].contact_ticks;
                    let keys = hurt::track_keys(HurtTrack::Strike(family, StrikeVariant::First));
                    let key = usize::from(contact / hurt::TRACK_STEP_TICKS);
                    let pose = keys.get(key).or(keys.last()).copied().unwrap_or(resting);
                    return (
                        PoseBlend::toward(
                            resting,
                            pose,
                            u32::from(swing.elapsed),
                            u32::from(swing.startup.max(1)),
                        ),
                        swing.facing,
                    );
                }
                if player.landing.airborne {
                    return (PoseBlend::at(plan, HurtPose::Air), facing);
                }
                rest
            }
            EntityRef::Creature(id) => {
                let Some(creature) = self.creatures.get(&id) else {
                    return rest;
                };
                let Some(pending) = creature.attack else {
                    return rest;
                };
                let family = Self::creature_content(&self.content, id)
                    .map_or(CreatureFamily::Prop, |(_, template)| template.family);
                let whole = crate::contact_ticks(family, pending.attack).unwrap_or(1);
                let heavy = pending.attack == crate::CreatureAttack::Heavy;
                // The attack's clips as both clients play them (#1645), where measured.
                let wound = u64::from(whole.saturating_sub(pending.contact));
                if let Some(pose) = PoseBlend::along(HurtTrack::Bite(plan, heavy), wound) {
                    return (pose, facing);
                }
                (
                    PoseBlend::toward(
                        resting,
                        hurt::hurt_volumes(plan, HurtPose::Attack { heavy }),
                        u32::from(whole.saturating_sub(pending.contact)),
                        u32::from(whole),
                    ),
                    facing,
                )
            }
            EntityRef::Minion(_) | EntityRef::Npc(_) => rest,
        }
    }

    /// `unit`'s hurt volumes with its body centred at `centre` (#1539): where it stands now, or
    /// a rewound position. `None` once its body is gone, or for a dead player or creature
    /// (#1604): no attack can reach a corpse, which lies wherever its death clip throws it.
    pub(crate) fn hurt_at(&self, unit: EntityRef, centre: Vec3i) -> Option<PlacedHurt> {
        let dead = match unit {
            EntityRef::Player(id) => self.players.get(&id).is_some_and(|p| !p.is_alive()),
            EntityRef::Creature(id) => self.creatures.get(&id).is_some_and(|c| !c.is_alive()),
            EntityRef::Minion(_) | EntityRef::Npc(_) => false,
        };
        if dead {
            return None;
        }
        let body = self.world.body(body_id(unit))?;
        let half = body.half_extents();
        self.hurt_counters.bodies.fetch_add(1, Ordering::Relaxed);
        let Some((plan, height, facing)) = self.body_plan(unit) else {
            return Some(box_hurt(centre, half));
        };
        let (pose, facing) = self.hurt_pose(unit, plan, facing);
        let feet = hurt::feet_below(centre, half.y);
        let placed = hurt::place(pose, feet, facing, height);
        // A body held low under a ceiling after its roll (#1605) is no taller than its capsule;
        // a roll follows its own measured track.
        let top = i32::from(body.trim().top);
        let rolling = matches!(unit, EntityRef::Player(id)
            if self.players.get(&id).is_some_and(|player| player.roll.rolling().is_some()));
        Some(if top > 0 && !rolling {
            placed.held_below(feet.y, feet.y + 2 * half.y - top)
        } else {
            placed
        })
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
