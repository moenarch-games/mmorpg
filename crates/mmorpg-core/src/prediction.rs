//! Predicted own movement for hosted play (#1508, Atlas 5.9.i680-4).
//!
//! The predictor is a private [`ZoneSimulation`] over the same content holding only the
//! viewer's own body, so it moves with exactly the zone's movement rules and physics
//! (`docs/ARCHITECTURE.md`: no second movement implementation). It never decides anything:
//! the client reconciles it against each projection by [`MovementPredictor::reset`]ting it to
//! the zone's projected own state at the projection's tick and replaying the movement it sent
//! since, as the zone's `acknowledged_sequence` tells it. Under the fresh fighting rules the
//! viewer's own fighter runs along ([`crate::fight::projected`], #1945), because its moves steer the
//! body. Other units, auras and combat do not enter the private movement world. A solo combat
//! estimate (#1514) can query one projected wolf against the current predicted body through the
//! same contact geometry. The query owns no gameplay state.

use std::sync::Arc;

use crate::entity::body_id;
use crate::physics::Vec3i;
use crate::zone::{Axis, physics_error};
use crate::{EntityRef, PlayerId, ZoneCommand, ZoneContent, ZoneError, ZoneId, ZoneSimulation};

pub(crate) const PLAYER: PlayerId = 1;

/// The two ordinary sword inputs supported by solo combat prediction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PredictedStrike {
    Basic { aim: Option<i16> },
    Directed { aim: crate::StrikeAim },
}

/// A speculative contact estimate for one projected wolf. It is never a zone event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PredictedContact {
    pub damage: u16,
    pub health_percent: u8,
    pub geometry: crate::BladeContact,
}

impl PredictedStrike {
    /// The standing first strike's authored wind-up; an untimed slash contacts on input.
    #[must_use]
    pub fn contact_ticks(self, hand: Option<crate::ItemId>) -> u16 {
        match self {
            Self::Basic { .. } => {
                crate::shaped_strike(
                    crate::WeaponFamily::Sword,
                    crate::StrikeVariant::First,
                    hand,
                )
                .contact_ticks
            }
            Self::Directed { .. } => 0,
        }
    }
}

/// A client's prediction of its own body (#680).
pub struct MovementPredictor {
    pub(crate) zone: ZoneSimulation,
    sequence: u32,
}

impl MovementPredictor {
    /// A predictor over `content`: its static world, platforms and movement rules, with the
    /// viewer's body only.
    ///
    /// # Errors
    /// Fails when the content cannot host a player.
    pub fn new(zone_id: ZoneId, content: Arc<ZoneContent>) -> Result<Self, ZoneError> {
        // Movement prediction draws nothing, so it needs no world seed (#1111).
        let mut zone = ZoneSimulation::without_creatures(zone_id, content, 0)?;
        zone.add_player(PLAYER)?;
        Ok(Self { zone, sequence: 0 })
    }

    /// Predicts by `walk` and `rules` from now on, as the zone it predicts was retuned (#1763,
    /// [`ZoneSimulation::retune`]). Returns whether anything changed.
    ///
    /// # Errors
    /// When the walk or the rules are outside their bounds.
    pub fn retune(
        &mut self,
        walk: sim_movement::Feel,
        rules: crate::CombatRules,
    ) -> Result<bool, ZoneError> {
        self.zone.retune(walk, rules)
    }

    /// Starts again from the zone's projection at `tick`: the own body's centre (units), its
    /// exact velocity (subunits per tick), facing and footing (#1763). Held movement intent stays as
    /// it was; the caller applies the movement the zone had acknowledged by then.
    ///
    /// # Errors
    /// Fails when the body is missing.
    pub fn reset(
        &mut self,
        tick: u64,
        centre: [i32; 3],
        velocity: [i32; 3],
        facing: u16,
        footing: crate::Footing,
    ) -> Result<(), ZoneError> {
        // Lifts and other schedules read the tick.
        self.zone.tick = tick;
        self.zone.schedule_platforms(tick, true)?;
        let body = body_id(EntityRef::Player(PLAYER));
        let [x, y, z] = centre;
        self.zone
            .world
            .set_position(body, Vec3i::new(x, y, z))
            .map_err(physics_error)?;
        let [vx, vy, vz] = velocity;
        self.zone
            .world
            .set_velocity(body, Vec3i::new(vx, vy, vz))
            .map_err(physics_error)?;
        self.zone.update_player(PLAYER, |player| {
            player.facing = facing;
            player.footing = footing;
            player.jump_pending = false;
        });
        self.zone.place_in_interest(EntityRef::Player(PLAYER), x, z);
        // The projection carries no capsule trim (#1605): the body takes its posture as a
        // restored zone's does, and the next movement pass tucks a rising body's legs again.
        self.zone.restore_postures()
    }

