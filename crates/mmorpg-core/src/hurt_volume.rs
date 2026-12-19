//! Where each unit's body is for an attack (#1539, Atlas 5.2.i1539): its head, torso and limbs
//! as `sim-combat`'s measured [`hurt`](sim_combat::hurt) volumes, placed from authoritative
//! state alone.
//!
//! - **Plan and size.** Players, humanoid enemies and NPCs take the humanoid
//!   rig's volumes, scaled to their body's height; a Druid in wolf form the wolf's; each beast
//!   family, the Mirefins, the ogres and raised skeletons (#1704) its own model's; a practice dummy
//!   its post, body and head. Every other prop keeps its
//!   collision box, as one capsule.
//! - **Pose.** A humanoid player follows measured tracks tick by tick (#1604, #1645,
//!   [`ZoneSimulation::hurt_track`]): its dodge roll tumbling along its travel (both clients
//!   draw it turned that way, #516), a basic strike from its press through its contact and
//!   recovery, a class cast or channel from its first tick, a jump from its take-off and its
//!   landing from touchdown, each on through the tail both clients still draw once the zone has
//!   ended it while the body stands (#1692, [`TrackTail`]: a roll's clip blending out as its
//!   heading eases back to the facing, a landing's clip after its recovery, a strike's blend into
//!   the weapon's stance), and otherwise the loop it stands, walks or runs in, each way from
//!   its facing, holding its weapon drawn or not. A loop's phase is the zone tick's
//!   ([`hurt::loop_phase`]), which both clients phase the drawn clip by too, so the volumes
//!   swing with the drawn legs. A jumping strike reaches its touchdown frame over its wind-up, a
//!   timed swing leans into its family's first strike, and a creature's attack follows its
//!   measured clip from the wind-up to its contact (#1645), so a bite's head reaches out as it
//!   lands. A beast creature or raised skeleton (#1692, #1724) walking or running follows its
//!   gait's measured loop, keyed by its gait clock ([`hurt::gait_clock`]: the zone tick offset
//!   by its id), which both clients phase the drawn gait by too. Other moving bodies take the
//!   run's stride; the rest
//!   stand. A dead body has none: no attack reaches a corpse. A hit reaction's flinch, stagger
//!   or throw (#1627) follows its own measured track on any humanoid, over a loop, and a stagger
//!   or throw over the action it cut short; on the wolf, rat, boar, bear, spider and marsh
//!   lurker (#1672) its own beast's, whose clip both clients play on the whole body, standing
//!   or on the move.
//! - **Facing and place.** The volumes turn with the unit's authoritative facing and stand on
//!   its body's feet, at its position now or, for a rewound swing (#680), where it stood.
//! - **Held low.** A body its capsule keeps low under a ceiling after a roll (#1605) is pressed
//!   down to that capsule's top, its volumes drawn toward its feet.
//!
//! - **Bound first (#1653).** An attack tests a candidate's whole-body [`HurtBound`], read
//!   with its plan and height ([`ZoneSimulation::hurt_for`]), before looking up its pose or
//!   placing a volume, and passes over a body the bound rules out. The bound only saves work:
//!   the volume tests decide every hit, and debug builds check each placed body lies inside it.
//!
//! Collision and movement keep the physics bodies; only attacks read these volumes. The work
//! the tests do is counted for the work contract ([`HurtCounters`]).

use std::sync::atomic::{AtomicU64, Ordering};

use sim_combat::hurt::{
    self, BodyPlan, Gait, Heading, HurtBound, HurtLoop, HurtPose, HurtTrack, HurtWork, LoopMotion,
    PlacedHurt, PoseBlend,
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

/// Which action a [`TrackTail`] finishes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TailAction {
    /// A dodge roll that ran its full length.
    Roll,
    /// A landing whose recovery ran out (a plain one; an overhead landing settles into the
    /// jumping strike's guard instead).
    Land,
}

impl TailAction {
    /// The measured track the tail runs on.
    #[must_use]
    pub const fn track(self) -> HurtTrack {
        match self {
            Self::Roll => HurtTrack::Roll,
            Self::Land => HurtTrack::Land,
        }
    }

