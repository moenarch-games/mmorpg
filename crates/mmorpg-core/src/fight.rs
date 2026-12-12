//! The fresh fighting rules (#1896, Atlas 5.2.i1896 and following): how a press becomes a move.
//!
//! A zone whose content binds the rules ([`crate::ZoneContent::with_fight_rules`], the combat
//! sandbox for now) answers [`crate::ZoneCommand::Fight`]; every other zone refuses it and keeps
//! the earlier rules until the one switch. The rules are data ([`crate::FightRules`],
//! `content/fight/`); this module is their driver:
//!
//! - **No enemy is selected** (5.2.i1896-2). Every input carries the [`FightAim`] the reticle
//!   points along, measured from the fighter's own launch point. A move lands on what it
//!   physically reaches and can see.
//! - **Aim help belongs to the move** (5.2.i1896-3): an exact move flies to the first thing on
//!   the aim line; a magnet move bends at release to the hostile unit nearest that line inside
//!   the magnet cone and leads its movement, then flies straight, so a unit that turns still
//!   dodges ([`ZoneSimulation::fight_pick`]).
//! - **The weapon gives the basic moves** (5.2.i1896-4). A melee family's press is the strike
//!   table's basic strike as before (chain, running, jumping; `crate::melee`). A ranged family
//!   looses its chain's next move at once, or its own move while running forward, backing off
//!   or in the air. Holding the secondary input charges; the release strikes with the tier the
//!   hold reached.
//! - **Build and spend** (5.2.i1896-5): no cast bars and no global cooldown. A basic or charged
//!   hit fills the class bar ([`ZoneSimulation::fight_hit`]); the class's four slots spend it.
//! - **The opening** (5.2.i1896-6): a class ability may be pressed mid-chain and cuts short a
//!   basic hit's recovery; a chain finisher or charged hit that lands opens a short window in
//!   which the next class ability is its stronger version.
//!
//! What an effect does stays the catalogue's and the shared executors' (`crate::casting`,
//! `crate::projectile`): this module chooses the move, aims it and paces it. [`FightState`] is
//! canonical player state, so a sandbox replay continues mid-chain exactly.

use crate::content::fight::{AimHelp, FightRules, Move, SLOTS};
use crate::entity::{EntityRef, entity_of};
use crate::zone::PlayerState;
use crate::{
    Ability, AbilityEffect, AbilityId, AbilityRange, AuraKind, ErrorCode, PlayerId, StrikeVariant,
    ZoneError, ZoneEvent, ZoneSimulation,
};

/// The steepest aim up or down, in yaw units: just short of straight up.
pub const MAX_AIM_PITCH: i16 = 15_000;
/// The longest a charge counts, in ticks (ten seconds): a longer hold strikes as this one.
pub const MAX_CHARGE_TICKS: u16 = 600;
/// A unit whose aim point lies this close to the aim line (units) is on it.
const ON_LINE_UNITS: f32 = 60.0;
/// A leap lands at least this far away, in units.
const MIN_LEAP_UNITS: i32 = 150;
/// How far below a point in the air its ground is looked for, in units.
const GROUND_PROBE_UNITS: f32 = 3_000.0;
/// A fighter backs off from this horizontal speed (2.25 m/s), in subunits per tick.
const BACKING_SPEED_SUBUNITS_PER_TICK: i64 = crate::subunits_per_tick(225) as i64;

/// Where the reticle points, as seen from the fighter's launch point: the heading and the
/// pitch above the horizon (yaw units, positive up).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FightAim {
    pub yaw: u16,
    pub pitch: i16,
}

impl FightAim {
    /// The unit vector the aim points along, in units (X, up, Z).
    #[must_use]
    pub fn direction(self) -> [f32; 3] {
        let (x, z) = crate::trig::direction(self.yaw);
        #[allow(clippy::cast_precision_loss)]
        let unit = |value: i32| value as f32 / crate::trig::TRIG_ONE as f32;
        let pitch = f32::from(self.pitch.clamp(-MAX_AIM_PITCH, MAX_AIM_PITCH))
            * (core::f32::consts::TAU / 65_536.0);
        let (rise, level) = (libm::sinf(pitch), libm::cosf(pitch));
        [unit(x) * level, rise, unit(z) * level]
    }
}

/// One fighting input (Atlas 5.2.i1896-11).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FightInput {
    /// The basic attack pressed: the weapon's next basic move.
    Basic,
    /// The secondary input pressed: the weapon's charge begins.
    Hold,
    /// The secondary input released: the charge strikes.
    Release,
    /// The charge is dropped without a strike.
    Cancel,
    /// A class ability slot pressed, `0..SLOTS`.
    Ability(u8),
}