    /// Starts the viewer's fight again from the zone's projection too (#1945, `crate::fight`), once
    /// the held movement was applied: where the fighter looks is the zone's last word.
    pub fn reset_fight(&mut self, snapshot: &crate::ZoneSnapshot) {
        self.restore_fight(snapshot);
    }

    /// Whether `command` moves the predicted body: movement, and under the fresh rules a fighting
    /// input, whose move steers the body.
    #[must_use]
    pub fn predicts(&self, command: ZoneCommand) -> bool {
        match command {
            ZoneCommand::Move { .. }
            | ZoneCommand::Rise(_)
            | ZoneCommand::Jump
            | ZoneCommand::Roll => true,
            ZoneCommand::Fight { .. } => self.fights(),
            _ => false,
        }
    }

    /// Applies one command the client sent, if it moves the body ([`Self::predicts`]); any other
    /// changes nothing.
    ///
    /// # Errors
    /// Fails for a malformed movement command.
    pub fn apply(&mut self, command: ZoneCommand) -> Result<(), ZoneError> {
        if !self.predicts(command) {
            return Ok(());
        }
        self.sequence += 1;
        self.zone.apply_command(PLAYER, self.sequence, command)
    }

    /// Forgets held movement: standing still.
    pub fn stop(&mut self) {
        self.zone.update_player(PLAYER, |player| {
            player.forward = Axis::Zero;
            player.strafe = Axis::Zero;
            player.rise = Axis::Zero;
        });
    }

    /// Runs one tick of the zone's movement and physics for the private body.
    ///
    /// # Errors
    /// Fails when the private zone does.
    pub fn step(&mut self) -> Result<(), ZoneError> {
        let next = self
            .zone
            .tick
            .checked_add(1)
            .ok_or_else(|| ZoneError::new("prediction tick overflow"))?;
        self.zone
            .update_player(PLAYER, |player| player.events.clear());
        self.zone.consume_intents()?;
        // The viewer's own fighter ticks as the zone's does (#1945): its steering is this walk's.
        self.zone.advance_fight(next)?;
        self.zone.drive_players()?;
        self.zone.schedule_platforms(next, false)?;
        self.zone.world.step().map_err(physics_error)?;
        self.zone.update_landings()?;
        self.zone
            .update_player(PLAYER, |player| player.jump_pending = false);
        self.zone.tick = next;
        self.zone.world.take_query_failure().map_err(physics_error)
    }

    /// Authored startup and active ticks for an ordinary aimed slash.
    #[must_use]
    pub fn directed_timing(&self) -> Option<(u16, u16)> {
        self.zone
            .content
            .timed_combat()
            .map(|timing| (timing.startup_ticks(), timing.active_ticks()))
    }