    /// Its track's tick as the zone ends the action: the first the tail shows.
    #[must_use]
    pub const fn start(self) -> u16 {
        match self {
            Self::Roll => crate::roll::ROLL_TICKS,
            Self::Land => crate::LANDING_RECOVERY_TICKS,
        }
    }
}

/// A humanoid player's dodge roll or landing the zone has ended while both clients still draw
/// the body finishing it (#1692): the roll's clip blending out as the drawn heading eases back
/// to the facing, the landing's clip playing out after its recovery. The body's volumes follow
/// the action's measured track on through those ticks for as long as the body stands still
/// and begins nothing else. Canonical, so a restored zone follows it on.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TrackTail {
    pub action: TailAction,
    /// The tick of the action's track the body is at, from [`TailAction::start`] on.
    pub tick: u16,
    /// A roll's drawn turn off the facing as it ended (signed yaw units); 0 for a landing.
    pub turn: i16,
}

impl TrackTail {
    /// A dodge roll along `yaw` ending now on a body facing `facing`, if its track measures a
    /// tail.
    #[must_use]
    pub fn roll(yaw: u16, facing: u16) -> Option<Self> {
        Self {
            action: TailAction::Roll,
            tick: TailAction::Roll.start(),
            turn: yaw.wrapping_sub(facing).cast_signed(),
        }
        .running()
    }

    /// A landing whose recovery ends now, if its track measures a tail.
    #[must_use]
    pub fn land() -> Option<Self> {
        Self {
            action: TailAction::Land,
            tick: TailAction::Land.start(),
            turn: 0,
        }
        .running()
    }

    /// Itself while its track still has keys at its tick.
    fn running(self) -> Option<Self> {
        PoseBlend::along(self.action.track(), u64::from(self.tick)).map(|_| self)
    }

    /// One tick on; `None` once its track has run out.
    #[must_use]
    pub fn advanced(self) -> Option<Self> {
        Self {
            tick: self.tick.checked_add(1)?,
            ..self
        }
        .running()
    }

    /// Within range: on its track's tail and keys, a turn only after a roll.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.tick >= self.action.start()
            && self.running().is_some()
            && (self.action == TailAction::Roll || self.turn == 0)
    }

    /// Its track, tick and the yaw its frame turns to on a body facing `facing`: a roll's
    /// drawn heading eases back from its turn to the facing ([`hurt::roll_tail_yaw`]).
    #[must_use]
    pub fn track_at(self, facing: u16) -> (HurtTrack, u64, u16) {
        let yaw = match self.action {
            TailAction::Roll => hurt::roll_tail_yaw(
                facing,
                self.turn,
                u64::from(self.tick.saturating_sub(self.action.start())),
            ),
            TailAction::Land => facing,
        };
        (self.action.track(), u64::from(self.tick), yaw)
    }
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

/// How a beast travelling at `velocity` (whole units per tick, as projected) while facing
/// `facing` moves (#1692), as both clients pick its gait clip from the projected motion; `None`
/// standing still.
#[must_use]
pub fn beast_gait(velocity: Vec3i, facing: u16) -> Option<Gait> {
    let (x, z) = (i64::from(velocity.x), i64::from(velocity.z));
    let (sin, cos) = sim_foundation::trig::direction(facing);
    // Beyond a right angle from the facing it backs away, which walks.
    Gait::of(x, z, x * i64::from(sin) + z * i64::from(cos) < 0)
}

/// A Druid in wolf form (#957): the Timber Wolf's 0.9 m, and as wide as the wolf's body is
/// at that height (#1692), drawn, struck and colliding alike.
pub const WOLF_FORM_HALF_EXTENTS_UNITS: [i32; 3] = wolf_box(90);
const WOLF_FORM_HEIGHT_UNITS: i32 = 2 * WOLF_FORM_HALF_EXTENTS_UNITS[1];