impl FightInput {
    /// Wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Basic => 0,
            Self::Hold => 1,
            Self::Release => 2,
            Self::Cancel => 3,
            Self::Ability(slot) => 4 + slot,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Basic),
            1 => Some(Self::Hold),
            2 => Some(Self::Release),
            3 => Some(Self::Cancel),
            slot if (slot as usize) < 4 + SLOTS => Some(Self::Ability(slot - 4)),
            _ => None,
        }
    }
}

/// A fighter's pacing under the fresh rules; all zero at rest.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FightState {
    /// Ticks until the next ranged basic move may begin.
    pub recovery: u16,
    /// Ticks until the next move of any kind may begin: a class ability or charged move holds
    /// what follows back this long.
    pub lock: u16,
    /// The ranged chain's next move, `0..3`, and the ticks left to continue it.
    pub chain: u8,
    pub chain_window: u16,
    /// Ticks the secondary input has been held, from 1; 0 when it is not held.
    pub charge: u16,
    /// Ticks left of the opening that empowers the next class ability.
    pub opening: u16,
}

impl FightState {
    /// Whether nothing runs: what a fighter at rest, and every player outside the fresh rules,
    /// carries.
    #[must_use]
    pub const fn is_quiet(self) -> bool {
        self.recovery == 0
            && self.lock == 0
            && self.chain == 0
            && self.chain_window == 0
            && self.charge == 0
            && self.opening == 0
    }

    /// Whether a recovered state is reachable.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.chain < 3
            && (self.chain == 0 || self.chain_window > 0)
            && self.charge <= MAX_CHARGE_TICKS
    }
}

/// What the zone did with a queued fighting input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FightStep {
    /// Resolved or refused: it leaves the queue.
    Done,
    /// It waits for a strike, a recovery or a roll to end.
    Wait,
}

/// One class slot as a fighter's bar shows it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FightSlotView {
    pub ability: AbilityId,
    /// What an opening turns it into.
    pub empowered: Option<AbilityId>,
    /// Class bar it spends.
    pub cost: u16,
    /// Ticks of cooldown left, of `cooldown_total`.
    pub cooldown: u16,
    pub cooldown_total: u16,
    /// Placed on the ground where the reticle points.
    pub placed: bool,
}