    /// Estimates ordinary contact against one projected wolf using the owning strike
    /// rules and predicted player body. Only current positions enter the query. A private
    /// server roll can still miss, crit or choose a different amount. `slice` is an aimed
    /// slash's active slice, or the ticks to a standing strike's contact, whose blade tests only
    /// the frames it passes that tick (#1618); `None` tests a standing strike's whole slash.
    #[must_use]
    pub fn solo_contact(
        &self,
        (attack, slice): (PredictedStrike, Option<u16>),
        facing: u16,
        wolf: &crate::EntitySnapshot,
        hand: Option<crate::ItemId>,
        weapon: [u16; 2],
        stance: crate::MeleeStance,
    ) -> Option<PredictedContact> {
        use crate::{StrikeVariant, WaterMode, WeaponFamily};
        // The projected creature's own template (its appearance), which must be a wolf's.
        let template = self
            .zone
            .content
            .creature_template(crate::CreatureTemplateId::new(wolf.appearance))
            .filter(|template| {
                template.family == crate::CreatureFamily::Wolf && template.prop().is_none()
            })?;
        let origin = self.zone.player_position(PLAYER).ok()?;
        let [x, y, z] = wolf.position;
        let hy = template.half_extents[1];
        // The wolf's volumes (#1539) where it is projected, turned to its projected facing, in
        // its stride when it moves: the zone's own rule for a body without a winding attack.
        let pose = if wolf.velocity[0] != 0 || wolf.velocity[2] != 0 {
            sim_combat::hurt::HurtPose::Move
        } else {
            sim_combat::hurt::HurtPose::Stand
        };
        let body = sim_combat::hurt::place(
            sim_combat::hurt::PoseBlend::at(sim_combat::hurt::BodyPlan::Wolf, pose),
            Vec3i::new(x, y - hy, z),
            wolf.facing,
            2 * hy,
        );
        let mut work = sim_combat::hurt::HurtWork::default();
        let feet = Vec3i::new(
            origin.x,
            origin.y - crate::PLAYER_HALF_EXTENTS_UNITS[1],
            origin.z,
        );
        let waters = self.zone.content.waters();
        if self.zone.player_water_mode(origin) != WaterMode::Dry
            || WaterMode::of_body(waters, [x, y - hy, z], 2 * hy) != WaterMode::Dry
        {
            return None;
        }
        let (weapon, contact_facing, witness) = match attack {
            PredictedStrike::Basic { aim } => {
                let profile = crate::shaped_strike(WeaponFamily::Sword, StrikeVariant::First, hand);
                // The zone's reach tolerance and aim magnetism (#1764), as it traces.
                let rules = self.zone.content.combat_rules();
                let trace = crate::combat::BasicTrace::new(
                    WeaponFamily::Sword,
                    StrikeVariant::First,
                    hand,
                    profile,
                )
                .with_tolerance(rules.reach_tolerance_units);
                let frames = slice.map_or(0..usize::MAX, |ticks| {
                    sim_combat::trace::tick_frames(
                        ticks,
                        crate::PendingStrike::countdown(WeaponFamily::Sword, StrikeVariant::First),
                    )
                });
                let turned = crate::combat::magnetized(
                    facing,
                    [x - feet.x, z - feet.z],
                    rules.magnetism_yaw,
                );
                let (contact_facing, witness) = trace
                    .contact(feet, facing, aim, &body, frames.clone(), &mut work)
                    .map(|witness| (facing, witness))
                    .or_else(|| {
                        let turned = turned?;
                        trace
                            .contact(feet, turned, aim, &body, frames, &mut work)
                            .map(|witness| (turned, witness))
                    })?;
                let [low, high] = sim_combat::melee::scaled_damage(weapon, profile.damage_percent);
                (
                    u32::midpoint(low.into(), high.into()),
                    contact_facing,
                    witness,
                )
            }
            PredictedStrike::Directed { aim } => {
                let sweep = match (self.directed_timing(), slice) {
                    (Some((startup, active)), Some(tick)) if tick < active => crate::Swing {
                        ability: crate::ability::ids::HEROIC_STRIKE,
                        facing,
                        aim,
                        elapsed: startup + tick + 1,
                        startup,
                        active,
                        struck: [None; crate::SWING_HITS],
                        rewind: 0,
                    }
                    .slice(tick),
                    (None, None) => crate::strike::Sweep::full(facing, aim),
                    _ => return None,
                };
                let witness = sweep.contact(feet, &body, &mut work)?;
                if !self
                    .zone
                    .sight_between([origin.x, origin.y, origin.z], wolf.position)
                {
                    return None;
                }
                let ability = crate::ability_by_id(crate::ability::ids::HEROIC_STRIKE)?;
                let damage = crate::casting::weapon_strike_damage(
                    u32::midpoint(weapon[0].into(), weapon[1].into()),
                    ability.effect,
                );
                (damage, facing, witness)
            }
        };
        let damage = crate::stance::scale(weapon, stance.damage_percent());
        let max = template.max_health(wolf.level);
        let health = (max * u32::from(wolf.health_percent) / 100).max(1);
        // Keep a living target visibly alive even when this estimate would be lethal.
        let staged = health.saturating_sub(damage).max(1);
        Some(PredictedContact {
            damage: u16::try_from(damage.min(health.saturating_sub(1))).unwrap_or(u16::MAX),
            health_percent: crate::unit::health_percent(staged, max).min(wolf.health_percent),
            geometry: crate::BladeContact::from_witness(
                Vec3i::new(x, y, z),
                contact_facing,
                witness,
            ),
        })
    }

    /// The tick the prediction stands at.
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.zone.tick
    }

    /// The predicted centre in exact units, and the facing.
    #[must_use]
    pub fn position(&self) -> Option<([f32; 3], u16)> {
        let (position, _) = self.zone.player_motion(PLAYER)?;
        let facing = self.zone.players.get(&PLAYER)?.facing;
        Some((position, facing))
    }

    /// The predicted body is off the ground after its last step: the landing state the zone's
    /// projection carries as [`crate::EntityFlags::airborne`] (#1527), for the predicted pose.
    #[must_use]
    pub fn airborne(&self) -> bool {
        self.zone
            .players
            .get(&PLAYER)
            .is_some_and(|player| player.landing.airborne)
    }
}