/// A wolf body `height` units tall: as wide as the wolf's idle body (`hurt::body`), its capsule
/// that height (#1692).
pub(crate) const fn wolf_box(height: i32) -> [i32; 3] {
    match hurt::body::collision_half_width(BodyPlan::Wolf, height) {
        Some(width) => [width, height / 2, width],
        None => panic!("the wolf collides at its width"),
    }
}

/// How far past a unit's centre its volumes may reach (units), for broad queries: a large
/// creature's head or an ogre's arm, and an ogre thrown flat on its back (#1704), its head
/// 2.8 m from its feet.
pub(crate) const HURT_BROAD_UNITS: i32 = 280;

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
        CreatureFamily::Mirefin => BodyPlan::Mirefin,
        CreatureFamily::Ogre => BodyPlan::Ogre,
        CreatureFamily::Marauder | CreatureFamily::Redbrand => BodyPlan::Humanoid,
        CreatureFamily::Prop => return None,
    })
}

/// The hurt tests' work this tick (#1539), counted where the tests only read the zone.
#[derive(Debug, Default)]
pub(crate) struct HurtCounters {
    bodies: AtomicU64,
    volume_tests: AtomicU64,
    distance_evaluations: AtomicU64,
    /// Whole-body bound tests (#1653), each a distance or two and a turn.
    bound_tests: AtomicU64,
    /// Bodies a bound test ruled out before they were placed.
    bound_rejections: AtomicU64,
    /// Basic strikes traced again turned toward a body they missed (#1764, aim magnetism).
    retraces: AtomicU64,
    /// With the bounds off every candidate is placed and tested, the reference the bounds are
    /// compared against (#1653). Never canonical state.
    pub(crate) bounds_off: bool,
}

impl HurtCounters {
    pub(crate) fn reset(&self) {
        self.bodies.store(0, Ordering::Relaxed);
        self.volume_tests.store(0, Ordering::Relaxed);
        self.distance_evaluations.store(0, Ordering::Relaxed);
        self.bound_tests.store(0, Ordering::Relaxed);
        self.bound_rejections.store(0, Ordering::Relaxed);
        self.retraces.store(0, Ordering::Relaxed);
    }

    pub(crate) fn add(&self, work: HurtWork) {
        self.volume_tests
            .fetch_add(work.volume_tests, Ordering::Relaxed);
        self.distance_evaluations
            .fetch_add(work.distance_evaluations, Ordering::Relaxed);
    }

    /// Bodies placed, volume tests, distance evaluations, bound tests, bound rejections and
    /// strike retraces so far this tick.
    pub(crate) fn read(&self) -> [u64; 6] {
        [
            self.bodies.load(Ordering::Relaxed),
            self.volume_tests.load(Ordering::Relaxed),
            self.distance_evaluations.load(Ordering::Relaxed),
            self.bound_tests.load(Ordering::Relaxed),
            self.bound_rejections.load(Ordering::Relaxed),
            self.retraces.load(Ordering::Relaxed),
        ]
    }
}