/// A fighter's own view of the fresh rules: what its bar and reticle show. Read from the zone by
/// the browser's local host for now; it joins the player projection at the switch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FightView {
    /// Whether the weapon in hand looses moves, rather than striking.
    pub ranged: bool,
    /// The chain's next move, `0..3`.
    pub chain: u8,
    /// Ticks the charge has been held, and the hold each tier needs with the move it looses.
    pub charge: u16,
    pub tiers: Vec<(u16, AbilityId)>,
    /// Ticks left of the opening, of `opening_total`.
    pub opening: u16,
    pub opening_total: u16,
    /// The class bar and its maximum.
    pub bar: [u16; 2],
    /// The class's slots; empty for a class without a kit yet.
    pub slots: Vec<FightSlotView>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn along(from: [f32; 3], direction: [f32; 3], distance: f32) -> [f32; 3] {
    [
        from[0] + direction[0] * distance,
        from[1] + direction[1] * distance,
        from[2] + direction[2] * distance,
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    libm::sqrtf(dot(a, a))
}

/// `delta` turned by `yaw` units about the vertical axis, toward the right for a positive turn.
fn turned(delta: [f32; 3], yaw: i32) -> [f32; 3] {
    #[allow(clippy::cast_precision_loss)]
    let angle = yaw as f32 * (core::f32::consts::TAU / 65_536.0);
    let (sin, cos) = (libm::sinf(angle), libm::cosf(angle));
    [
        delta[0] * cos - delta[2] * sin,
        delta[1],
        delta[0] * sin + delta[2] * cos,
    ]
}

/// The class bar `percent` of its maximum is, at least 1 for a positive percent.
fn bar_share(max: u16, percent: u16) -> u16 {
    let share = u32::from(max) * u32::from(percent) / 100;
    u16::try_from(share)
        .unwrap_or(u16::MAX)
        .max(u16::from(percent > 0))
}

fn stunned(player: &PlayerState) -> bool {
    crate::aura::has_kind(&player.auras, AuraKind::Stun)
}

impl ZoneSimulation {
    fn fight_refuse(&mut self, player_id: PlayerId, code: ErrorCode) -> FightStep {
        self.notify(player_id, ZoneEvent::Error { code, target: None });
        FightStep::Done
    }

    /// Step 1's fighting inputs: resolves, refuses or holds one queued [`FightInput`].
    pub(crate) fn fight_input(
        &mut self,
        player_id: PlayerId,
        input: FightInput,
        aim: FightAim,
        now: u64,
    ) -> Result<FightStep, ZoneError> {
        let Some(rules) = self.content.fight_rules() else {
            return Ok(self.fight_refuse(player_id, ErrorCode::NotReady));
        };
        let Some(player) = self.players.get(&player_id) else {
            return Ok(FightStep::Done);
        };
        if input == FightInput::Cancel {
            self.update_player(player_id, |player| player.fight.charge = 0);
            return Ok(FightStep::Done);
        }
        if !player.is_alive() {
            return Ok(self.fight_refuse(player_id, ErrorCode::YouAreDead));
        }
        // A stun, a stagger or a fall (#1627) refuses the press and drops a charge.
        if stunned(player) || self.held(EntityRef::Player(player_id)) {
            self.update_player(player_id, |player| player.fight.charge = 0);
            return Ok(self.fight_refuse(player_id, ErrorCode::Stunned));
        }
        match input {
            FightInput::Basic => self.fight_basic(player_id, rules, aim, now),
            FightInput::Hold => {
                let family = crate::melee::weapon_family(player);
                if rules
                    .weapon(family)
                    .is_some_and(|weapon| !weapon.charged.is_empty())
                {
                    self.update_player(player_id, |player| {
                        player.fight.charge = 1;
                        player.weapon_drawn = true;
                        player.sitting = crate::Sitting::No;
                    });
                }
                Ok(FightStep::Done)
            }
            FightInput::Release => self.fight_release(player_id, rules, aim, now),
            FightInput::Ability(slot) => self.fight_ability(player_id, rules, slot, aim, now),
            FightInput::Cancel => Ok(FightStep::Done),
        }
    }

    /// Whether the fighter is busy with something a new move waits out: a roll, a basic strike
    /// winding up, or the short hold after a class ability or charged move.
    fn fight_busy(player: &PlayerState) -> bool {
        player.roll.rolling().is_some() || player.melee.pending.is_some() || player.fight.lock > 0
    }

    fn fight_face(&mut self, player_id: PlayerId, aim: FightAim) {
        self.update_player(player_id, |player| {
            player.facing = aim.yaw;
            player.weapon_drawn = true;
            player.sitting = crate::Sitting::No;
        });
    }

    /// Whether the fighter backs away from where it faces, at a walk or faster.
    fn backs_off(&self, player_id: PlayerId, state: &PlayerState) -> Result<bool, ZoneError> {
        if state.forward.get() >= 0 {
            return Ok(false);
        }
        let velocity = self.player_body(player_id)?.velocity();
        let (vx, vz) = (i64::from(velocity.x), i64::from(velocity.z));
        let (dx, dz) = crate::trig::direction(state.facing);
        let against = -(vx * i64::from(dx) + vz * i64::from(dz));
        Ok(against >= BACKING_SPEED_SUBUNITS_PER_TICK * i64::from(crate::trig::TRIG_ONE))
    }

    /// The basic attack: a melee family's press begins the strike table's next strike, as a
    /// swing does; a ranged family looses its next move at once.
    fn fight_basic(
        &mut self,
        player_id: PlayerId,
        rules: &'static FightRules,
        aim: FightAim,
        now: u64,
    ) -> Result<FightStep, ZoneError> {
        let Some(player) = self.players.get(&player_id) else {
            return Ok(FightStep::Done);
        };
        // A press while the charge is held does nothing.
        if player.fight.charge > 0 {
            return Ok(FightStep::Done);
        }
        let family = crate::melee::weapon_family(player);
        let Some(ranged) = rules.weapon(family).and_then(|weapon| weapon.ranged) else {
            if player.fight.lock > 0 {
                return Ok(FightStep::Wait);
            }
            // The strike begins once the swing timer allows, as a swing's does.
            let pitch = sim_combat::trace::clamp_aim(aim.pitch);
            self.fight_face(player_id, aim);
            self.update_player(player_id, |player| {
                player.swing_queued = true;
                player.swing_aim = Some(pitch);
            });
            return Ok(FightStep::Done);
        };
        if Self::fight_busy(player) || player.fight.recovery > 0 {
            return Ok(FightStep::Wait);
        }
        let airborne = player.landing.airborne && !player.swimming;
        let step = if player.fight.chain_window > 0 {
            usize::from(player.fight.chain.min(2))
        } else {
            0
        };
        let by_movement = if airborne {
            ranged.airborne
        } else if self.runs_forward(player_id, player)? {
            ranged.running
        } else if self.backs_off(player_id, player)? {
            ranged.backing
        } else {
            None
        };
        let (loosed, next) = match by_movement {
            Some(loosed) => (loosed, 0),
            None => (ranged.chain[step], (step as u8 + 1) % 3),
        };
        let auras_recovery = crate::aura::hasted_swing(loosed.recovery, &player.auras).max(1);
        self.fight_face(player_id, aim);
        self.fight_loose(player_id, rules, loosed, aim, now)?;
        let window = rules.chain_window;
        self.update_player(player_id, |player| {
            player.fight.recovery = auras_recovery;
            player.fight.chain = next;
            player.fight.chain_window = if next > 0 {
                auras_recovery.saturating_add(window)
            } else {
                0
            };
        });
        Ok(FightStep::Done)
    }

    /// The charge released: the tier the hold reached strikes along `aim`.
    fn fight_release(
        &mut self,
        player_id: PlayerId,
        rules: &'static FightRules,
        aim: FightAim,
        now: u64,
    ) -> Result<FightStep, ZoneError> {
        let Some(player) = self.players.get(&player_id) else {
            return Ok(FightStep::Done);
        };
        let held = player.fight.charge;
        if held == 0 {
            return Ok(FightStep::Done);
        }
        if Self::fight_busy(player) {
            return Ok(FightStep::Wait);
        }
        let family = crate::melee::weapon_family(player);
        let tier = rules.weapon(family).and_then(|weapon| {
            weapon
                .charged
                .iter()
                .rev()
                .find(|&&(hold, _)| held > hold)
                .map(|&(_, strike)| strike)
        });
        self.update_player(player_id, |player| player.fight.charge = 0);
        let Some(strike) = tier else {
            return Ok(FightStep::Done);
        };
        self.fight_face(player_id, aim);
        if self.fight_loose(player_id, rules, strike, aim, now)? {
            let lock = rules.ability_recovery;
            self.update_player(player_id, |player| {
                player.fight.recovery = strike.recovery;
                player.fight.lock = lock;
                player.swing_queued = false;
            });
        }
        Ok(FightStep::Done)
    }

    /// A class ability slot: it waits out a strike's wind-up, cuts short the recovery of a
    /// basic hit, spends the class bar, and in an opening is its stronger version.
    fn fight_ability(
        &mut self,
        player_id: PlayerId,
        rules: &'static FightRules,
        slot: u8,
        aim: FightAim,
        now: u64,
    ) -> Result<FightStep, ZoneError> {
        let Some(player) = self.players.get(&player_id) else {
            return Ok(FightStep::Done);
        };
        let Some(choice) = player.class else {
            return Ok(self.fight_refuse(player_id, ErrorCode::NoClass));
        };
        let Some(slot) = rules
            .class(choice.class)
            .and_then(|kit| kit.slots.get(usize::from(slot)))
            .copied()
        else {
            return Ok(self.fight_refuse(player_id, ErrorCode::NotLearned));
        };
        if player.fight.charge > 0 {
            return Ok(FightStep::Done);
        }
        if Self::fight_busy(player) {
            return Ok(FightStep::Wait);
        }
        if player
            .cooldowns
            .iter()
            .any(|cooldown| cooldown.ability == slot.ability)
        {
            return Ok(self.fight_refuse(player_id, ErrorCode::NotReady));
        }
        let kind = choice.class.resource();
        let cost = bar_share(kind.max(player.level), slot.cost);
        if player.resource.value < cost {
            return Ok(self.fight_refuse(player_id, ErrorCode::NotEnoughResource));
        }
        let empowered = slot.empowered.filter(|_| player.fight.opening > 0);
        let Some(ability) = crate::ability_by_id(empowered.unwrap_or(slot.ability)) else {
            return Ok(self.fight_refuse(player_id, ErrorCode::NotLearned));
        };
        self.fight_face(player_id, aim);
        let cast = Cast {
            help: slot.aim,
            placed: slot.placed,
            shots: 1,
            spread: 0,
        };
        if let Some(code) = self.fight_cast(player_id, rules, ability, cast, aim, now)? {
            return Ok(self.fight_refuse(player_id, code));
        }
        let lock = rules.ability_recovery;
        self.update_player(player_id, |player| {
            player.resource.spend(kind, cost);
            if slot.cooldown > 0 {
                let cooldown = crate::Cooldown {
                    ability: slot.ability,
                    remaining: slot.cooldown,
                };
                match player
                    .cooldowns
                    .binary_search_by_key(&slot.ability, |cooldown| cooldown.ability)
                {
                    Ok(index) => player.cooldowns[index] = cooldown,
                    Err(index) => player.cooldowns.insert(index, cooldown),
                }
            }
            if empowered.is_some() {
                player.fight.opening = 0;
            }
            // The rest of a basic hit's recovery is cut short; the chain keeps its place.
            player.swing_timer = 0;
            player.swing_queued = false;
            player.fight.recovery = lock;
            player.fight.lock = lock;
        });
        Ok(FightStep::Done)
    }

    /// Looses weapon move `loosed`; `false` when it could not go (a melee move with nobody in
    /// reach), which the fighter is told.
    fn fight_loose(
        &mut self,
        player_id: PlayerId,
        rules: &'static FightRules,
        loosed: Move,
        aim: FightAim,
        now: u64,
    ) -> Result<bool, ZoneError> {
        let Some(ability) = crate::ability_by_id(loosed.ability) else {
            return Ok(false);
        };
        let cast = Cast {
            help: loosed.aim,
            placed: false,
            shots: loosed.shots,
            spread: loosed.spread,
        };
        match self.fight_cast(player_id, rules, ability, cast, aim, now)? {
            None => Ok(true),
            Some(code) => {
                self.fight_refuse(player_id, code);
                Ok(false)
            }
        }
    }

    /// Resolves `ability` along `aim` at once: a projectile leaves for where the aim (and its
    /// help) points, a placed ability lands on the ground there, a blast bursts on the aim
    /// line's end, a melee ability lands on the unit in reach ahead, and everything else
    /// resolves round the fighter. `Some(code)` refuses it before anything happened.
    fn fight_cast(
        &mut self,
        player_id: PlayerId,
        rules: &'static FightRules,
        ability: &'static Ability,
        cast: Cast,
        aim: FightAim,
        now: u64,
    ) -> Result<Option<ErrorCode>, ZoneError> {
        let source = EntityRef::Player(player_id);
        let range = ability
            .range
            .reach()
            .map_or(rules.range, |reach| reach.min(rules.range));
        let used = |target| ZoneEvent::AbilityUsed {
            source,
            target,
            ability: ability.id,
        };
        if let Some(kind) = ability.projectile {
            let from = self.shot_origin(source, kind)?;
            let to = if cast.placed {
                self.fight_ground(player_id, from, aim, range)
            } else {
                self.fight_target(player_id, rules, cast.help, aim, from, range, kind.speed())
            };
            self.notify_units([Some(source), None], used(None));
            let delta = sub(to, from);
            for shot in 0..i32::from(cast.shots.max(1)) {
                let turn =
                    (2 * shot - (i32::from(cast.shots.max(1)) - 1)) * i32::from(cast.spread) / 2;
                let delta = turned(delta, turn);
                self.shoot_toward(source, kind, ability.id, from, along(from, delta, 1.0))?;
            }
            return Ok(None);
        }
        match ability.effect {
            AbilityEffect::Leap { distance, .. } => {
                if !self.can_be_force_moved(source) {
                    return Ok(Some(ErrorCode::MovementImmune));
                }
                if !self.leap_can_start(player_id)? {
                    return Ok(Some(ErrorCode::NoLanding));
                }
                let from = self.launch_point(source)?;
                let to = self.fight_ground(player_id, from, aim, distance.min(rules.range));
                #[allow(clippy::cast_possible_truncation)]
                let reach = (libm::hypotf(to[0] - from[0], to[2] - from[2]).round() as i32)
                    .clamp(MIN_LEAP_UNITS.min(distance), distance);
                self.notify_units([Some(source), None], used(None));
                self.leap(source, aim.yaw, reach, ability.id)?;
                Ok(None)
            }
            AbilityEffect::Blink { distance } => {
                if self.blink_destination(player_id, distance)?.is_none() {
                    return Ok(Some(ErrorCode::NoLanding));
                }
                self.notify_units([Some(source), None], used(None));
                self.apply_player_effect(player_id, ability, None, now)?;
                Ok(None)
            }
            // A burst where the reticle points: round the unit on the aim line (its combos scale
            // the whole burst), else on the point the line ends at.
            AbilityEffect::Blast { .. } => {
                let from = self.launch_point(source)?;
                let (to, unit) = if cast.placed {
                    (self.fight_ground(player_id, from, aim, range), None)
                } else {
                    #[allow(clippy::cast_precision_loss)]
                    self.fight_ray(player_id, from, aim.direction(), range as f32)
                };
                self.notify_units([Some(source), unit], used(unit));
                match unit {
                    Some(unit) => self.apply_player_effect(player_id, ability, Some(unit), now)?,
                    None => {
                        self.player_burst(player_id, ability, crate::physics::to_units(to), now)?;
                    }
                }
                Ok(None)
            }
            _ => match ability.range {
                AbilityRange::Melee | AbilityRange::Units(_) => {
                    let Some(target) = self.aimed_unit(player_id, ability, aim.yaw, None)? else {
                        return Ok(Some(ErrorCode::NoTarget));
                    };
                    self.notify_units([Some(source), Some(target)], used(Some(target)));
                    self.apply_player_effect(player_id, ability, Some(target), now)?;
                    Ok(None)
                }
                AbilityRange::SelfCentred | AbilityRange::Friendly(_) => {
                    self.notify_units([Some(source), None], used(None));
                    self.apply_player_effect(player_id, ability, None, now)?;
                    Ok(None)
                }
            },
        }
    }

    /// The hostile unit a helped aim picks (Atlas 5.2.i1896-3): the attackable unit in sight
    /// within `range` of `from` whose aim point lies nearest the aim line, inside the help's
    /// cone or on the line itself; ties go to the nearer unit, then in `EntityRef` order.
    /// `None` for an exact aim, or with nobody in the cone.
    pub(crate) fn fight_pick(
        &self,
        player_id: PlayerId,
        rules: &FightRules,
        help: AimHelp,
        aim: FightAim,
        from: [f32; 3],
        range: i32,
    ) -> Option<EntityRef> {
        let cone = match help {
            AimHelp::Exact => return None,
            AimHelp::Magnet => rules.magnet,
            AimHelp::Sticky => rules.sticky,
        };
        let cosine = libm::cosf(f32::from(cone) * (core::f32::consts::TAU / 65_536.0));
        let direction = aim.direction();
        #[allow(clippy::cast_precision_loss)]
        let reach = range as f32;
        let origin = crate::physics::to_units(from);
        // (cosine off the line, distance, unit) of the best so far.
        let mut best: Option<(f32, f32, EntityRef)> = None;
        for unit in self.interest.near(origin[0], origin[2], range) {
            if unit == EntityRef::Player(player_id) || !self.attackable_by_player(player_id, unit) {
                continue;
            }
            let Some(at) = self.unit_aim(unit) else {
                continue;
            };
            let delta = sub(at, from);
            let distance = length(delta);
            if distance > reach {
                continue;
            }
            let ahead = dot(delta, direction);
            let off = if distance > 0.0 {
                ahead / distance
            } else {
                1.0
            };
            let beside = libm::sqrtf((distance * distance - ahead * ahead).max(0.0));
            if ahead < 0.0 || (off < cosine && beside > ON_LINE_UNITS) {
                continue;
            }
            if !self.sight_between(origin, crate::physics::to_units(at)) {
                continue;
            }
            if best.is_none_or(|(best_off, best_distance, _)| {
                off > best_off || (off == best_off && distance < best_distance)
            }) {
                best = Some((off, distance, unit));
            }
        }
        best.map(|(_, _, unit)| unit)
    }

    /// Where a shot at `speed` (units a tick) is loosed toward: a helped aim's unit where it
    /// will be when the shot arrives, else the end of the exact aim line.
    #[allow(clippy::too_many_arguments)]
    fn fight_target(
        &self,
        player_id: PlayerId,
        rules: &FightRules,
        help: AimHelp,
        aim: FightAim,
        from: [f32; 3],
        range: i32,
        speed: f32,
    ) -> [f32; 3] {
        if let Some(unit) = self.fight_pick(player_id, rules, help, aim, from, range)
            && let Some(at) = self.unit_aim(unit)
        {
            // Lead its walk over the shot's flight; its rise and fall are not led.
            let velocity =
                self.world
                    .body(crate::entity::body_id(unit))
                    .map_or([0.0, 0.0], |body| {
                        let velocity = body.velocity();
                        #[allow(clippy::cast_precision_loss)]
                        let units = |subunits: i32| {
                            subunits as f32 / crate::physics::SUBUNITS_PER_UNIT as f32
                        };
                        [units(velocity.x), units(velocity.z)]
                    });
            let ticks = length(sub(at, from)) / speed.max(1.0);
            return [
                at[0] + velocity[0] * ticks,
                at[1],
                at[2] + velocity[1] * ticks,
            ];
        }
        #[allow(clippy::cast_precision_loss)]
        self.fight_ray(player_id, from, aim.direction(), range as f32)
            .0
    }

    /// The end of the aim line from `from` along `direction`: the first hostile unit on it (its
    /// point on the line), else the first solid thing, else the line's `reach`.
    fn fight_ray(
        &self,
        player_id: PlayerId,
        from: [f32; 3],
        direction: [f32; 3],
        reach: f32,
    ) -> ([f32; 3], Option<EntityRef>) {
        let owner = EntityRef::Player(player_id);
        let segment = [
            direction[0] * reach,
            direction[1] * reach,
            direction[2] * reach,
        ];
        let solid = self.world.cast_ray(from, segment, |body| {
            entity_of(body).is_none() && self.projectile_meets(owner, body)
        });
        let limit = solid.map_or(reach, |hit| hit.fraction * reach);
        let middle = crate::physics::to_units(along(from, direction, limit / 2.0));
        #[allow(clippy::cast_possible_truncation)]
        let radius = (limit / 2.0 + ON_LINE_UNITS).ceil() as i32;
        let mut first: Option<(f32, EntityRef)> = None;
        for unit in self.interest.near(middle[0], middle[2], radius) {
            if unit == owner || !self.attackable_by_player(player_id, unit) {
                continue;
            }
            let Some(at) = self.unit_aim(unit) else {
                continue;
            };
            let delta = sub(at, from);
            let ahead = dot(delta, direction);
            let beside = libm::sqrtf((dot(delta, delta) - ahead * ahead).max(0.0));
            if ahead <= 0.0 || ahead > limit || beside > ON_LINE_UNITS {
                continue;
            }
            if first.is_none_or(|(nearest, _)| ahead < nearest) {
                first = Some((ahead, unit));
            }
        }
        match first {
            Some((ahead, unit)) => (along(from, direction, ahead), Some(unit)),
            None => (along(from, direction, limit), None),
        }
    }

    /// The ground a placed move lands on: where the aim line from `from` first meets something
    /// solid within `range`, else the ground below the line's end.
    fn fight_ground(
        &self,
        player_id: PlayerId,
        from: [f32; 3],
        aim: FightAim,
        range: i32,
    ) -> [f32; 3] {
        let owner = EntityRef::Player(player_id);
        let direction = aim.direction();
        // The reach is measured along the ground, so a level aim still lands `range` away.
        let level = libm::hypotf(direction[0], direction[2]).max(0.05);
        #[allow(clippy::cast_precision_loss)]
        let reach = range as f32 / level;
        let solid = |from: [f32; 3], segment: [f32; 3]| {
            self.world.cast_ray(from, segment, |body| {
                entity_of(body).is_none() && self.projectile_meets(owner, body)
            })
        };
        let segment = [
            direction[0] * reach,
            direction[1] * reach,
            direction[2] * reach,
        ];
        if let Some(hit) = solid(from, segment) {
            return along(from, direction, hit.fraction * reach);
        }
        let end = along(from, direction, reach);
        match solid(end, [0.0, -GROUND_PROBE_UNITS, 0.0]) {
            Some(hit) => [end[0], end[1] - hit.fraction * GROUND_PROBE_UNITS, end[2]],
            None => end,
        }
    }

    /// A hit `attacker` dealt under the fresh rules (Atlas 5.2.i1896-5, 5.2.i1896-6): a basic
    /// strike or a weapon move's hit fills the class bar, and a chain finisher's or an opening
    /// move's leaves the opening. A class ability's hit gives neither.
    pub(crate) fn fight_hit(&mut self, attacker: PlayerId) {
        let Some(rules) = self.content.fight_rules() else {
            return;
        };
        let opens = match (self.resolving_ability, self.resolving_strike) {
            (Some((EntityRef::Player(id), ability)), _) if id == attacker => {
                match rules.weapon_move(ability) {
                    Some(loosed) => loosed.opens,
                    None => return,
                }
            }
            (Some(_), _) | (None, None) => return,
            (None, Some(variant)) => variant == StrikeVariant::Finisher,
        };
        let percent = if opens {
            rules.opening_gain_percent
        } else {
            rules.gain_percent
        };
        let opening = rules.opening;
        self.update_player(attacker, |player| {
            if let Some(choice) = player.class {
                let kind = choice.class.resource();
                let gain = bar_share(kind.max(player.level), percent);
                player.resource.gain(kind, player.level, gain);
            }
            if opens {
                player.fight.opening = opening;
            }
        });
    }

    /// One tick of every fighter's pacing: recoveries and the opening run down, a chain whose
    /// window closed starts over, and a held charge grows until death or a roll drops it.
    pub(crate) fn advance_fight(&mut self) {
        if self.content.fight_rules().is_none() {
            return;
        }
        for player in self.players.values_mut() {
            let rolling = player.roll.rolling().is_some();
            let alive = player.is_alive();
            let fight = &mut player.fight;
            fight.recovery = fight.recovery.saturating_sub(1);
            fight.lock = fight.lock.saturating_sub(1);
            fight.opening = fight.opening.saturating_sub(1);
            if fight.chain_window > 0 {
                fight.chain_window -= 1;
            }
            if fight.chain_window == 0 {
                fight.chain = 0;
            }
            if fight.charge > 0 {
                fight.charge = if alive && !rolling {
                    fight.charge.saturating_add(1).min(MAX_CHARGE_TICKS)
                } else {
                    0
                };
            }
        }
    }

    /// A fighter's own view of the fresh rules; `None` outside them or for a player not here.
    #[must_use]
    pub fn fight_view(&self, player_id: PlayerId) -> Option<FightView> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        let weapon = rules.weapon(crate::melee::weapon_family(player));
        let ranged = weapon.is_some_and(|weapon| weapon.ranged.is_some());
        let class = player.class.map(|choice| choice.class);
        let max = class.map_or(0, |class| class.resource().max(player.level));
        let slots = class
            .and_then(|class| rules.class(class))
            .map(|kit| {
                kit.slots
                    .iter()
                    .map(|slot| FightSlotView {
                        ability: slot.ability,
                        empowered: slot.empowered,
                        cost: bar_share(max, slot.cost),
                        cooldown: player
                            .cooldowns
                            .iter()
                            .find(|cooldown| cooldown.ability == slot.ability)
                            .map_or(0, |cooldown| cooldown.remaining),
                        cooldown_total: slot.cooldown,
                        placed: slot.placed,
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(FightView {
            ranged,
            chain: if ranged {
                player.fight.chain
            } else {
                crate::action::basic_chain_step(player)
            },
            charge: player.fight.charge,
            tiers: weapon.map_or_else(Vec::new, |weapon| {
                weapon
                    .charged
                    .iter()
                    .map(|&(hold, strike)| (hold, strike.ability))
                    .collect()
            }),
            opening: player.fight.opening,
            opening_total: rules.opening,
            bar: [player.resource.value, max],
            slots,
        })
    }

    /// The aim a fighter's client sends for its centred reticle: the camera looks from `eye`
    /// toward `toward` (units), and the aim is where that line ends (the first hostile unit or
    /// solid thing beyond the fighter, else the line's reach) as seen from the fighter's own
    /// launch point. A client-side aid: the zone trusts no aim further than its own rules do.
    /// `None` outside the fresh rules or for a player not here.
    #[must_use]
    pub fn fight_reticle(
        &self,
        player_id: PlayerId,
        eye: [f32; 3],
        toward: [f32; 3],
    ) -> Option<FightAim> {
        let rules = self.content.fight_rules()?;
        let from = self.launch_point(EntityRef::Player(player_id)).ok()?;
        let look = sub(toward, eye);
        let span = length(look);
        if span <= 0.0 {
            return None;
        }
        let direction = [look[0] / span, look[1] / span, look[2] / span];
        // The line starts level with the fighter, so nothing between camera and fighter counts.
        let behind = dot(sub(from, eye), direction).max(0.0);
        let start = along(eye, direction, behind);
        #[allow(clippy::cast_precision_loss)]
        let (end, _) = self.fight_ray(player_id, start, direction, rules.range as f32);
        let delta = sub(end, from);
        let level = libm::hypotf(delta[0], delta[2]);
        if level <= 0.0 && delta[1] == 0.0 {
            return None;
        }
        let turn = |radians: f32| (radians * (65_536.0 / core::f32::consts::TAU)).round();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let yaw = (turn(libm::atan2f(delta[0], delta[2])) as i32).rem_euclid(65_536) as u16;
        #[allow(clippy::cast_possible_truncation)]
        let pitch = (turn(libm::atan2f(delta[1], level)) as i32)
            .clamp(i32::from(-MAX_AIM_PITCH), i32::from(MAX_AIM_PITCH)) as i16;
        Some(FightAim { yaw, pitch })
    }

    /// What `input` would aim at along `aim` right now, for the fighter's reticle: the unit a
    /// helped aim picks, and for a placed slot the ground point with its effect's radius
    /// (units). `None` outside the fresh rules.
    #[must_use]
    pub fn fight_aim_preview(
        &self,
        player_id: PlayerId,
        input: FightInput,
        aim: FightAim,
    ) -> Option<FightAimPreview> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        let source = EntityRef::Player(player_id);
        let weapon = rules.weapon(crate::melee::weapon_family(player));
        let (ability, help, placed) = match input {
            FightInput::Basic => {
                let ranged = weapon.and_then(|weapon| weapon.ranged)?;
                let loosed = ranged.chain[usize::from(player.fight.chain.min(2))];
                (loosed.ability, loosed.aim, false)
            }
            FightInput::Hold | FightInput::Release => {
                let &(_, strike) = weapon?.charged.last()?;
                (strike.ability, strike.aim, false)
            }
            FightInput::Ability(slot) => {
                let kit = rules.class(player.class?.class)?;
                let slot = kit.slots.get(usize::from(slot))?;
                (slot.ability, slot.aim, slot.placed)
            }
            FightInput::Cancel => return None,
        };
        let ability = crate::ability_by_id(ability)?;
        let range = ability
            .range
            .reach()
            .map_or(rules.range, |reach| reach.min(rules.range));
        let from = match ability.projectile {
            Some(kind) => self.shot_origin(source, kind).ok()?,
            None => self.launch_point(source).ok()?,
        };
        if placed {
            let reach = match ability.effect {
                AbilityEffect::Leap { distance, .. } => distance.min(rules.range),
                _ => range,
            };
            let radius = match ability.effect {
                AbilityEffect::Leap { radius, .. } | AbilityEffect::Blast { radius, .. } => radius,
                _ => 0,
            };
            let ground = self.fight_ground(player_id, from, aim, reach);
            return Some(FightAimPreview {
                unit: None,
                ground: Some((crate::physics::to_units(ground), radius)),
            });
        }
        Some(FightAimPreview {
            unit: self.fight_pick(player_id, rules, help, aim, from, range),
            ground: None,
        })
    }
}

/// What a fighting input would aim at right now: the unit a helped aim picks, and for a placed
/// slot the ground point with its effect's radius, in units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FightAimPreview {
    pub unit: Option<EntityRef>,
    pub ground: Option<([i32; 3], i32)>,
}

/// How one ability is loosed: its aim help, whether it is placed on the ground, and how many
/// times it leaves at once, fanned `spread` yaw units apart.
#[derive(Clone, Copy)]
struct Cast {
    help: AimHelp,
    placed: bool,
    shots: u8,
    spread: u16,
}