/// What placing a unit's body for an attack reads (#1653), read once for both its whole-body
/// bound and, if the attack may reach that, its volumes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HurtFrame {
    unit: EntityRef,
    centre: Vec3i,
    half: Vec3i,
    /// How far its capsule is trimmed from the top under a ceiling (#1605).
    top: i32,
    plan: Option<(BodyPlan, i32, u16)>,
    /// The cylinder every volume the body may be placed with lies inside.
    pub(crate) bound: HurtBound,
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
                    BodyPlan::Skeleton
                };
                Some((plan, 2 * half, minion.facing))
            }
            EntityRef::Npc(id) => {
                let npc = self.npc_placement(id)?;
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
        if let EntityRef::Npc(id) = unit {
            // Routine residents follow the same idle and travel clips as the
            // unarmed humanoid. A job may override the hands in presentation.
            self.content.routine(id)?;
            if self.content.npc(id)?.role != crate::NpcRole::Resident {
                return None;
            }
            let placement = self.npc_placement(id)?;
            let [x, z] = placement.velocity;
            let motion = loop_motion(Vec3i::new(i32::from(x), 0, i32::from(z)), placement.facing);
            // The measurement run has no slowed classless character. The
            // undrawn Walk_Loop is shared by all holstered one-hand kits.
            let family = if matches!(motion, LoopMotion::Walk(_)) {
                crate::WeaponFamily::Sword
            } else {
                crate::WeaponFamily::Unarmed
            };
            let track = HurtLoop {
                motion,
                family,
                drawn: false,
            };
            return Some((
                HurtTrack::Loop(track),
                hurt::gait_clock(self.tick, id.get()),
                placement.facing,
            ));
        }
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
                .map(along)
                .or_else(|| self.gait_track(unit, plan, facing));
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
            _ => self.tail_over(unit, action),
        }
    }

    /// `action`, or over the idle loop the tail of a roll or landing the body is still drawn
    /// finishing (#1692, [`TrackTail`]).
    fn tail_over(
        &self,
        unit: EntityRef,
        action: Option<(HurtTrack, u64, u16)>,
    ) -> Option<(HurtTrack, u64, u16)> {
        let EntityRef::Player(id) = unit else {
            return action;
        };
        match action {
            Some((
                HurtTrack::Loop(HurtLoop {
                    motion: LoopMotion::Idle,
                    ..
                }),
                _,
                facing,
            )) => self
                .players
                .get(&id)
                .and_then(|player| player.tail)
                .map(|tail| tail.track_at(facing))
                .or(action),
            _ => action,
        }
    }

    /// Every player's [`TrackTail`] one tick on (#1692): it ends once its track runs out, and
    /// as soon as the body is anything but standing in its idle loop (it moves, acts, reacts to
    /// a blow or dies), as the clients then draw that instead, and never comes back.
    pub(crate) fn advance_tails(&mut self) {
        let ids: Vec<u32> = self
            .players
            .iter()
            .filter(|(_, player)| player.tail.is_some())
            .map(|(&id, _)| id)
            .collect();
        self.tick_work.tails_advanced += ids.len();
        for id in ids {
            let unit = EntityRef::Player(id);
            let idle = self.reaction(unit).is_none()
                && matches!(
                    self.action_track(unit),
                    Some((
                        HurtTrack::Loop(HurtLoop {
                            motion: LoopMotion::Idle,
                            ..
                        }),
                        _,
                        _
                    ))
                );
            if let Some(player) = self.players.get_mut(&id) {
                player.tail = player
                    .tail
                    .filter(|_| idle && player.is_alive())
                    .and_then(TrackTail::advanced);
            }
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

    /// A beast creature's walk or run (#1692) while it travels and no attack of its own winds
    /// up, or a raised skeleton's (#1724) while it travels: its gait from the projected
    /// velocity, as both clients pick its clip, keyed by its
    /// gait clock ([`hurt::gait_clock`]), which both clients phase the drawn gait by. `None` for
    /// any other body, standing, or a plan whose gait was not measured.
    fn gait_track(
        &self,
        unit: EntityRef,
        plan: BodyPlan,
        facing: u16,
    ) -> Option<(HurtTrack, u64, u16)> {
        match unit {
            EntityRef::Creature(id) => {
                if plan == BodyPlan::Dummy || self.creatures.get(&id)?.attack.is_some() {
                    return None;
                }
            }
            // A raised skeleton (#1724); a companion wolf keeps the run's stride.
            EntityRef::Minion(_) if plan == BodyPlan::Skeleton => {}
            _ => return None,
        }
        let velocity = self.world.body(body_id(unit))?.velocity_units();
        let gait = beast_gait(velocity, facing)?;
        let track = HurtTrack::Gait(plan, gait);
        hurt::gait_track(plan, gait)?;
        Some((track, hurt::gait_clock(self.tick, unit.id()), facing))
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
        self.hurt_frame(unit, centre)
            .map(|frame| self.place_frame(&frame))
    }

    /// `unit`'s hurt volumes where it stands now.
    pub(crate) fn hurt_of(&self, unit: EntityRef) -> Option<PlacedHurt> {
        let centre = self.world.body(body_id(unit))?.position();
        self.hurt_at(unit, centre)
    }

    /// What placing `unit`'s body centred at `centre` reads, with its whole-body bound
    /// (#1653): `None` exactly when [`Self::hurt_at`] has no body.
    pub(crate) fn hurt_frame(&self, unit: EntityRef, centre: Vec3i) -> Option<HurtFrame> {
        let dead = match unit {
            EntityRef::Player(id) => self.players.get(&id).is_some_and(|p| !p.is_alive()),
            EntityRef::Creature(id) => self.creatures.get(&id).is_some_and(|c| !c.is_alive()),
            EntityRef::Minion(_) | EntityRef::Npc(_) => false,
        };
        if dead {
            return None;
        }
        let body = self.world.body(body_id(unit))?;
        let (half, top) = (body.half_extents(), i32::from(body.trim().top));
        let plan = self.body_plan(unit);
        let bound = match plan {
            // A foe's body (#1916) reaches as far as its attacks carry its head or its blow.
            _ if let Some(extent) = self.foe_extent(unit) => {
                let feet = hurt::feet_below(centre, half.y);
                HurtBound {
                    axis: [feet.x, feet.z],
                    radius: extent,
                    span: [feet.y - extent / 2, feet.y + 2 * extent],
                }
            }
            // A fresh fighter's skeleton (#1904) reaches wherever its motions put it: at most a
            // body's height from its feet's axis.
            Some((_, height, _)) if self.fights_fresh(unit) => {
                let feet = hurt::feet_below(centre, half.y);
                HurtBound {
                    axis: [feet.x, feet.z],
                    radius: height,
                    span: [feet.y - height / 2, feet.y + 2 * height],
                }
            }
            Some((plan, height, _)) => {
                HurtBound::of_plan(plan, hurt::feet_below(centre, half.y), height)
            }
            None => HurtBound::of_box([centre.x, centre.y, centre.z], [half.x, half.y, half.z]),
        };
        Some(HurtFrame {
            unit,
            centre,
            half,
            top,
            plan,
            bound,
        })
    }

    /// The volumes of the body `frame` reads.
    fn place_frame(&self, frame: &HurtFrame) -> PlacedHurt {
        let HurtFrame {
            unit,
            centre,
            half,
            top,
            ..
        } = *frame;
        self.hurt_counters.bodies.fetch_add(1, Ordering::Relaxed);
        // The one switch (#1904): a fighter under the fresh rules has no measured pose. Its
        // hurt volumes are the capsules of its own skeleton, the same its blade is drawn from,
        // for every attack that asks: a creature's blow, a shot, another fighter's cut.
        #[allow(clippy::cast_precision_loss)]
        let at = [centre.x as f32, centre.y as f32, centre.z as f32];
        if let Some(body) = self.fight_capsules(unit, at) {
            #[allow(clippy::cast_possible_truncation)]
            let whole = |point: [f32; 3]| point.map(|axis| libm::roundf(axis) as i32);
            let placed = PlacedHurt::from_volumes(body.volumes().map(|(capsule, part)| {
                hurt::PlacedVolume {
                    part: match part {
                        sim_fight::figure::Part::Head => hurt::BodyPart::Head,
                        sim_fight::figure::Part::Torso => hurt::BodyPart::Torso,
                        sim_fight::figure::Part::Arm => hurt::BodyPart::Arm,
                        sim_fight::figure::Part::Leg => hurt::BodyPart::Leg,
                        sim_fight::figure::Part::Tail => hurt::BodyPart::Tail,
                    },
                    capsule: hurt::Capsule {
                        ends: [whole(capsule.a), whole(capsule.b)],
                        #[allow(clippy::cast_possible_truncation)]
                        radius: libm::roundf(capsule.r) as i32,
                    },
                }
            }));
            debug_assert!(
                frame.bound.encloses(&placed),
                "{unit:?}'s skeleton leaves its bound (#1904): {:?}",
                frame.bound
            );
            return placed;
        }
        let Some((plan, height, facing)) = frame.plan else {
            return box_hurt(centre, half);
        };
        let (pose, facing) = self.hurt_pose(unit, plan, facing);
        let feet = hurt::feet_below(centre, half.y);
        let placed = hurt::place(pose, feet, facing, height);
        // A body held low under a ceiling after its roll (#1605) is no taller than its capsule;
        // a roll follows its own measured track.
        let rolling = matches!(unit, EntityRef::Player(id)
            if self.players.get(&id).is_some_and(|player| player.roll.rolling().is_some()));
        let placed = if top > 0 && !rolling {
            placed.held_below(feet.y, feet.y + 2 * half.y - top)
        } else {
            placed
        };
        debug_assert!(
            frame.bound.encloses(&placed),
            "{unit:?}'s body leaves its bound (#1653): {:?}",
            frame.bound
        );
        placed
    }

    /// `unit`'s hurt volumes where it stands now for an attack that `may_reach` a body inside a
    /// bound (#1653): `None` once its body is gone, as [`Self::hurt_of`]; `Some(None)` when the
    /// attack cannot reach the body's bound, which places nothing.
    pub(crate) fn hurt_for(
        &self,
        unit: EntityRef,
        may_reach: impl FnOnce(&HurtBound) -> bool,
    ) -> Option<Option<PlacedHurt>> {
        let centre = self.world.body(body_id(unit))?.position();
        self.hurt_for_at(unit, centre, may_reach)
    }

    /// [`Self::hurt_for`] with the body centred at `centre`.
    pub(crate) fn hurt_for_at(
        &self,
        unit: EntityRef,
        centre: Vec3i,
        may_reach: impl FnOnce(&HurtBound) -> bool,
    ) -> Option<Option<PlacedHurt>> {
        let frame = self.hurt_frame(unit, centre)?;
        Some(
            self.bound_admits(&frame.bound, may_reach)
                .then(|| self.place_frame(&frame)),
        )
    }

    /// Whether an attack that `may_reach` a body inside `bound` goes on to its volumes, counted
    /// for the work contract (#1653); always with the bounds off.
    pub(crate) fn bound_admits(
        &self,
        bound: &HurtBound,
        may_reach: impl FnOnce(&HurtBound) -> bool,
    ) -> bool {
        if self.hurt_counters.bounds_off {
            return true;
        }
        self.hurt_counters
            .bound_tests
            .fetch_add(1, Ordering::Relaxed);
        let admits = may_reach(bound);
        if !admits {
            self.hurt_counters
                .bound_rejections
                .fetch_add(1, Ordering::Relaxed);
        }
        admits
    }

    /// With `on` (the default) attacks rule bodies out by their whole-body bounds before
    /// placing them (#1653); off, every candidate is placed and tested, the reference the bounds
    /// are compared against. Never changes an outcome, only the work.
    #[doc(hidden)]
    pub fn use_hurt_bounds(&mut self, on: bool) {
        self.hurt_counters.bounds_off = !on;
    }

    /// Counts a test's work.
    pub(crate) fn count_hurt(&self, work: HurtWork) {
        self.hurt_counters.add(work);
    }

    /// Counts one basic strike traced again turned toward a body it missed (#1764).
    pub(crate) fn count_strike_retrace(&self) {
        self.hurt_counters.retraces.fetch_add(1, Ordering::Relaxed);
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
        let mut work = HurtWork::default();
        let ball = match source {
            EntityRef::Creature(id) => self.creature_blow_ball(id, heavy),
            _ => None,
        };
        let lands = if let Some((centre, radius)) = ball {
            self.hurt_for(target, |bound| bound.may_touch_ball(centre, radius))
                .flatten()
                .is_some_and(|body| body.touches_ball(centre, radius, &mut work))
        } else if let (Some((plan, height, facing)), Some(striker)) =
            (self.body_plan(source), self.world.body(body_id(source)))
        {
            let feet = hurt::feet_below(striker.position(), striker.half_extents().y);
            match plan {
                // A summoned skeleton (#1704) swings its sword at once, as the humanoids do.
                BodyPlan::Humanoid | BodyPlan::Skeleton => {
                    let blow = crate::combat::BasicTrace::humanoid_blow(height);
                    let reach = blow.bound(0..usize::MAX, None);
                    self.hurt_for(target, |bound| {
                        reach.is_some_and(|reach| reach.may_touch(feet, facing, bound))
                    })
                    .flatten()
                    .is_some_and(|body| blow.covers(feet, facing, None, &body, &mut work))
                }
                // A companion beast bites with its own head.
                _ => hurt::blow_point(plan, false).is_some_and(|point| {
                    let (centre, radius) = hurt::place_blow(point, feet, facing, height);
                    let radius = radius + BLOW_SLACK_UNITS;
                    self.hurt_for(target, |bound| bound.may_touch_ball(centre, radius))
                        .flatten()
                        .is_some_and(|body| body.touches_ball(centre, radius, &mut work))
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
    /// zero inside one, when an area of `radius` about `centre` reaches it: `None` once its body
    /// is gone or when the area misses it, its whole-body bound first (#1653).
    pub(crate) fn hurt_area_distance_squared(
        &self,
        unit: EntityRef,
        centre: [i32; 2],
        radius: i32,
    ) -> Option<i64> {
        let body = self.hurt_for(unit, |bound| bound.may_reach_xz(centre, radius))??;
        let mut work = HurtWork::default();
        let distance = body.xz_distance_squared(centre, &mut work);
        self.count_hurt(work);
        (distance <= i64::from(radius).pow(2)).then_some(distance)
    }

    /// Whether an area of `radius` about `centre` (XZ) reaches one of `unit`'s volumes (#1539).
    pub(crate) fn hurt_within_xz(&self, unit: EntityRef, centre: [i32; 2], radius: i32) -> bool {
        self.hurt_near(unit, centre, radius)
            && self
                .hurt_area_distance_squared(unit, centre, radius)
                .is_some()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every body the shipped zones place, plan and height (#1653): players and their wolf form,
    /// minions and companions, and every creature template, a dummy or prop by its box.
    fn shipped_bodies() -> Vec<(String, Option<BodyPlan>, [i32; 3])> {
        let player = crate::PLAYER_HALF_EXTENTS_UNITS;
        let mut bodies = vec![
            ("player".to_owned(), Some(BodyPlan::Humanoid), player),
            (
                "wolf form".to_owned(),
                Some(BodyPlan::Wolf),
                [0, WOLF_FORM_HEIGHT_UNITS / 2, 0],
            ),
            (
                "minion".to_owned(),
                Some(BodyPlan::Skeleton),
                crate::minion::MINION_HALF_EXTENTS_UNITS,
            ),
            (
                "companion".to_owned(),
                Some(BodyPlan::Wolf),
                crate::minion::COMPANION_HALF_EXTENTS_UNITS,
            ),
        ];
        let zones = [
            crate::content::greyhaven_vale::content(),
            crate::content::redbrand_depths::content(),
            crate::content::seam_test::west(),
            crate::content::seam_test::east(),
        ];
        for content in zones {
            for template in content.creature_templates() {
                let plan = match template.prop() {
                    Some(crate::PropKind::TrainingDummy) => Some(BodyPlan::Dummy),
                    Some(_) => None,
                    None => family_plan(template.family),
                };
                bodies.push((template.name.clone(), plan, template.half_extents));
            }
        }
        bodies
    }

    /// The broad reach every candidate query and [`ZoneSimulation::hurt_near`] widen by covers
    /// every shipped body's whole-body bound (#1653): no body any volume of which an attack
    /// could reach is left out before its bound is tested.
    #[test]
    fn the_broad_reach_covers_every_shipped_bodys_bound() {
        for (name, plan, half) in shipped_bodies() {
            let bound = match plan {
                Some(plan) => HurtBound::of_plan(plan, Vec3i::ZERO, 2 * half[1]),
                None => HurtBound::of_box([0, 0, 0], half),
            };
            assert!(
                bound.radius <= HURT_BROAD_UNITS,
                "{name} ({plan:?}, {half:?}) reaches {} units from its centre",
                bound.radius
            );
        }
    }
}
