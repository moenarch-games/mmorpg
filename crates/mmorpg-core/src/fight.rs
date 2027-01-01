//! The one adapter between the fresh fight rules and the zone (#1904, Atlas 5.2.i1896).
//!
//! `sim-fight` holds one fighter's complete fight rules: its skeleton, its motions, what a press
//! does and what its limb touches. It knows nothing of the game. This module plugs it into a zone
//! whose content binds the rules ([`crate::ZoneContent::with_fight_rules`]). Greyhaven, the
//! Redbrand Depths and training share this adapter. Zones without a binding refuse
//! [`crate::ZoneCommand::Fight`].
//!
//! **One owner per capability.** Under the fresh rules a player fighter gets
//!
//! - which weapon and shield it holds from its equipped items alone (#1908, Atlas 5.2.i1908,
//!   [`arms_of`]): the main-hand item names its fight weapon in the item data and the off-hand
//!   item says whether it is a shield. Nothing is picked directly and nothing is guessed from a
//!   weapon family or a class. An empty main hand uses fists. An equipped item without moves
//!   refuses attacks ([`ErrorCode::NoFightWeapon`]);
//! - which move a press begins, its timing, chain, charge and commitment, its pose and where its
//!   weapon is from its [`sim_fight::Fighter`] alone ([`FightState::fighter`]);
//! - where a blow lands from the line its skeleton's limb really sweeps
//!   ([`sim_fight::Fighter::limb_lines`], [`sim_fight::sweep::touch`]) against the capsules of
//!   the units near it, and where a shot leaves from the skeleton's hand
//!   ([`sim_fight::Fighter::shot_origin`]);
//! - everything else from the zone's shared services, one implementation each: what a hit costs
//!   (`player_damages_unit` and what follows it, without a miss or a critical), statuses and
//!   their payoffs (auras, `synergy`), the class bar (the player's resource clock), slot
//!   cooldowns (the player's cooldowns), knockback, leap and stagger (`forced`, `reaction`), the
//!   dodge roll and the jump (`sim-movement`, started only when the fighter grants them), where
//!   the body is (the zone's movement and physics, scaled by the fighter's steering), and what an
//!   ability does once it lands or leaves (the catalogue's executors in `casting` and
//!   `projectile`).
//!
//! Nothing here reads or starts the earlier strike code, and a test holds this file to that
//! (`tests/combat/fresh_fight.rs`). A creature whose template names a foe fights on its skeleton
//! too (#1916, the foes' section below); every other creature keeps its own body and attacks, and
//! meets a fresh fighter as plain geometry, its capsules against the fighter's weapon line and
//! its attack against the fighter's skeleton capsules ([`ZoneSimulation::fight_capsules`]).
//!
//! **A tick** ([`ZoneSimulation::advance_fight`]), after the tick's commands were taken in and
//! before the bodies move: the fighter gets this tick's presses (the fight command's, and a
//! pressed roll or jump as a request) and the facts only the zone knows; its steering turns the
//! facing toward the aim, or toward its walking heading while it fights nothing (#2098), and
//! scales this tick's walk ([`ZoneSimulation::fight_walk`]); its events are answered: a move that
//! began faces the aim, spends the bar and starts its cooldown, a granted roll or jump starts through the zone's own movement. Once every fighter ticked, each
//! cut finds what the limb's lines touch and each release looses its move's ability.
//!
//! **Blows of one tick land together** ([`exchange`], #1912): what a cut, a foe's blow or an
//! ability that strikes at once touches is only accepted there, and all of it lands at the end of
//! the tick's combat. No blow is lost because another was worked out first.
//!
//! [`FightState`] is canonical player state, so a replay continues mid-move exactly.

mod exchange;

use std::collections::BTreeMap;

use exchange::Blow;
pub(crate) use exchange::Exchange;

use sim_fight::figure::{Line, Shield};
use sim_fight::source::{AimHelp, Reaction};
use sim_fight::{Capsule, Event, Facts, Ground, Input, MoveRef, Parts, Press, Refusal, Stand};
use sim_fight::{Steer, Token, V};

use crate::content::fight::{FightArms, FightKit, FightRules, SLOTS, cooldown_ticks};
use crate::entity::{EntityRef, body_id, entity_of};
use crate::trig::heading;
use crate::zone::PlayerState;
use crate::{
    Ability, AbilityEffect, AbilityId, AbilityRange, AuraKind, ErrorCode, PlayerId, ZoneError,
    ZoneEvent, ZoneSimulation,
};

/// The steepest aim up or down, in yaw units: just short of straight up.
pub const MAX_AIM_PITCH: i16 = 15_000;
/// A unit whose aim point lies this close to the aim line (units) is on it.
const ON_LINE_UNITS: f32 = 60.0;
/// How far beside a steep aim line a strike still finds a creature, in units, and how steep that is
/// (the sine of 30 degrees): what the camera beside the shoulder cannot bring its centre onto.
const TOO_NEAR_UNITS: f32 = 100.0;
const STEEP: f32 = 0.5;
/// A leap lands at least this far away, in units.
const MIN_LEAP_UNITS: i32 = 150;
/// How far below a point in the air its ground is looked for, in units.
const GROUND_PROBE_UNITS: f32 = 3_000.0;
/// Zone units in a metre: the fight rules measure in metres.
const UNITS: f32 = 100.0;
/// A fighter's height, in metres.
const HEIGHT: f32 = 2.0 * crate::PLAYER_HALF_EXTENTS_UNITS[1] as f32 / UNITS;
/// The eyes' height as a share of the body's.
const EYES: f32 = 0.89;
/// How high above the ground a strike at a low body passes: the middle of a rat, in metres.
const LOW_AIM: f32 = 0.15;
/// How near a motion's step brings the feet to a small body: both radii and [`STEP_GAP_UNITS`],
/// in metres.
const STEP_STOP: f32 = 0.65;
/// Where a cut looks from to see what it touches, as a share of the body's height.
const SIGHT: f32 = 0.75;
/// A motion's step is left out when a body stands this close ahead, past both radii (units).
const STEP_GAP_UNITS: i32 = 25;
/// How far round a fighter the bodies that may stand in its step's way are looked for, in units.
const STEP_NEAR_UNITS: i32 = 400;
/// How far round a fighter the units a cut may touch are looked for, in body heights, before
/// their own size.
const CUT_NEAR_HEIGHTS: f32 = 2.4;
/// The most a unit's own body adds to that, in units.
const CUT_NEAR_BODY_UNITS: i32 = 400;

/// Where the reticle points, as seen from the fighter's launch point: the heading and the
/// pitch above the horizon (yaw units, positive up).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FightAim {
    pub yaw: u16,
    pub pitch: i16,
}

impl FightAim {
    /// Convert a camera direction or the vector to a reticle contact to a command aim.
    #[must_use]
    pub fn from_direction(delta: [f32; 3]) -> Option<Self> {
        if !delta.into_iter().all(f32::is_finite) {
            return None;
        }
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

    /// Aim from one projected centre at another, including the height of a low creature.
    #[must_use]
    pub fn between(from: [i32; 3], to: [i32; 3]) -> Option<Self> {
        #[allow(clippy::cast_precision_loss)]
        let delta = std::array::from_fn(|i| (i64::from(to[i]) - i64::from(from[i])) as f32);
        Self::from_direction(delta)
    }

    /// One tap of the basic attack. A client submits each edge with its own sequence.
    #[must_use]
    pub fn basic_attack(self) -> [crate::ZoneCommand; 2] {
        [FightInput::Basic, FightInput::BasicUp]
            .map(|input| crate::ZoneCommand::Fight { input, aim: self })
    }

    /// The unit vector the aim points along, in units (X, up, Z).
    #[must_use]
    pub fn direction(self) -> [f32; 3] {
        let [x, z] = heading(self.yaw);
        let pitch = self.pitch_radians();
        let (rise, level) = (libm::sinf(pitch), libm::cosf(pitch));
        [x * level, rise, z * level]
    }

    fn pitch_radians(self) -> f32 {
        f32::from(self.pitch.clamp(-MAX_AIM_PITCH, MAX_AIM_PITCH))
            * (core::f32::consts::TAU / 65_536.0)
    }
}

/// One fighting input (Atlas 5.2.i1896-11): an edge of the fighter's controls. Which weapon the
/// fighter holds is no input: it fights with what it has equipped (#1908).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FightInput {
    /// The basic attack pressed: the weapon's next basic move. Held, it keeps chaining.
    Basic,
    /// The basic attack let go.
    BasicUp,
    /// The secondary input pressed: the weapon's charge begins, or a held ring is called off.
    Hold,
    /// The secondary input released: the charge strikes.
    Release,
    /// What is held is dropped without a strike: the charge and a placed slot's ring.
    Cancel,
    /// A class slot used, `0..SLOTS`. A placed slot is cast where the aim meets the ground:
    /// this is its release.
    Ability(u8),
    /// A placed class slot pressed, `0..SLOTS`: its ring is held, and the fighter slows, until
    /// [`Self::Ability`] casts it or [`Self::Cancel`] calls it off.
    Place(u8),
    /// Nothing pressed: the reticle moved while the player fights (#2098), so a move under way
    /// or to come begins and looses where it points now.
    Aim,
}

impl FightInput {
    /// Wire code: 0 basic, 1 hold, 2 release, 3 cancel, 4–7 a slot's use, 8 basic let go,
    /// 9–12 a placed slot's press, 13 the aim alone.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Basic => 0,
            Self::Hold => 1,
            Self::Release => 2,
            Self::Cancel => 3,
            Self::Ability(slot) => 4 + slot,
            Self::BasicUp => 8,
            Self::Place(slot) => 9 + slot,
            Self::Aim => 13,
        }
    }

    /// The input of a wire code; an unknown code is none.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        const SLOT_CODES: u8 = SLOTS as u8;
        match code {
            0 => Some(Self::Basic),
            1 => Some(Self::Hold),
            2 => Some(Self::Release),
            3 => Some(Self::Cancel),
            8 => Some(Self::BasicUp),
            13 => Some(Self::Aim),
            slot if slot >= 4 && slot < 4 + SLOT_CODES => Some(Self::Ability(slot - 4)),
            slot if slot >= 9 && slot < 9 + SLOT_CODES => Some(Self::Place(slot - 9)),
            _ => None,
        }
    }

    /// Whether the input names a slot a kit can have.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        match self {
            Self::Ability(slot) | Self::Place(slot) => (slot as usize) < SLOTS,
            Self::Basic | Self::BasicUp | Self::Hold | Self::Release | Self::Cancel | Self::Aim => {
                true
            }
        }
    }

    /// Whether the input asks for a move to begin, which hands without a fight weapon cannot
    /// (#1908): a press, not a let-go, a calling off or an aim.
    pub(crate) const fn begins(self) -> bool {
        matches!(
            self,
            Self::Basic | Self::Hold | Self::Ability(_) | Self::Place(_)
        )
    }
}

/// A fighter's whole state under the fresh rules; [`Self::default`] at rest and for every player
/// outside them. The weapon it holds is not part of it: the equipped items alone say (#1908).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FightState {
    /// What the body does: the move in progress with the pose it began from and the units it
    /// struck, the chain, the charge, a held ring, the press that waits, the uses whose shots
    /// still fly, and what its pose shows of the body.
    pub fighter: sim_fight::Fighter,
    /// The heading the movement keys walk from: the last movement command's facing. `None` until
    /// the first: it is where the body faces.
    pub heading: Option<u16>,
    /// Where the reticle points, as the fight commands say, while the fighter reads it
    /// ([`sim_fight::Fighter::aiming`], #2098). `None` otherwise: it looks along its heading.
    pub aim: Option<FightAim>,
}

// The state holds floats, none of them ever NaN ([`FightState::is_valid`] refuses a recovered
// one), so equality is total.
impl Eq for FightState {}

impl FightState {
    /// Whether nothing runs and nothing was ever chosen: what every player outside the fresh
    /// rules carries.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        *self == Self::default()
    }

    /// Whether a recovered state is reachable. The kit it plays by is the zone's to check.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let fighter = &self.fighter;
        let slot = |slot: u8| usize::from(slot) < SLOTS;
        let named = |named: MoveRef| match named {
            MoveRef::Chain(step) => step < 3,
            MoveRef::Charged(_) | MoveRef::Running | MoveRef::Backing | MoveRef::Airborne => true,
            MoveRef::Slot { slot: index, .. } => slot(index),
        };
        let finite = |values: &[f32]| values.iter().all(|value| value.is_finite());
        let act = fighter.act.as_ref().is_none_or(|act| {
            named(act.mv)
                && act.dip.is_finite()
                && act.from_pose.as_ref().is_none_or(|pose| finite(pose))
                && act.ground.as_ref().is_none_or(|ground| finite(ground))
                && usize::from(act.struck_count) <= sim_fight::fighter::MAX_CLEAVE
                && act.token.is_none_or(|token| token.0 != 0)
        });
        let queued = match fighter.queued {
            Some(sim_fight::fighter::Queued::Slot {
                slot: index,
                ground,
            }) => slot(index) && ground.is_none_or(|ground| finite(&ground.point)),
            _ => true,
        };
        act && queued
            && fighter.chain < 3
            && (fighter.chain == 0 || fighter.chain_window > 0)
            && fighter.ring.is_none_or(slot)
            && fighter.gait.is_finite()
            && fighter.body.moving.is_finite()
            && fighter.body.rolling.is_none_or(f32::is_finite)
            && fighter.next_token != 0
            && self
                .aim
                .is_none_or(|aim| aim.pitch.unsigned_abs() <= MAX_AIM_PITCH.unsigned_abs())
    }

    /// The heading the keys are measured from, for a body facing `facing`.
    fn walks(&self, facing: u16) -> u16 {
        self.heading.unwrap_or(facing)
    }

    /// Where the fighter looks, for a body facing `facing`: along its aim, else its heading. Its
    /// moves begin and loose there, and its body turns there as fast as it allows.
    fn look(&self, facing: u16) -> FightAim {
        self.aim.unwrap_or(FightAim {
            yaw: self.walks(facing),
            pitch: 0,
        })
    }
}

/// What one fighter's tick leaves for the rest of the zone's tick and for its views. Never
/// canonical: the presses are this tick's own, the steering is spent by this tick's movement,
/// and the swept lines are only drawn.
#[derive(Clone, Debug, Default)]
pub(crate) struct FightFrame {
    presses: Vec<Press>,
    steer: Option<Steer>,
    swept: Vec<Line>,
    /// How many of `swept`'s lines one sample holds.
    swept_lines: usize,
    sweep_radius: f32,
    /// The weapon move whose own blow is landing right now.
    striking: Option<MoveRef>,
    /// What the fighter's moves and abilities hurt this tick ([`ZoneSimulation::fight_hits`]).
    hits: Vec<FightHit>,
}

/// The use of a move whose hits are landing right now: the shared damage functions report each
/// unit it hurts to [`ZoneSimulation::fight_landed`].
#[derive(Clone, Debug)]
pub(crate) struct FightCredit {
    player: PlayerId,
    token: Token,
    credited: Vec<EntityRef>,
}

/// How a fighter's steering scales this tick's walk (see [`ZoneSimulation::fight_walk`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FightWalk {
    /// The yaw the movement keys are measured from, whatever the reticle is on (#2098).
    pub(crate) heading: u16,
    /// The share of running speed the keys still give, in thousandths.
    pub(crate) share: i32,
    /// The share of ground steering left in the air, in thousandths.
    pub(crate) air: i32,
    /// The motion's step this tick, as a velocity along the facing (subunits per tick, XZ).
    pub(crate) step: [i32; 2],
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

/// The viewer's public combat controls. The kit supplies static ability data.
/// Class, resources and running cooldowns already travel with the viewer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FightBar {
    pub weapon: Option<u8>,
    pub shield: bool,
    pub chain: u8,
    pub charge: u16,
    pub opening: u16,
    pub ring: Option<u8>,
    /// The fighter reads the reticle ([`sim_fight::Fighter::aiming`]): its client keeps the aim
    /// current (#2098).
    pub aiming: bool,
}

impl FightBar {
    /// Reject unknown gear, impossible shield combinations and invalid input slots.
    #[must_use]
    pub fn arms(self) -> Option<FightArms> {
        let weapon = match self.weapon {
            Some(index) => Some(crate::FightWeapon::from_index(index)?),
            None => None,
        };
        let arms = crate::fight_rules().arms(weapon, self.shield);
        (arms.shield == self.shield
            && self.chain < 3
            && self.ring.is_none_or(|slot| usize::from(slot) < SLOTS))
        .then_some(arms)
    }

    fn view(
        self,
        kit: &FightKit,
        [value, max]: [u16; 2],
        cooldowns: &[crate::Cooldown],
    ) -> FightView {
        let slots = (0..kit.kit.slots.len())
            .filter_map(|index| {
                let slot = &kit.kit.slots[index];
                #[allow(clippy::cast_possible_truncation)]
                let named = |empowered| MoveRef::Slot {
                    slot: index as u8,
                    empowered,
                };
                let ability = kit.ability(named(false))?;
                Some(FightSlotView {
                    ability,
                    empowered: kit.ability(named(true)),
                    cost: bar_share(max, slot.cost),
                    cooldown: cooldowns
                        .iter()
                        .find(|cooldown| cooldown.ability == ability)
                        .map_or(0, |cooldown| cooldown.remaining),
                    cooldown_total: u16::try_from(cooldown_ticks(slot.cooldown_ms))
                        .unwrap_or(u16::MAX),
                    placed: slot.placed,
                })
            })
            .collect();
        #[allow(clippy::cast_possible_truncation)]
        let tiers = kit
            .kit
            .weapon
            .charged
            .iter()
            .enumerate()
            .map(|(tier, one)| (one.hold, kit.ability(MoveRef::Charged(tier as u8))))
            .collect();
        FightView {
            arms: kit.arms,
            ranged: kit.kit.weapon.ranged,
            chain: self.chain,
            aiming: self.aiming,
            charge: self.charge,
            tiers,
            opening: self.opening,
            opening_total: kit.kit.tuning.opening,
            bar: [value, max],
            ring: self.ring,
            slots,
        }
    }
}

impl crate::ZoneSnapshot {
    /// Reproject a connected camera's centre line from the launch point (world units).
    /// A visible body supplies depth only. Never pull the ray toward its centre.
    /// The zone still resolves cover, contact and creature assistance on the command.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn fight_reticle(&self, eye: [f32; 3], toward: [f32; 3]) -> Option<FightAim> {
        let bar = self.viewer.fight?;
        let kit =
            crate::fight_rules().kit(bar.arms()?, self.viewer.class.map(|choice| choice.class));
        let mut from = self.entities.first()?.position.map(|n| n as f32);
        from[1] += crate::projectile::LAUNCH_HEIGHT_UNITS;
        reticle_aim(from, eye, toward, |start, direction| {
            let mut depth = weapon_range(kit) as f32;
            for entity in &self.entities {
                if entity.flags.attackable
                    && let Some(ahead) =
                        ray_depth(start, direction, entity.position.map(|n| n as f32), depth)
                {
                    depth = ahead;
                }
            }
            along(start, direction, depth)
        })
    }

    /// Reach and effect radius of the currently held placement, in zone units.
    pub(crate) fn held_placement(&self) -> Option<(i32, i32)> {
        let (kit, ability) = self.held()?;
        Some(placement(kit, ability))
    }

    /// The placed ability whose ring the viewer holds.
    #[must_use]
    pub fn held_ability(&self) -> Option<AbilityId> {
        self.held().map(|(_, ability)| ability.id)
    }

    fn held(&self) -> Option<(&'static FightKit, &'static Ability)> {
        let bar = self.viewer.fight?;
        let slot = bar.ring?;
        let kit =
            crate::fight_rules().kit(bar.arms()?, self.viewer.class.map(|choice| choice.class));
        if self.viewer.dead || !kit.kit.slots.get(usize::from(slot))?.placed {
            return None;
        }
        let ability = crate::ability_by_id(kit.ability(MoveRef::Slot {
            slot,
            empowered: false,
        })?)?;
        Some((kit, ability))
    }

    /// Rebuild the four slots from this viewer's projection without access to the zone.
    #[must_use]
    pub fn fight_view(&self) -> Option<FightView> {
        let bar = self.viewer.fight?;
        let kit =
            crate::fight_rules().kit(bar.arms()?, self.viewer.class.map(|choice| choice.class));
        let resource = self
            .viewer
            .resource
            .map_or([0, 0], |bar| [bar.value, bar.max]);
        Some(bar.view(kit, resource, &self.cooldowns))
    }
}

/// A fighter's bar and reticle, shared by local and connected clients.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FightView {
    /// What the hands hold, as the equipped items say: fists for an empty main hand, none for an
    /// item without moves, and then no chain, tier or slot either.
    pub arms: FightArms,
    /// Whether the weapon in hand looses moves, rather than striking.
    pub ranged: bool,
    /// The chain's next move, `0..3`.
    pub chain: u8,
    /// The fighter reads the reticle ([`FightBar::aiming`]).
    pub aiming: bool,
    /// Ticks the charge has been held, and the hold each tier needs with the ability it looses
    /// (none for a weapon's own blow).
    pub charge: u16,
    pub tiers: Vec<(u16, Option<AbilityId>)>,
    /// Ticks left of the opening, of `opening_total`.
    pub opening: u16,
    pub opening_total: u16,
    /// The class bar and its maximum.
    pub bar: [u16; 2],
    /// The placed slot whose ring is held.
    pub ring: Option<u8>,
    /// The class's slots; empty for a class without a kit yet.
    pub slots: Vec<FightSlotView>,
}

/// What a fighter's body shows whoever watches it (#1906, [`ZoneSimulation::fight_tell`]): the
/// weapon and class it fights with, the move it is in and how far into it, and what it may
/// begin. A fighter reads its own to know when its next press counts, and an enemy's to see a
/// blow coming. Read from the zone for now; it joins the player projection with the skeleton.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FightTell {
    /// What the hands hold, as the equipped items say, and the class whose slots the fighter
    /// carries: together the kit it plays by ([`FightRules::kit`]).
    pub arms: FightArms,
    pub class: Option<crate::PlayerClass>,
    /// The move in progress and the ticks into it.
    pub doing: Option<(MoveRef, u16)>,
    /// Whether that move still commits the fighter: its cut is not over or its shot has not
    /// left.
    pub committed: bool,
    /// The move a basic press would begin now: the chain's next step, or what the body's
    /// running, backing off or fall picks.
    pub basic: MoveRef,
    /// Ticks until a basic move may begin, and until any move may.
    pub recovery: u16,
    pub lock: u16,
    /// A press waits for the move in progress.
    pub waiting: bool,
    /// Ticks the charge has been held.
    pub charge: u16,
    /// Stunned, staggered, carried or rolling: nothing may begin.
    pub held: bool,
    pub grounded: bool,
    /// Whether a roll may start: the wait since the last one is over.
    pub roll_ready: bool,
}

/// One unit a fighter's move or ability hurt this tick (#1906, [`ZoneSimulation::fight_hits`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FightHit {
    /// The accepted limb contact, if any. Replay geometry only.
    pub contact: Option<crate::BladeContact>,
    pub from: FightFrom,
    pub target: EntityRef,
    /// Health it took.
    pub amount: u32,
}

/// Where a fighter's hit came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FightFrom {
    /// The weapon's own blow of this move.
    Move(MoveRef),
    /// An ability as it resolved: on a cut, at a release, where a shot struck, or over time.
    Ability(AbilityId),
    /// Anything else the fighter is credited with.
    Other,
}

/// The models a fighter's hands hold (#1910, Atlas 5.2.i1910): each the key of the item's own
/// `humanoid-equipment` entry, named in the item data. A client draws them on the skeleton's
/// weapon line and shield disc; nothing but the equipped items chooses them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FightModels {
    /// The fight weapon's, from the main-hand item; a pair is this one model in each hand.
    /// `None` for hands without a fight weapon.
    pub weapon: Option<&'static str>,
    /// The carried shield's, from the off-hand item; `None` without a shield on the arm.
    pub shield: Option<&'static str>,
}

/// Whether the fighter stands still in its stance, its body as the stance alone gives it.
fn standing(fighter: &sim_fight::Fighter) -> bool {
    at_rest(fighter) && !fighter.body.air && fighter.body.moving <= 0.05
}

fn at_rest(fighter: &sim_fight::Fighter) -> bool {
    fighter.alive
        && fighter.act.is_none()
        && fighter.charge == 0
        && fighter.ring.is_none()
        && fighter.flinch == 0
        && !fighter.body.stunned
        && fighter.body.rolling.is_none()
}

/// Public pose only. No pending attacks, aim, hit ledger or private bar.
/// Angles use sixteenths of a degree. Sampled clips instead carry their exact frame and lean, and a
/// fighter standing in its weapon's stance nothing: the public equipment gives that pose, so an
/// idle crowd costs a projection little.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FightMotion {
    Rest,
    Frame(sim_fight::clip::Sample),
    Angles([i16; sim_fight::figure::CHANNELS]),
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FightPose {
    pub player: PlayerId,
    pub hands: [u32; 2],
    pub at_rest: bool,
    pub motion: FightMotion,
}

impl FightPose {
    /// Resolve only the public equipment, validating slot and two-handed restrictions.
    #[must_use]
    pub fn equipment(&self) -> Option<crate::Equipment> {
        let mut slots = [None; crate::EQUIPMENT_SLOTS];
        for (slot, item) in [
            crate::EquipmentSlot::MainHand,
            crate::EquipmentSlot::OffHand,
        ]
        .into_iter()
        .zip(self.hands)
        {
            slots[usize::from(slot.index())] = (item != 0).then_some(crate::ItemId::new(item));
        }
        crate::Equipment::from_slots(slots).ok()
    }

    /// Rebuild the public figure at the projected centre. Strike contacts stay on the host.
    #[must_use]
    pub fn skeleton(&self, unit: &crate::EntitySnapshot) -> Option<FightSkeleton> {
        if unit.entity() != EntityRef::Player(self.player) {
            return None;
        }
        #[allow(clippy::cast_precision_loss)]
        let mut feet = in_metres(unit.position.map(|axis| axis as f32));
        feet[1] -= HEIGHT * 0.5;
        let stand = Stand::new(feet, heading(unit.facing), HEIGHT);
        self.placed(&stand)
    }

    /// The same pose relative to the feet, for a client that interpolates the root itself.
    #[must_use]
    pub fn local_skeleton(&self) -> Option<FightSkeleton> {
        self.placed(&Stand::new([0.; 3], [0., 1.], HEIGHT))
    }

    fn placed(&self, stand: &Stand) -> Option<FightSkeleton> {
        let equipment = self.equipment()?;
        let rules = crate::fight_rules();
        let arms = arms_of(rules, &equipment);
        let kit = &rules.kit(arms, None).kit;
        let gear = &kit.weapon.gear;
        let (parts, clip) = match self.motion {
            FightMotion::Rest => (kit.at_rest(stand), None),
            FightMotion::Frame(frame) => (
                sim_fight::clip::frame_parts(frame, stand, gear)?,
                Some((frame, stand.forward)),
            ),
            FightMotion::Angles(angles) => (
                sim_fight::figure::parts(&angles.map(|a| f32::from(a) / 16.), stand, gear),
                None,
            ),
        };
        Some(FightSkeleton {
            at_rest: self.at_rest,
            clip,
            arms,
            models: models_of(arms, &equipment),
            parts: parts_in_units(&parts),
            swept: Vec::new(),
            swept_lines: 1,
            sweep_radius: 0.,
        })
    }
}

impl ZoneSimulation {
    pub(crate) fn fight_poses(&self, entities: &[crate::EntitySnapshot]) -> Vec<FightPose> {
        if self.content.fight_rules().is_none() {
            return Vec::new();
        }
        entities
            .iter()
            .filter_map(|unit| match unit.entity() {
                EntityRef::Player(id) => self.fight_pose(id),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn fight_pose(&self, id: PlayerId) -> Option<FightPose> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&id)?;
        let kit = &kit_of(rules, player).kit;
        let fighter = &player.fight.fighter;
        let motion = match fighter.clip_sample(kit) {
            Some(frame) => FightMotion::Frame(frame),
            None if standing(fighter) => FightMotion::Rest,
            None => {
                #[allow(clippy::cast_possible_truncation)]
                let angles = fighter
                    .channels(kit, None)
                    .map(|a| (a * 16.).round() as i16);
                FightMotion::Angles(angles)
            }
        };
        Some(FightPose {
            player: id,
            at_rest: at_rest(fighter),
            motion,
            hands: [
                crate::EquipmentSlot::MainHand,
                crate::EquipmentSlot::OffHand,
            ]
            .map(|slot| player.equipment.item(slot).map_or(0, crate::ItemId::get)),
        })
    }
}

/// A fighter's skeleton as the zone has it this tick, in zone units: what a client draws the
/// fighter and its blade path from, with nothing of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct FightSkeleton {
    /// The fighter is between combat poses. A dressed model may play its ordinary clips.
    pub at_rest: bool,
    /// Baked body frame and its world facing for the local dressed rig.
    pub clip: Option<(sim_fight::clip::Sample, [f32; 2])>,
    /// What the hands hold, as the equipped items say. Without a fight weapon the hands are
    /// empty: there is no weapon line to draw (`parts.weapon` has no length).
    pub arms: FightArms,
    /// The models of what the hands hold (#1910), as the same items name them.
    pub models: FightModels,
    /// The body and its gear: the ten capsules in `sim_fight::figure::BONE_PARTS` order (head,
    /// torso, the main arm's upper arm and forearm, the off arm's, the main leg's thigh and
    /// shin, the off leg's), the hands, the weapon's line from base to tip (and a second
    /// weapon's), where a shot leaves, the bashing forearm's line and the shield's disc.
    pub parts: Parts,
    /// The lines the cutting limb lay along through this tick's cut, sample by sample from the
    /// last tick's pose to this one's (two lines a sample for a limb of both weapons), each
    /// from base to tip. Empty in a tick without a cut.
    pub swept: Vec<Line>,
    /// How many of `swept`'s lines one sample holds: 2 for a limb of both weapons, else 1, so
    /// a client joins each line to the same weapon's line of the sample before.
    pub swept_lines: usize,
    /// Radius of the active strike in zone units.
    pub sweep_radius: f32,
}

/// What a fighting input would aim at right now: the unit a helped aim picks, and for a placed
/// slot the ground point with its effect's radius, in units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FightAimPreview {
    pub unit: Option<EntityRef>,
    pub ground: Option<([i32; 3], i32)>,
}

/// The body a strike goes to (#2153): where it lies, and what the strike passes through there.
#[derive(Clone, Copy)]
struct FightMark {
    yaw: u16,
    body: sim_fight::stoop::Mark,
    /// The stoop of the aim line itself, in degrees.
    look: f32,
}

/// How high above the feet an aim line from `launch` metres up passes `reach` metres out, and the
/// stoop that follows it there, in degrees.
fn look_stoop(kit: &FightKit, aim: FightAim, launch: f32, reach: f32) -> (f32, f32) {
    let height = launch + libm::tanf(aim.pitch_radians()) * reach;
    let feel = &kit.kit.tuning.feel;
    let stoop = sim_fight::stoop::along(feel, EYES * HEIGHT, height, reach);
    (height, stoop)
}

/// How one ability is loosed: its aim help, where a placed one lands, and how many times it
/// leaves at once, fanned `spread` yaw units apart.
#[derive(Clone, Copy)]
struct Cast {
    help: AimHelp,
    ground: Option<[f32; 3]>,
    shots: u8,
    spread: i32,
}

fn ray_depth(from: [f32; 3], direction: [f32; 3], at: [f32; 3], limit: f32) -> Option<f32> {
    let delta = sub(at, from);
    let ahead = dot(delta, direction);
    let beside = libm::sqrtf((dot(delta, delta) - ahead * ahead).max(0.0));
    (ahead > 0.0 && ahead <= limit && beside <= ON_LINE_UNITS).then_some(ahead)
}

fn reticle_aim(
    from: [f32; 3],
    eye: [f32; 3],
    toward: [f32; 3],
    trace: impl FnOnce([f32; 3], [f32; 3]) -> [f32; 3],
) -> Option<FightAim> {
    let look = sub(toward, eye);
    let span = length(look);
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    let direction = look.map(|axis| axis / span);
    // Ignore everything between the camera and the fighter.
    let start = along(eye, direction, dot(sub(from, eye), direction).max(0.0));
    FightAim::from_direction(sub(trace(start, direction), from))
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

/// `facing` turned toward `aim` the short way, by at most `rate` degrees a second.
fn turned_toward(facing: u16, aim: u16, rate: f32) -> u16 {
    // The difference as a signed turn: the short way round.
    #[allow(clippy::cast_possible_wrap)]
    let off = i32::from(aim.wrapping_sub(facing) as i16);
    let per_tick = rate.max(0.0) * (65_536.0 / 360.0) / f32::from(crate::TICK_HZ);
    #[allow(clippy::cast_possible_truncation)]
    let most = libm::roundf(per_tick) as i32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let step = off.clamp(-most, most) as i16 as u16;
    facing.wrapping_add(step)
}

/// The class bar `percent` of its maximum is, at least 1 for a positive percent.
fn bar_share(max: u16, percent: u16) -> u16 {
    let share = u32::from(max) * u32::from(percent) / 100;
    u16::try_from(share)
        .unwrap_or(u16::MAX)
        .max(u16::from(percent > 0))
}

/// A point of the fight rules (metres) in zone units.
fn in_units(point: V) -> [f32; 3] {
    point.map(|axis| axis * UNITS)
}

/// A point in zone units as the fight rules measure it (metres).
fn in_metres(point: [f32; 3]) -> V {
    point.map(|axis| axis / UNITS)
}

/// A posed body of the fight rules (metres) in zone units.
fn parts_in_units(parts: &Parts) -> Parts {
    let line = |line: Line| line.map(in_units);
    Parts {
        capsules: parts.capsules.map(|capsule| capsule_in_units(&capsule)),
        hand: in_units(parts.hand),
        off: in_units(parts.off),
        weapon: line(parts.weapon),
        weapon2: parts.weapon2.map(line),
        muzzle: in_units(parts.muzzle),
        off_arm: line(parts.off_arm),
        shield: parts.shield.map(|shield| Shield {
            centre: in_units(shield.centre),
            normal: shield.normal,
            radius: shield.radius * UNITS,
        }),
    }
}

/// The host's own ID of `unit`, as a fighter's cut remembers whom it struck.
const fn unit_code(unit: EntityRef) -> u64 {
    match unit {
        EntityRef::Player(id) => (1 << 32) | id as u64,
        EntityRef::Creature(id) => (2 << 32) | id.get() as u64,
        EntityRef::Npc(id) => (3 << 32) | id.get() as u64,
        EntityRef::Minion(id) => (4 << 32) | id.get() as u64,
    }
}

/// What `player`'s hands hold for the fight (#1908): the fight weapon its main-hand item names
/// in the item data, and a shield when its off-hand item is one and the weapon takes one. The
/// equipped items are the only owner of this: nothing is guessed from a family or a class, and
/// only an empty main hand uses fists.
fn arms_of(rules: &FightRules, equipment: &crate::Equipment) -> FightArms {
    let item = |slot| equipment.item(slot).and_then(crate::item_template);
    let weapon = match equipment.item(crate::EquipmentSlot::MainHand) {
        None => Some(rules.fists),
        Some(id) => crate::item_template(id).and_then(|template| template.fight),
    };
    let shield = item(crate::EquipmentSlot::OffHand).is_some_and(|template| template.shield);
    rules.arms(weapon, shield)
}

/// The models of what `arms` are (#1910): the main-hand item's for its fight weapon and the
/// off-hand item's for a shield that is carried, each as the item data names it.
fn models_of(arms: FightArms, equipment: &crate::Equipment) -> FightModels {
    let model = |slot| {
        let template = crate::item_template(equipment.item(slot)?)?;
        template.model
    };
    FightModels {
        weapon: arms
            .weapon
            .and_then(|_| model(crate::EquipmentSlot::MainHand)),
        shield: arms
            .shield
            .then(|| model(crate::EquipmentSlot::OffHand))
            .flatten(),
    }
}

/// The kit `player` plays by: the equipped weapon with class slots, fists or an unsupported item.
fn kit_of(rules: &'static FightRules, player: &PlayerState) -> &'static FightKit {
    rules.kit(
        arms_of(rules, &player.equipment),
        player.class.map(|choice| choice.class),
    )
}

/// The class bar of `player` in percent of its maximum.
fn bar_percent(player: &PlayerState) -> u16 {
    let Some(choice) = player.class else { return 0 };
    let max = u32::from(choice.class.resource().max(player.level)).max(1);
    u16::try_from(u32::from(player.resource.value) * 100 / max).unwrap_or(100)
}

/// Starts (or restarts) the cooldown of `ability` on `player`.
fn start_cooldown(player: &mut PlayerState, ability: AbilityId, ticks: u16) {
    let cooldown = crate::Cooldown {
        ability,
        remaining: ticks,
    };
    match player
        .cooldowns
        .binary_search_by_key(&ability, |cooldown| cooldown.ability)
    {
        Ok(index) => player.cooldowns[index] = cooldown,
        Err(index) => player.cooldowns.insert(index, cooldown),
    }
}

impl PlayerState {
    /// The hands hold other items than before (#1908): what the fighter did with the old ones
    /// ends, as `sim_fight::Fighter::equip` means it to. Called where the equipment is
    /// committed; a fighter at rest, and so every player outside the fresh rules, stays as it
    /// is.
    pub(crate) fn fight_rearmed(&mut self) {
        self.fight.fighter.equip();
    }
}

impl ZoneSimulation {
    fn fight_refuse(&mut self, player_id: PlayerId, code: ErrorCode) {
        self.notify(player_id, ZoneEvent::Error { code, target: None });
    }

    /// Where `player_id`'s body stands now for the fight rules.
    fn fight_stand(&self, player_id: PlayerId) -> Option<Stand> {
        let body = self.world.body(body_id(EntityRef::Player(player_id)))?;
        #[allow(clippy::cast_precision_loss)]
        let half = body.half_extents().y as f32;
        let [x, y, z] = body.exact_position();
        let player = self.players.get(&player_id)?;
        Some(Stand::new(
            in_metres([x, y - half, z]),
            heading(player.facing),
            HEIGHT,
        ))
    }

    /// The capsules of a fresh fighter's skeleton, or of a foe's body (#1916), with its body
    /// centred at `centre`, in zone units: its hurt volumes, wherever the zone asks for a unit's.
    /// `None` for any unit that is neither, which keeps its own body.
    pub(crate) fn fight_capsules(&self, unit: EntityRef, centre: [f32; 3]) -> Option<FightBody> {
        let rules = self.content.fight_rules()?;
        let player_id = match unit {
            EntityRef::Player(player_id) => player_id,
            EntityRef::Creature(creature_id) => return self.foe_body(creature_id, centre),
            EntityRef::Npc(_) | EntityRef::Minion(_) => return None,
        };
        let player = self.players.get(&player_id)?;
        let kit = kit_of(rules, player);
        #[allow(clippy::cast_precision_loss)]
        let half = self.world.body(body_id(unit))?.half_extents().y as f32;
        let feet = [centre[0], centre[1] - half, centre[2]];
        let stand = Stand::new(in_metres(feet), heading(player.facing), HEIGHT);
        let parts = player.fight.fighter.parts(&kit.kit, &stand);
        Some(FightBody(sim_fight::foe::FoeFigure::Humanoid(parts)))
    }

    /// Whether `unit` is a fighter under the fresh rules: a player of a zone that binds them.
    pub(crate) fn fights_fresh(&self, unit: EntityRef) -> bool {
        matches!(unit, EntityRef::Player(_)) && self.content.fight_rules().is_some()
    }

    /// Whether `player_id` plays by the fresh rules and is in a move that commits it or in a
    /// roll: a flinch never shows over either. `None` outside the fresh rules.
    pub(crate) fn fight_acting(&self, player_id: PlayerId) -> Option<bool> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        let committed = player.fight.fighter.committed(&kit_of(rules, player).kit);
        Some(committed || player.roll.rolling().is_some())
    }

    /// Takes one fighting input in for the fighter's coming tick: the input becomes the presses
    /// [`Self::advance_fight`] hands its fighter, a placed slot's with the ground `aim` meets.
    /// (The aim itself was taken as the command arrived.) Outside the fresh rules it is
    /// refused, as is an attack with an equipped item whose moves do not exist yet.
    pub(crate) fn fight_input(&mut self, player_id: PlayerId, input: FightInput, aim: FightAim) {
        let Some(rules) = self.content.fight_rules() else {
            return self.fight_refuse(player_id, ErrorCode::NotReady);
        };
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if !player.is_alive() {
            return self.fight_refuse(player_id, ErrorCode::YouAreDead);
        }
        let kit = kit_of(rules, player);
        if kit.arms.weapon.is_none() && input.begins() {
            return self.fight_refuse(player_id, ErrorCode::NoFightWeapon);
        }
        let placed = |slot: u8| {
            kit.kit
                .slots
                .get(usize::from(slot))
                .is_some_and(|slot| slot.placed)
        };
        let ring = player.fight.fighter.ring;
        let mut presses = Vec::new();
        match input {
            FightInput::Basic => presses.push(Press::BasicDown),
            FightInput::BasicUp => presses.push(Press::BasicUp),
            FightInput::Hold => presses.push(Press::HeavyDown),
            FightInput::Release => presses.push(Press::HeavyUp),
            FightInput::Cancel => player.fight.fighter.cancel(),
            FightInput::Aim => {}
            FightInput::Place(slot) if placed(slot) => presses.push(Press::SlotDown(slot)),
            FightInput::Place(_) => {}
            FightInput::Ability(slot) if placed(slot) => {
                // A placed slot's use is its release; one that was never pressed is pressed
                // first, so a single input casts it.
                let waiting = self
                    .fight_frames
                    .get(&player_id)
                    .is_some_and(|frame| frame.presses.contains(&Press::SlotDown(slot)));
                if ring != Some(slot) && !waiting {
                    presses.push(Press::SlotDown(slot));
                }
                let ground = self.fight_placing(player_id, kit, slot, aim);
                presses.push(Press::SlotUp { slot, ground });
            }
            FightInput::Ability(slot) => presses.push(Press::SlotDown(slot)),
        }
        self.fight_frames
            .entry(player_id)
            .or_default()
            .presses
            .extend(presses);
    }

    /// Where placed slot `slot` would land along `aim` now, and whether the zone allows it there:
    /// a leap needs a body that can be carried and a clear take-off.
    fn fight_placing(
        &self,
        player_id: PlayerId,
        kit: &FightKit,
        slot: u8,
        aim: FightAim,
    ) -> Ground {
        let source = EntityRef::Player(player_id);
        let ability = kit
            .ability(MoveRef::Slot {
                slot,
                empowered: false,
            })
            .and_then(crate::ability_by_id);
        let reach = ability.map_or_else(|| weapon_range(kit), |one| placement(kit, one).0);
        let ok = !ability.is_some_and(|one| matches!(one.effect, AbilityEffect::Leap { .. }))
            || (self.can_be_force_moved(source) && self.leap_can_start(player_id).unwrap_or(false));
        match self.launch_point(source) {
            Ok(from) => Ground {
                point: self.fight_ground(player_id, from, aim, reach).0,
                ok,
            },
            Err(_) => Ground {
                point: [0.0; 3],
                ok: false,
            },
        }
    }

    /// One tick of every fighter under the fresh rules, after the tick's commands and before
    /// the bodies move.
    pub(crate) fn advance_fight(&mut self, now: u64) -> Result<(), ZoneError> {
        let Some(rules) = self.content.fight_rules() else {
            return Ok(());
        };
        let players = &self.players;
        self.fight_frames.retain(|id, _| players.contains_key(id));
        for frame in self.fight_frames.values_mut() {
            frame.hits.clear();
        }
        self.begin_exchange();
        let ids: Vec<PlayerId> = self.players.keys().copied().collect();
        let mut strikes = Vec::new();
        for player_id in ids {
            self.fight_tick(player_id, rules, &mut strikes)?;
        }
        // Every cut meets the bodies as all fighters now stand, and only then does anything
        // leave: a blink or a leap takes nobody out of a cut of the same tick.
        for &(player_id, kit, event) in &strikes {
            if let Event::Cut {
                mv, token, thick, ..
            } = event
            {
                self.fight_cut(player_id, kit, mv, token, thick);
            }
        }
        for (player_id, kit, event) in strikes {
            if let Event::Released { mv, token, ground } = event {
                self.fight_released(player_id, kit, mv, token, ground, now)?;
            }
        }
        Ok(())
    }

    /// One fighter's tick: presses and facts in, steering and events out. Its cut and what its
    /// move looses go to `strikes`, for when every fighter ticked.
    fn fight_tick(
        &mut self,
        player_id: PlayerId,
        rules: &'static FightRules,
        strikes: &mut Vec<(PlayerId, &'static FightKit, Event)>,
    ) -> Result<(), ZoneError> {
        let unit = EntityRef::Player(player_id);
        let held = self.held(unit);
        let carried = self
            .forced
            .get(&unit)
            .is_some_and(|forced| forced.moving.is_some());
        let Some(body) = self.world.body(body_id(unit)) else {
            return Ok(());
        };
        let grounded = self.world.grounded(body.id()) || crate::zone::is_cradled(&self.world, body);
        let velocity = body.velocity();
        let mut presses = self
            .fight_frames
            .get_mut(&player_id)
            .map(|frame| std::mem::take(&mut frame.presses))
            .unwrap_or_default();
        let Some(player) = self.players.get_mut(&player_id) else {
            return Ok(());
        };
        let kit = kit_of(rules, player);
        // Death, a stun or a stagger ends what the fighter did, once.
        let alive = player.is_alive();
        let stunned = crate::aura::has_kind(&player.auras, AuraKind::Stun) || held;
        let fighter = &mut player.fight.fighter;
        if !alive && fighter.alive {
            fighter.on_death();
        } else if alive && !fighter.alive {
            fighter.revive();
        }
        if alive && stunned && !fighter.body.stunned {
            fighter.on_stunned();
        }
        // A pressed roll or jump only asks: the zone starts it when the fighter grants it.
        let rolling = match player.roll {
            crate::Roll::Rolling { ticks, .. } => {
                Some(f32::from(ticks) / f32::from(crate::roll::ROLL_TICKS))
            }
            _ => None,
        };
        let roll_ready = matches!(player.roll, crate::Roll::Ready | crate::Roll::Pending);
        if player.roll == crate::Roll::Pending {
            player.roll = crate::Roll::Ready;
            presses.push(Press::Roll);
        }
        if std::mem::take(&mut player.jump_pending) {
            presses.push(Press::Jump);
        }
        let slots = &kit.kit.slots;
        let cooling = core::array::from_fn(|index| {
            slots
                .get(index)
                .and_then(|_| {
                    #[allow(clippy::cast_possible_truncation)]
                    kit.ability(MoveRef::Slot {
                        slot: index as u8,
                        empowered: false,
                    })
                })
                .is_some_and(|ability| {
                    player
                        .cooldowns
                        .iter()
                        .any(|cooldown| cooldown.ability == ability)
                })
        });
        #[allow(clippy::cast_precision_loss)]
        let moving = libm::hypotf(velocity.x as f32, velocity.z as f32)
            / crate::RUN_SPEED_SUBUNITS_PER_TICK as f32;
        let facts = Facts {
            grounded,
            stunned,
            leaping: carried,
            rolling,
            roll_ready,
            bar: bar_percent(player),
            cooling,
            hasted: crate::aura::has_kind(&player.auras, AuraKind::Haste),
            moving,
        };
        let input = Input {
            presses: &presses,
            ix: f32::from(player.strafe.get()),
            iz: f32::from(player.forward.get()),
        };
        let mut events = Vec::new();
        self.tick_work.fight_fighters_ticked += 1;
        let steer = player
            .fight
            .fighter
            .tick(&kit.kit, &input, &facts, &mut events);
        // The aim is the attack's alone: with nothing begun or awaited the fighter looks where it
        // walks. The body turns toward the look, as fast as its move allows.
        if events.is_empty() && !player.fight.fighter.aiming() {
            player.fight.aim = None;
        }
        let frame = self.fight_frames.entry(player_id).or_default();
        frame.steer = Some(steer);
        frame.swept.clear();
        if alive {
            let marked = self.fight_mark(player_id, kit, None);
            self.update_player(player_id, |player| {
                let look =
                    marked.map_or_else(|| player.fight.look(player.facing).yaw, |mark| mark.yaw);
                player.facing = turned_toward(player.facing, look, steer.turn_rate);
                // In the air the height a strike passes at changes as the body falls. A strike that
                // has landed follows no further: that would only bend the body deeper.
                if let (Some(mark), Some(act)) = (marked, player.fight.fighter.act)
                    && act.mv != MoveRef::Airborne
                    && act.struck_count == 0
                    && let Some(cuts) = kit.kit.mv(act.mv)
                {
                    let at = (act.tick, act.dip);
                    let dip = sim_fight::stoop::follow(&kit.kit, cuts, &mark.body, mark.look, at);
                    player.fight.fighter.set_dip(dip);
                }
            });
        }
        for event in events {
            match event {
                Event::Cut { .. } => strikes.push((player_id, kit, event)),
                Event::Released { .. } => strikes.push((player_id, kit, event)),
                _ => self.fight_answer(player_id, kit, event)?,
            }
        }
        Ok(())
    }

    /// What the zone owes one event of a fighter's tick that touches nobody else.
    fn fight_answer(
        &mut self,
        player_id: PlayerId,
        kit: &'static FightKit,
        event: Event,
    ) -> Result<(), ZoneError> {
        match event {
            Event::Began {
                mv,
                cost,
                cooldown_ms,
                lean_reach,
                ..
            } => self.fight_began(player_id, kit, mv, cost, cooldown_ms, lean_reach),
            // Answered once every fighter ticked ([`Self::advance_fight`]).
            Event::Released { .. } | Event::Cut { .. } => Ok(()),
            Event::RollGranted => {
                self.update_player(player_id, |player| player.roll = crate::Roll::Pending);
                Ok(())
            }
            Event::JumpGranted => {
                self.update_player(player_id, |player| player.jump_pending = true);
                Ok(())
            }
            Event::Refused { why, .. } => {
                self.fight_refuse(
                    player_id,
                    match why {
                        Refusal::NotReady => ErrorCode::NotReady,
                        Refusal::NotEnoughBar => ErrorCode::NotEnoughResource,
                        Refusal::NoLanding => ErrorCode::NoLanding,
                    },
                );
                Ok(())
            }
        }
    }

    /// The creature in `reach` (units) of a fighter that lies nearest its steep aim line `from`
    /// along `direction`, where none is on the line: the camera stands beside the shoulder and
    /// looks neither straight down nor straight up, so what is at the feet or over the head never
    /// comes under the reticle (#2153).
    fn fight_too_near(
        &self,
        player_id: PlayerId,
        from: [f32; 3],
        direction: [f32; 3],
        reach: f32,
    ) -> Option<EntityRef> {
        if direction[1].abs() < STEEP {
            return None;
        }
        let at = crate::physics::to_units(from);
        #[allow(clippy::cast_possible_truncation)]
        let near = self.interest.near(at[0], at[2], reach.ceil() as i32);
        near.into_iter()
            .filter(|&unit| {
                matches!(unit, EntityRef::Creature(_)) && self.attackable_by_player(player_id, unit)
            })
            .filter_map(|unit| {
                let away = sub(self.unit_aim(unit)?, from);
                let beside = length(sub(away, direction.map(|axis| axis * dot(away, direction))));
                (libm::hypotf(away[0], away[2]) <= reach && beside <= TOO_NEAR_UNITS)
                    .then_some((beside, unit))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, unit)| unit)
    }

    /// The creature the reticle of a fighter's strike is on (#2153, Atlas 5.2.i2153): the first
    /// one on its aim line within the reach of `mv`, of the move in progress or, between two, of
    /// its weapon. A camera beside the shoulder cannot bring its centre onto a body at the feet,
    /// so the strike goes to that body and not along the line past it. An enemy player gets the
    /// exact line, as from every aim help. `None` for a fighter that does not strike with a limb.
    fn fight_mark(
        &self,
        player_id: PlayerId,
        kit: &FightKit,
        mv: Option<MoveRef>,
    ) -> Option<FightMark> {
        let player = self.players.get(&player_id)?;
        let aim = player.fight.aim?;
        let doing = match mv {
            Some(mv) => kit.kit.mv(mv),
            None => player.fight.fighter.doing(&kit.kit).map(|(one, _)| one),
        };
        let reach = match doing {
            Some(one) => one.motion.cut.map(|_| one.reach)?,
            None => (!kit.kit.weapon.ranged).then_some(kit.kit.reach)?,
        };
        let unit = EntityRef::Player(player_id);
        let from = self.launch_point(unit).ok()?;
        let limit = reach * UNITS + ON_LINE_UNITS;
        let on = match self.fight_ray(player_id, from, aim.direction(), limit) {
            (_, Some(on)) => on,
            (_, None) => self.fight_too_near(player_id, from, aim.direction(), reach * UNITS)?,
        };
        let EntityRef::Creature(creature_id) = on else {
            return None;
        };
        let (own, body) = (
            self.world.body(body_id(unit))?,
            self.world.body(body_id(on))?,
        );
        let (at, theirs) = (own.exact_position(), body.exact_position());
        let away = [theirs[0] - at[0], theirs[2] - at[2]];
        let clearance = self.foe_kind(creature_id).map_or(0, separation);
        let stop = (own.half_extents().x + body.half_extents().x + STEP_GAP_UNITS).max(clearance);
        #[allow(clippy::cast_precision_loss)]
        let [own_half, half, stop] =
            [own.half_extents().y, body.half_extents().y, stop].map(|units| units as f32);
        let middle = theirs[1] - (at[1] - own_half);
        // The skeleton measures on a body of the reference height.
        let measured = |units: f32| units / UNITS * (sim_fight::figure::REFERENCE_HEIGHT / HEIGHT);
        Some(FightMark {
            yaw: FightAim::from_direction([away[0], 0.0, away[1]])?.yaw,
            body: sim_fight::stoop::Mark {
                ahead: measured(libm::hypotf(away[0], away[1])),
                // Of a body on legs the trunk, over its middle.
                heights: [middle, middle + half * 0.4].map(measured),
                stop: measured(stop),
            },
            look: look_stoop(kit, aim, (from[1] - at[1] + own_half) / UNITS, reach).1,
        })
    }

    /// A move began: the body faces the aim at once, the bar is spent, the slot's cooldown
    /// starts, the weapon is drawn, and a strike leans to follow the look up and down.
    fn fight_began(
        &mut self,
        player_id: PlayerId,
        kit: &'static FightKit,
        mv: MoveRef,
        cost: u16,
        cooldown_ms: u32,
        lean_reach: Option<f32>,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Player(player_id);
        // The aim is measured from the launch point: its line passes at that height, raised or
        // lowered by the pitch over the strike's reach.
        let lean = match (lean_reach, self.fight_stand(player_id)) {
            (Some(reach), Some(stand)) => {
                let launch = self.launch_point(source)?[1] / UNITS - stand.feet[1];
                Some((reach, launch))
            }
            _ => None,
        };
        let marked = self.fight_mark(player_id, kit, Some(mv));
        let cooled = match mv {
            MoveRef::Slot { slot, .. } if cooldown_ms > 0 => kit.ability(MoveRef::Slot {
                slot,
                empowered: false,
            }),
            _ => None,
        };
        self.update_player(player_id, |player| {
            let aim = player.fight.look(player.facing);
            player.facing = marked.map_or(aim.yaw, |mark| mark.yaw);
            player.weapon_drawn = true;
            player.sitting = crate::Sitting::No;
            if let Some(choice) = player.class
                && cost > 0
            {
                let kind = choice.class.resource();
                player
                    .resource
                    .spend(kind, bar_share(kind.max(player.level), cost));
            }
            if let Some(ability) = cooled {
                let ticks = u16::try_from(cooldown_ticks(cooldown_ms)).unwrap_or(u16::MAX);
                start_cooldown(player, ability, ticks);
            }
            if let (Some((reach, launch)), Some(cuts)) = (lean, kit.kit.mv(mv)) {
                let (height, along) = look_stoop(kit, aim, launch, reach);
                let low = || {
                    // The line comes down to the ground nearer than the reach: a low body is there.
                    let ahead = (LOW_AIM - launch) / libm::tanf(aim.pitch_radians());
                    // The skeleton measures on a body of the reference height.
                    let [ahead, height, stop] = [ahead, LOW_AIM, STEP_STOP]
                        .map(|metres| metres * (sim_fight::figure::REFERENCE_HEIGHT / HEIGHT));
                    sim_fight::stoop::Mark {
                        ahead,
                        heights: [height; 2],
                        stop,
                    }
                };
                let lean = match marked {
                    // In the air the height a strike passes at changes as the body falls.
                    _ if mv == MoveRef::Airborne => along,
                    Some(mark) => sim_fight::stoop::toward(&kit.kit, cuts, &mark.body, along),
                    None if height < LOW_AIM => {
                        sim_fight::stoop::toward(&kit.kit, cuts, &low(), 0.0)
                    }
                    None => along,
                };
                player.fight.fighter.set_dip(lean);
            }
        });
        Ok(())
    }

    /// Resolves what `resolve` does as hits of the use `token` of `player_id`'s move: each unit
    /// it hurts is reported to the fighter once ([`Self::fight_landed`]). Without a token nothing
    /// is.
    pub(crate) fn fight_crediting<T>(
        &mut self,
        player_id: PlayerId,
        token: Option<u32>,
        resolve: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let credit = token.filter(|&token| token != 0).map(|token| FightCredit {
            player: player_id,
            token: Token(token),
            credited: Vec::new(),
        });
        let prior = std::mem::replace(&mut self.fight_credit, credit);
        let result = resolve(self);
        self.fight_credit = prior;
        result
    }

    /// `attacker` took `dealt` health from `target`, as the shared damage functions report
    /// it: the hit is kept for this tick's [`Self::fight_hits`], and when a use of a weapon
    /// move is landing ([`Self::fight_crediting`]) the fighter hears of it, and what it answers
    /// fills the class bar (Atlas 5.2.i1896-5).
    pub(crate) fn fight_landed(&mut self, attacker: PlayerId, target: EntityRef, dealt: u32) {
        let Some(rules) = self.content.fight_rules() else {
            return;
        };
        let resolving = self
            .resolving_ability
            .filter(|&(source, _)| source == EntityRef::Player(attacker))
            .map(|(_, ability)| ability);
        let frame = self.fight_frames.entry(attacker).or_default();
        let from = match (resolving, frame.striking) {
            (Some(ability), _) => FightFrom::Ability(ability),
            (None, Some(mv)) => FightFrom::Move(mv),
            (None, None) => FightFrom::Other,
        };
        frame.hits.push(FightHit {
            contact: None,
            from,
            target,
            amount: dealt,
        });
        let Some(credit) = self
            .fight_credit
            .as_mut()
            .filter(|credit| credit.player == attacker && !credit.credited.contains(&target))
        else {
            return;
        };
        credit.credited.push(target);
        let token = credit.token;
        let Some(player) = self.players.get_mut(&attacker) else {
            return;
        };
        let kit = kit_of(rules, player);
        let percent = player.fight.fighter.landed(&kit.kit, token);
        if let Some(choice) = player.class
            && percent > 0
        {
            let kind = choice.class.resource();
            let gain = bar_share(kind.max(player.level), percent);
            player.resource.gain(kind, player.level, gain);
        }
    }

    /// Says which weapon move's own blow is landing, for the hits it is credited with.
    fn fight_striking(&mut self, player_id: PlayerId, mv: Option<MoveRef>) {
        self.fight_frames.entry(player_id).or_default().striking = mv;
    }

    /// The capsules of `unit`'s body where it stands now, as the fight rules measure them
    /// (metres): any unit's will do for a cut, whatever skeleton it stands on.
    fn fight_body(
        &self,
        unit: EntityRef,
        mut parts: Option<&mut crate::contact::ContactParts>,
    ) -> Option<Vec<Capsule>> {
        let body = self.hurt_of(unit)?;
        Some(
            body.volumes()
                .enumerate()
                .map(|(index, volume)| {
                    if let Some(parts) = &mut parts {
                        parts.set(index, volume.part);
                    }
                    capsule_in_metres(volume.capsule.ends, volume.capsule.radius)
                })
                .collect(),
        )
    }

    /// The health `unit` has left.
    fn fight_health(&self, unit: EntityRef) -> u32 {
        match unit {
            EntityRef::Creature(id) => self.creatures.get(&id).map_or(0, |unit| unit.health),
            EntityRef::Player(id) => self.players.get(&id).map_or(0, |unit| unit.health),
            EntityRef::Npc(_) | EntityRef::Minion(_) => 0,
        }
    }

    /// The limb cuts this tick: its lines are sampled between the last tick's pose and this
    /// one's, and the move is accepted once on each attackable unit a sample touches, in sight,
    /// up to as many units as the move cleaves.
    fn fight_cut(
        &mut self,
        player_id: PlayerId,
        kit: &'static FightKit,
        mv: MoveRef,
        token: Option<Token>,
        thick: f32,
    ) {
        let source = EntityRef::Player(player_id);
        let (Some(stand), Some(fighter)) = (
            self.fight_stand(player_id),
            self.players
                .get(&player_id)
                .map(|player| player.fight.fighter),
        ) else {
            return;
        };
        // The units near enough for the limb to reach, each with its body as it stands now.
        let feet = crate::physics::to_units(in_units(stand.feet));
        #[allow(clippy::cast_possible_truncation)]
        let near = (CUT_NEAR_HEIGHTS * HEIGHT * UNITS) as i32 + CUT_NEAR_BODY_UNITS;
        // The index answers by whole cells: only a body whose centre stands that near is placed.
        let stands_near = |unit: EntityRef| {
            self.world.body(body_id(unit)).is_some_and(|body| {
                let at = body.position();
                let (x, z) = (i64::from(at.x - feet[0]), i64::from(at.z - feet[2]));
                x * x + z * z <= i64::from(near) * i64::from(near)
            })
        };
        let bodies: Vec<_> = self
            .interest
            .near(feet[0], feet[2], near)
            .into_iter()
            .filter(|&unit| {
                unit != source
                    && stands_near(unit)
                    && self.attackable_by_player(player_id, unit)
                    && !self.training_blocks(source, unit)
            })
            .filter_map(|unit| {
                let mut parts = crate::contact::ContactParts::default();
                let capsules = self.fight_body(unit, Some(&mut parts))?;
                Some((unit, capsules, parts))
            })
            .collect();
        self.tick_work.fight_cut_bodies += bodies.len();
        let eye = crate::physics::to_units(in_units([
            stand.feet[0],
            stand.feet[1] + SIGHT * stand.height,
            stand.feet[2],
        ]));
        let mut swept = Vec::new();
        let mut swept_lines = 1;
        for sample in 1..=sim_fight::SWEEP_STEPS {
            let Some(lines) = fighter.limb_lines(&kit.kit, &stand, sample) else {
                break;
            };
            swept_lines = lines.len();
            self.tick_work.fight_sweep_samples += 1;
            for &line in lines.iter() {
                swept.push(line.map(in_units));
                for (unit, capsules, parts) in &bodies {
                    let may = self.players.get(&player_id).is_some_and(|player| {
                        player.fight.fighter.may_strike(&kit.kit, unit_code(*unit))
                    });
                    if !may {
                        continue;
                    }
                    let Some(touch) = sim_fight::sweep::touch(line, capsules, thick) else {
                        continue;
                    };
                    let point = crate::physics::to_units(in_units(touch.point));
                    if !self.sight_between(eye, point) {
                        continue;
                    }
                    self.update_player(player_id, |player| {
                        player.fight.fighter.struck(unit_code(*unit));
                    });
                    let ends = line.map(|p| crate::physics::to_units(in_units(p)));
                    if self.explaining()
                        && let Some(body) = self.debug_body(*unit)
                    {
                        let contact = crate::hitbox_debug::CutContact {
                            player: player_id,
                            ends,
                            radius: crate::physics::to_units(in_units([thick; 3]))[0],
                        };
                        self.explained(
                            source,
                            Some(*unit),
                            crate::explain::Step::Cut {
                                contact,
                                body,
                                capsule: touch.capsule,
                            },
                        );
                    }
                    // Where the blade met the body, for the blow once it lands.
                    let contact = self.world.body(body_id(*unit)).map(|body| {
                        // Adjacent samples of the same line give its direction. On the first
                        // sample the contact encoder falls back to the fighter's facing.
                        let travel = if sample > 1 {
                            let previous = swept[swept.len() - 1 - swept_lines][1];
                            let tip = swept[swept.len() - 1][1];
                            crate::physics::to_units(std::array::from_fn(|i| tip[i] - previous[i]))
                        } else {
                            [0; 3]
                        };
                        crate::BladeContact::from_witness(
                            body.position(),
                            self.players.get(&player_id).map_or(0, |p| p.facing),
                            (parts.at(touch.capsule, point), travel),
                        )
                    });
                    self.fight_touches(player_id, kit, (mv, token), *unit, contact);
                }
            }
        }
        if let Some(frame) = self.fight_frames.get_mut(&player_id) {
            frame.swept = swept;
            frame.swept_lines = swept_lines;
            frame.sweep_radius = thick * UNITS;
        }
    }

    /// The cutting limb of move `mv` touched `target`: the weapon's own blow is accepted there
    /// at its damage now, or the move's ability is.
    fn fight_touches(
        &mut self,
        player_id: PlayerId,
        kit: &'static FightKit,
        (mv, token): (MoveRef, Option<Token>),
        target: EntityRef,
        contact: Option<crate::BladeContact>,
    ) {
        let source = EntityRef::Player(player_id);
        let Some(one) = kit.kit.mv(mv) else {
            return;
        };
        let token = token.map(|token| token.0);
        let blow = if let Some(strike) = one.strike {
            let Some(range) = self.players.get(&player_id).map(PlayerState::melee_damage) else {
                return;
            };
            // The weapon's damage, by the move's share of it: a blow that connects always lands.
            let weapon = self.landed_damage(target, range);
            let amount = (weapon * u32::from(strike.damage_percent) / 100).max(1);
            self.explained(
                source,
                Some(target),
                crate::explain::Step::WeaponDamage {
                    weapon,
                    percent: strike.damage_percent,
                    amount,
                },
            );
            Blow::Weapon {
                mv,
                token: token.unwrap_or(0),
                amount,
                reaction: strike.reaction,
                throw_cm: strike.throw_cm,
            }
        } else {
            // A class ability on a cutting motion lands on the unit its limb sweeps into.
            let Some(ability) = kit.ability(mv).and_then(crate::ability_by_id) else {
                return;
            };
            self.notify_units(
                [Some(source), Some(target)],
                ZoneEvent::AbilityUsed {
                    source,
                    target: Some(target),
                    ability: ability.id,
                },
            );
            Blow::Ability {
                ability,
                token: token.unwrap_or(0),
                at: None,
            }
        };
        self.accept_blow(source, Some(target), blow, contact);
    }

    /// The motion's shot or spell leaves: the move's ability is loosed along the fighter's aim,
    /// a shot from the skeleton's hand, a placed one at `ground`.
    fn fight_released(
        &mut self,
        player_id: PlayerId,
        kit: &'static FightKit,
        mv: MoveRef,
        token: Option<Token>,
        ground: Option<V>,
        now: u64,
    ) -> Result<(), ZoneError> {
        let (Some(one), Some(ability)) = (
            kit.kit.mv(mv),
            kit.ability(mv).and_then(crate::ability_by_id),
        ) else {
            return Ok(());
        };
        let Some(aim) = self
            .players
            .get(&player_id)
            .map(|player| player.fight.look(player.facing))
        else {
            return Ok(());
        };
        let cast = Cast {
            help: one.aim,
            ground,
            shots: one.shots,
            spread: i32::from(one.spread_degrees) * 65_536 / 360,
        };
        let token = token.map(|token| token.0);
        let refused = self.fight_crediting(player_id, token, |zone| {
            zone.fight_cast(player_id, kit, ability, cast, token.unwrap_or(0), aim, now)
        })?;
        if let Some(code) = refused {
            self.fight_refuse(player_id, code);
        }
        Ok(())
    }

    /// Looses `ability` along `aim`: a projectile leaves the skeleton's hand for where the aim
    /// (and its help) points, a placed ability goes to its ground point, a blast to the aim
    /// line's end, a melee ability to the unit in reach ahead, and everything else resolves round
    /// the fighter. What strikes others at once is accepted for the tick's exchange; what moves
    /// or helps the fighter itself happens now. `Some(code)` when it could not go.
    #[allow(clippy::too_many_arguments)]
    fn fight_cast(
        &mut self,
        player_id: PlayerId,
        kit: &'static FightKit,
        ability: &'static Ability,
        cast: Cast,
        token: u32,
        aim: FightAim,
        now: u64,
    ) -> Result<Option<ErrorCode>, ZoneError> {
        let source = EntityRef::Player(player_id);
        let weapon = weapon_range(kit);
        let range = ability
            .range
            .reach()
            .map_or(weapon, |reach| reach.min(weapon));
        let used = |target| ZoneEvent::AbilityUsed {
            source,
            target,
            ability: ability.id,
        };
        // The aim is measured from the launch point; a shot leaves the hand the skeleton holds
        // out and flies to where that aim ends.
        let launch = self.launch_point(source)?;
        if let Some(kind) = ability.projectile {
            let from = self.fight_shot_origin(player_id, kit).unwrap_or(launch);
            let to = match cast.ground {
                Some(ground) => ground,
                None => {
                    self.fight_target(player_id, kit, cast.help, aim, launch, range, kind.speed())
                }
            };
            self.notify_units([Some(source), None], used(None));
            let delta = sub(to, from);
            let shots = i32::from(cast.shots.max(1));
            for shot in 0..shots {
                let turn = (2 * shot - (shots - 1)) * cast.spread / 2;
                let delta = turned(delta, turn);
                self.shoot_toward(
                    source,
                    kind,
                    ability.id,
                    from,
                    along(from, delta, 1.0),
                    token,
                )?;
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
                let to = cast.ground.unwrap_or_else(|| {
                    self.fight_ground(player_id, launch, aim, distance.min(weapon))
                        .0
                });
                #[allow(clippy::cast_possible_truncation)]
                let reach = (libm::hypotf(to[0] - launch[0], to[2] - launch[2]).round() as i32)
                    .clamp(MIN_LEAP_UNITS.min(distance), distance);
                self.notify_units([Some(source), None], used(None));
                // Toward its ground point, which was placed before the aim moved on.
                let yaw = crate::trig::yaw_from_vector(
                    (to[0] - launch[0]).round() as i32,
                    (to[2] - launch[2]).round() as i32,
                )
                .unwrap_or(aim.yaw);
                self.leap(source, yaw, reach, ability.id)?;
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
                let (to, unit) = match cast.ground {
                    Some(ground) => (ground, None),
                    #[allow(clippy::cast_precision_loss)]
                    None => self.fight_ray(player_id, launch, aim.direction(), range as f32),
                };
                self.notify_units([Some(source), unit], used(unit));
                // On the ground itself the floor would shield every body around it.
                let above = [to[0], to[1] + crate::projectile::BURST_LIFT_UNITS, to[2]];
                let at = Some(crate::physics::to_units(above));
                self.accept_blow(source, unit, Blow::Ability { ability, token, at }, None);
                Ok(None)
            }
            _ => match ability.range {
                AbilityRange::Melee | AbilityRange::Units(_) => {
                    let Some(target) = self
                        .fight_pick(player_id, kit, cast.help, aim, launch, range)
                        .1
                    else {
                        return Ok(Some(ErrorCode::NoTarget));
                    };
                    if matches!(ability.effect, AbilityEffect::Reckoning { .. })
                        && self.harm_against(player_id, Some(target)) == 0
                    {
                        return Ok(Some(ErrorCode::InvalidTarget));
                    }
                    self.notify_units([Some(source), Some(target)], used(Some(target)));
                    let at = None;
                    self.accept_blow(
                        source,
                        Some(target),
                        Blow::Ability { ability, token, at },
                        None,
                    );
                    Ok(None)
                }
                AbilityRange::Friendly(_) => {
                    let target = self.fight_ally(player_id, kit, aim, launch, range);
                    self.notify_units([Some(source), target], used(target));
                    self.apply_player_effect(player_id, ability, target, now)?;
                    Ok(None)
                }
                AbilityRange::SelfCentred => {
                    self.notify_units([Some(source), None], used(None));
                    if exchange::strikes_others(ability.effect) {
                        let at = None;
                        self.accept_blow(source, None, Blow::Ability { ability, token, at }, None);
                    } else {
                        self.apply_player_effect(player_id, ability, None, now)?;
                    }
                    Ok(None)
                }
            },
        }
    }

    /// Where a shot of the fighter's move in progress leaves, in zone units: the weapon the
    /// skeleton holds, or its main hand for a throw.
    fn fight_shot_origin(&self, player_id: PlayerId, kit: &FightKit) -> Option<[f32; 3]> {
        let stand = self.fight_stand(player_id)?;
        let player = self.players.get(&player_id)?;
        Some(in_units(player.fight.fighter.shot_origin(&kit.kit, &stand)))
    }

    /// The exact endpoint and optional aim candidate. An enemy player on the ray
    /// keeps the exact endpoint, even with a creature in the assistance cone.
    fn fight_pick(
        &self,
        player_id: PlayerId,
        kit: &FightKit,
        help: AimHelp,
        aim: FightAim,
        from: [f32; 3],
        range: i32,
    ) -> ([f32; 3], Option<EntityRef>) {
        #[allow(clippy::cast_precision_loss)]
        let (end, direct) = self.fight_ray(player_id, from, aim.direction(), range as f32);
        if matches!(direct, Some(EntityRef::Player(_))) {
            return (end, direct);
        }
        let helped = self.pick_in_cone(kit, help, aim, from, range, |unit| {
            matches!(unit, EntityRef::Creature(_)) && self.attackable_by_player(player_id, unit)
        });
        (end, helped)
    }

    /// Prefer a valid selected ally, then the ally nearest the reticle. None means self.
    fn fight_ally(
        &self,
        player_id: PlayerId,
        kit: &FightKit,
        aim: FightAim,
        from: [f32; 3],
        range: i32,
    ) -> Option<EntityRef> {
        let eligible = |unit| matches!(unit, EntityRef::Player(id) if matches!(self.ally_refusal(player_id, id, range), Ok(None)));
        self.players
            .get(&player_id)?
            .target
            .filter(|&unit| eligible(unit))
            .or_else(|| self.pick_in_cone(kit, AimHelp::Sticky, aim, from, range, eligible))
    }

    fn pick_in_cone(
        &self,
        kit: &FightKit,
        help: AimHelp,
        aim: FightAim,
        from: [f32; 3],
        range: i32,
        eligible: impl Fn(EntityRef) -> bool,
    ) -> Option<EntityRef> {
        let tuning = &kit.kit.tuning;
        let cone = match help {
            AimHelp::Exact => return None,
            AimHelp::Magnet => tuning.magnet_degrees,
            AimHelp::Sticky => tuning.sticky_degrees,
        };
        let cosine = libm::cosf(f32::from(cone).to_radians());
        let direction = aim.direction();
        #[allow(clippy::cast_precision_loss)]
        let reach = range as f32;
        let origin = crate::physics::to_units(from);
        // (cosine off the line, distance, unit) of the best so far.
        let mut best: Option<(f32, f32, EntityRef)> = None;
        for unit in self.interest.near(origin[0], origin[2], range) {
            if !eligible(unit) {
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
        kit: &FightKit,
        help: AimHelp,
        aim: FightAim,
        from: [f32; 3],
        range: i32,
        speed: f32,
    ) -> [f32; 3] {
        let (end, picked) = self.fight_pick(player_id, kit, help, aim, from, range);
        if let Some(unit @ EntityRef::Creature(_)) = picked
            && let Some(at) = self.unit_aim(unit)
        {
            // Lead its walk over the shot's flight; its rise and fall are not led.
            let velocity = self.world.body(body_id(unit)).map_or([0.0, 0.0], |body| {
                let velocity = body.velocity();
                #[allow(clippy::cast_precision_loss)]
                let units =
                    |subunits: i32| subunits as f32 / crate::physics::SUBUNITS_PER_UNIT as f32;
                [units(velocity.x), units(velocity.z)]
            });
            let ticks = length(sub(at, from)) / speed.max(1.0);
            return [
                at[0] + velocity[0] * ticks,
                at[1],
                at[2] + velocity[1] * ticks,
            ];
        }
        end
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
            let Some(ahead) = ray_depth(from, direction, at, limit) else {
                continue;
            };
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
    pub(crate) fn fight_ground(
        &self,
        player_id: PlayerId,
        from: [f32; 3],
        aim: FightAim,
        range: i32,
    ) -> ([f32; 3], u8) {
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
            return (along(from, direction, hit.fraction * reach), 1);
        }
        let end = along(from, direction, reach);
        let point = match solid(end, [0.0, -GROUND_PROBE_UNITS, 0.0]) {
            Some(hit) => [end[0], end[1] - hit.fraction * GROUND_PROBE_UNITS, end[2]],
            None => end,
        };
        (point, 2)
    }

    /// How `player_id`'s fighter scales this tick's walk: the keys are measured from its
    /// heading, give only the share of running speed its move leaves (the fighter slows backing
    /// off itself, so every way runs at the run speed before it), steer less in the air, and
    /// its motion's step carries the body along its facing unless a body stands directly ahead.
    /// `None` outside the fresh rules, where the walk is the zone's alone.
    pub(crate) fn fight_walk(&self, player_id: PlayerId, state: &PlayerState) -> Option<FightWalk> {
        self.content.fight_rules()?;
        let steer = self
            .fight_frames
            .get(&player_id)
            .and_then(|frame| frame.steer)
            .unwrap_or(Steer {
                move_share: 1.0,
                air_control: 1.0,
                ..Steer::default()
            });
        #[allow(clippy::cast_possible_truncation)]
        let thousandths = |share: f32| libm::roundf(share.clamp(0.0, 1.0) * 1_000.0) as i32;
        Some(FightWalk {
            heading: state.fight.walks(state.facing),
            share: thousandths(steer.move_share),
            air: thousandths(steer.air_control),
            step: self.fight_step(player_id, state, steer.step_ahead),
        })
    }

    /// The motion's step of `metres` this tick as a velocity along the facing; none when
    /// another body stands directly ahead.
    fn fight_step(&self, player_id: PlayerId, state: &PlayerState, metres: f32) -> [i32; 2] {
        if metres == 0.0 || !state.is_alive() {
            return [0, 0];
        }
        let unit = EntityRef::Player(player_id);
        let Some(body) = self.world.body(body_id(unit)) else {
            return [0, 0];
        };
        let (at, radius) = (body.position(), body.half_extents().x);
        let (x, z) = crate::trig::direction(state.facing);
        let blocked = self
            .interest
            .near(at.x, at.z, STEP_NEAR_UNITS)
            .into_iter()
            .filter(|&other| other != unit)
            .any(|other| {
                let standing = match other {
                    EntityRef::Player(_) | EntityRef::Creature(_) => self.unit_alive_now(other),
                    EntityRef::Npc(_) | EntityRef::Minion(_) => true,
                };
                let Some(body) = self.world.body(body_id(other)).filter(|_| standing) else {
                    return false;
                };
                let (theirs, wide) = (body.position(), body.half_extents().x);
                let delta = [i64::from(theirs.x - at.x), i64::from(theirs.z - at.z)];
                let clearance = match other {
                    EntityRef::Creature(id) => self.foe_kind(id).map_or(0, separation),
                    _ => 0,
                };
                let gap = i64::from((radius + wide + STEP_GAP_UNITS).max(clearance));
                delta[0] * delta[0] + delta[1] * delta[1] < gap * gap
                    && delta[0] * i64::from(x) + delta[1] * i64::from(z) > 0
            });
        if blocked {
            return [0, 0];
        }
        // The step is written for a body of the reference height.
        let speed = subunits(metres * (HEIGHT / sim_fight::figure::REFERENCE_HEIGHT));
        [
            crate::trig::checked_scale(speed, x).unwrap_or(0),
            crate::trig::checked_scale(speed, z).unwrap_or(0),
        ]
    }

    pub(crate) fn fight_bar(&self, player: &PlayerState) -> Option<FightBar> {
        let rules = self.content.fight_rules()?;
        let arms = arms_of(rules, &player.equipment);
        let fighter = &player.fight.fighter;
        Some(FightBar {
            weapon: arms.weapon.map(crate::FightWeapon::index),
            shield: arms.shield,
            chain: if fighter.chain_window > 0 {
                fighter.chain
            } else {
                0
            },
            charge: fighter.charge,
            opening: fighter.opening,
            ring: fighter.ring,
            aiming: fighter.aiming(),
        })
    }

    /// The local host uses the same slot builder as a connected client.
    #[must_use]
    pub fn fight_view(&self, player_id: PlayerId) -> Option<FightView> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        let max = player
            .class
            .map_or(0, |choice| choice.class.resource().max(player.level));
        Some(self.fight_bar(player)?.view(
            kit_of(rules, player),
            [player.resource.value, max],
            &player.cooldowns,
        ))
    }

    /// What `player_id`'s body shows whoever watches it ([`FightTell`]); `None` outside the
    /// fresh rules or for a player not here.
    #[must_use]
    pub fn fight_tell(&self, player_id: PlayerId) -> Option<FightTell> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        let kit = kit_of(rules, player);
        let fighter = &player.fight.fighter;
        let carried = self
            .forced
            .get(&EntityRef::Player(player_id))
            .is_some_and(|forced| forced.moving.is_some());
        let grounded = !fighter.body.air;
        Some(FightTell {
            arms: kit.arms,
            class: kit.class,
            doing: fighter.act.as_ref().map(|act| (act.mv, act.tick)),
            committed: fighter.committed(&kit.kit),
            basic: fighter.next_basic(&kit.kit, grounded),
            recovery: fighter.recovery,
            lock: fighter.lock,
            waiting: fighter.queued.is_some(),
            charge: fighter.charge,
            held: fighter.body.stunned || fighter.body.rolling.is_some() || carried,
            grounded,
            roll_ready: player.roll == crate::Roll::Ready,
        })
    }

    /// The statuses on `unit` as a fighter beside it sees them (#1906): a projection shows a
    /// selected target's alone, and a fighter under the fresh rules selects nobody. Empty
    /// outside the fresh rules and for a unit that carries none.
    #[must_use]
    pub fn fight_statuses(&self, unit: EntityRef) -> Vec<crate::AuraView> {
        if self.content.fight_rules().is_none() {
            return Vec::new();
        }
        let auras = match unit {
            EntityRef::Player(id) => self.players.get(&id).map(|player| &player.auras),
            EntityRef::Creature(id) => self.creatures.get(&id).map(|creature| &creature.auras),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        };
        auras.map_or_else(Vec::new, |auras| crate::projection::aura_views(auras))
    }

    /// The units `player_id`'s moves and abilities hurt this tick, each with what it came from
    /// and the health it took (#1906): a fight's own account of its damage. Empty outside the
    /// fresh rules. Never canonical.
    #[must_use]
    pub fn fight_hits(&self, player_id: PlayerId) -> &[FightHit] {
        self.fight_frames
            .get(&player_id)
            .map_or(&[], |frame| frame.hits.as_slice())
    }

    /// A fighter's skeleton as the zone has it this tick ([`FightSkeleton`]): its capsules, its
    /// weapon's line or lines, its shield's disc, and the lines its limb swept during this
    /// tick's cut. `None` outside the fresh rules or for a player not here.
    #[must_use]
    pub fn fight_skeleton(&self, player_id: PlayerId) -> Option<FightSkeleton> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        let kit = kit_of(rules, player);
        let stand = self.fight_stand(player_id)?;
        let parts = player.fight.fighter.parts(&kit.kit, &stand);
        let frame = self.fight_frames.get(&player_id);
        let fighter = &player.fight.fighter;
        Some(FightSkeleton {
            at_rest: at_rest(fighter),
            clip: player
                .fight
                .fighter
                .clip_sample(&kit.kit)
                .map(|id| (id, stand.forward)),
            arms: kit.arms,
            models: models_of(kit.arms, &player.equipment),
            parts: parts_in_units(&parts),
            swept: frame.map(|frame| frame.swept.clone()).unwrap_or_default(),
            sweep_radius: frame.map_or(0., |frame| frame.sweep_radius),
            swept_lines: frame.map_or(1, |frame| frame.swept_lines.max(1)),
        })
    }

    /// Every fighter's skeleton this tick, by player ID: all a client draws of the zone's fresh
    /// fighters. Empty outside the fresh rules.
    #[must_use]
    pub fn fight_skeletons(&self) -> Vec<(PlayerId, FightSkeleton)> {
        if self.content.fight_rules().is_none() {
            return Vec::new();
        }
        self.players
            .keys()
            .filter_map(|&player_id| Some((player_id, self.fight_skeleton(player_id)?)))
            .collect()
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
        let kit = kit_of(rules, self.players.get(&player_id)?);
        let from = self.launch_point(EntityRef::Player(player_id)).ok()?;
        reticle_aim(from, eye, toward, |start, direction| {
            #[allow(clippy::cast_precision_loss)]
            self.fight_ray(player_id, start, direction, weapon_range(kit) as f32)
                .0
        })
    }

    /// What `input` would aim at along `aim` right now, for the fighter's reticle: the unit a
    /// helped aim picks, and for a placed slot the ground point with its effect's radius
    /// (units). `None` outside the fresh rules, or for an input that looses nothing.
    #[must_use]
    pub fn fight_aim_preview(
        &self,
        player_id: PlayerId,
        input: FightInput,
        aim: FightAim,
    ) -> Option<FightAimPreview> {
        let rules = self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        let kit = kit_of(rules, player);
        let source = EntityRef::Player(player_id);
        let fighter = &player.fight.fighter;
        let (named, placed) = match input {
            FightInput::Basic => {
                let step = if fighter.chain_window > 0 {
                    fighter.chain.min(2)
                } else {
                    0
                };
                (MoveRef::Chain(step), false)
            }
            FightInput::Hold | FightInput::Release => {
                let tiers = kit.kit.weapon.charged.len();
                (
                    MoveRef::Charged(u8::try_from(tiers.checked_sub(1)?).ok()?),
                    false,
                )
            }
            FightInput::Ability(slot) | FightInput::Place(slot) => (
                MoveRef::Slot {
                    slot,
                    empowered: false,
                },
                kit.kit.slots.get(usize::from(slot))?.placed,
            ),
            FightInput::BasicUp | FightInput::Cancel | FightInput::Aim => return None,
        };
        let help = kit.kit.mv(named)?.aim;
        let ability = crate::ability_by_id(kit.ability(named)?)?;
        let weapon = weapon_range(kit);
        let range = ability
            .range
            .reach()
            .map_or(weapon, |reach| reach.min(weapon));
        let from = self.launch_point(source).ok()?;
        if placed {
            let (reach, radius) = placement(kit, ability);
            let ground = self.fight_ground(player_id, from, aim, reach).0;
            return Some(FightAimPreview {
                unit: None,
                ground: Some((crate::physics::to_units(ground), radius)),
            });
        }
        Some(FightAimPreview {
            unit: if ability.is_friendly() {
                self.fight_ally(player_id, kit, aim, from, range)
            } else {
                self.fight_pick(player_id, kit, help, aim, from, range).1
            },
            ground: None,
        })
    }
}

/// Shared by the actual cast, the local preview and both connected clients.
fn placement(kit: &FightKit, ability: &Ability) -> (i32, i32) {
    let weapon = weapon_range(kit);
    let reach = ability.range.reach().map_or(weapon, |own| own.min(weapon));
    match ability.effect {
        AbilityEffect::Leap {
            distance, radius, ..
        } => (distance.min(weapon), radius),
        AbilityEffect::Blast { radius, .. } => (reach, radius),
        _ => (reach, 0),
    }
}

/// How far a kit's shots fly and its aim reaches, in units.
fn weapon_range(kit: &FightKit) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let units = libm::roundf(kit.kit.weapon.range * UNITS) as i32;
    units.max(1)
}

/// The fighters' frames of a zone, by player.
pub(crate) type FightFrames = BTreeMap<PlayerId, FightFrame>;

// ---------------------------------------------------------------------------------------------
// Foes (#1916, Atlas 5.2.i1916): the creatures that fight on a skeleton.
//
// A creature whose template names a foe ([`crate::ZoneContent::foe`]) fights, in a zone that
// binds the fresh rules, by its foe's body and attacks alone: `sim_fight::Foe` owns the body,
// the attack's motion or lunge and what its blow touches. The zone's creature AI keeps *when*
// it attacks (target, approach to the foe's reach, cooldown and the heavy choice, read from the
// foe's data through [`FoeRules`]) and calls [`ZoneSimulation::foe_begin`]; this adapter ticks
// the attack ([`ZoneSimulation::advance_foe`]) and answers what it lands through the zone's own
// damage, reactions and death. The earlier creature attack never runs for such a creature.
// ---------------------------------------------------------------------------------------------

/// A creature's state under the fresh rules (#1916): its foe's, whole, so a replay continues
/// mid-attack. A creature outside those rules, or one that names no foe, carries it at rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoeState {
    pub foe: sim_fight::Foe,
}

// The state holds floats, none of them ever NaN ([`FoeState::is_valid`] refuses a recovered
// one), so equality is total.
impl Eq for FoeState {}

impl Default for FoeState {
    fn default() -> Self {
        Self::REST
    }
}

impl FoeState {
    /// A creature that never fought as a foe.
    pub const REST: Self = Self {
        foe: sim_fight::Foe::REST,
    };

    /// Out of the fight: its attack is called off and it is no longer braced.
    pub(crate) fn rest(&mut self) {
        self.foe.cancel();
        self.foe.braced = false;
    }

    /// Whether nothing ever ran: what every creature that fights by its own body carries.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        *self == Self::default()
    }

    /// Whether a recovered state is reachable. Whether its creature is a foe is the zone's to
    /// check.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let foe = &self.foe;
        let share = |value: f32| (0.0..=1.0).contains(&value);
        let act = foe.act.as_ref().is_none_or(|act| {
            act.from_pose
                .as_ref()
                .is_none_or(|pose| pose.iter().all(|value| value.is_finite()))
                && act
                    .ring
                    .as_ref()
                    .is_none_or(|ring| ring.iter().all(|value| value.is_finite()))
        });
        act && share(foe.crouch)
            && share(foe.lunge)
            && share(foe.moving)
            && foe.gait.is_finite()
            && (foe.alive || (foe.act.is_none() && !foe.braced))
    }

    /// Whether its attack side still has something to run: an attack, a crouch or stretch
    /// easing off, a flinch.
    #[must_use]
    pub(crate) fn is_running(&self) -> bool {
        let foe = &self.foe;
        foe.act.is_some() || foe.crouch > 0.0 || foe.lunge > 0.0 || foe.flinch > 0
    }
}

// Leave room for the outstretched muzzle and the target's body during both
// the lunge and a fighter's advancing cut. Ordinary walking still uses physics.
fn separation(kind: &sim_fight::FoeKind) -> i32 {
    if kind.sampled_wolf { 104 } else { 0 }
}

/// What a creature's AI reads of the foe it is (#1916), in zone terms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FoeRules {
    /// Minimum centre separation at the end of an attack, in zone units.
    pub(crate) separation: i32,
    /// How near (centre to centre, units) it comes before it attacks.
    pub(crate) reach: i32,
    /// How fast it closes in, subunits a tick.
    pub(crate) speed: i32,
    /// Ticks after an attack began before the next may, at least and at most.
    pub(crate) cooldown: [u16; 2],
    /// The share of its attacks that are its heavy one, in percent.
    pub(crate) heavy_percent: u8,
}

/// How a foe's body moves this tick (#1916).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FoeMove {
    /// No attack is in progress: the AI chases.
    pub(crate) free: bool,
    /// Its facing this tick, turned toward its target as fast as its foe allows.
    pub(crate) facing: Option<u16>,
    /// Where the attack carries it this tick, subunits a tick.
    pub(crate) velocity: [i32; 2],
}

/// A heavy blow's ground ring, in zone units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoeRing {
    pub centre: [f32; 3],
    pub radius: f32,
    /// How far the blow has wound up, from 0 to 1.
    pub fill: f32,
}

/// A foe's body as the zone has it this tick, in zone units: what a client draws the creature
/// from, with nothing of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct FoeSkeleton {
    /// Source pose and root, in metres, for an authored animal.
    pub pose: Option<sim_fight::wolf::Pose>,
    /// The actual biting volume tested on this tick, in zone units.
    pub bite: Option<Capsule>,
    /// Which foe it is: `bandit`, `brute`, `wolf`.
    pub foe: &'static str,
    /// What an attack lands on, and what each capsule is.
    pub capsules: Vec<Capsule>,
    pub parts: Vec<sim_fight::figure::Part>,
    /// A crossbow rests along the two hands. A club extends from grip to tip.
    pub crossbow: bool,
    pub weapon: Option<Line>,
    /// The lines its weapon lay along through this tick's cut, sample by sample.
    pub swept: Vec<Line>,
    /// A heavy blow's ring while it winds up.
    pub ring: Option<FoeRing>,
    pub alive: bool,
}

/// The weapon lines or biting capsule tested this tick, by creature (never canonical).
pub(crate) type FoeFrames = BTreeMap<crate::CreatureId, FoeFrame>;

#[derive(Clone, Debug, Default)]
pub(crate) struct FoeFrame {
    swept: Vec<Line>,
    bite: Option<Capsule>,
}

/// A posed body for the hurt volumes: a fighter's skeleton or a foe's body (#1916).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FightBody(sim_fight::foe::FoeFigure);

impl FightBody {
    /// Preserve the source shape until placement. A humanoid's bone count is
    /// not a capacity limit for other rigs.
    pub(crate) fn volumes(&self) -> impl Iterator<Item = (Capsule, sim_fight::figure::Part)> + '_ {
        let capsules = self.0.capsules();
        let parts = self.0.parts();
        assert_eq!(capsules.len(), parts.len());
        assert!(capsules.len() <= crate::hurt::MAX_VOLUMES);
        capsules
            .iter()
            .map(capsule_in_units)
            .zip(parts.iter().copied())
    }
}

/// A zone contact or hurt capsule in the fight rules’ metres.
#[allow(clippy::cast_precision_loss)]
fn capsule_in_metres([a, b]: [[i32; 3]; 2], radius: i32) -> Capsule {
    Capsule {
        a: in_metres(a.map(|axis| axis as f32)),
        b: in_metres(b.map(|axis| axis as f32)),
        r: radius as f32 / UNITS,
    }
}

fn capsule_in_units(capsule: &Capsule) -> Capsule {
    Capsule {
        a: in_units(capsule.a),
        b: in_units(capsule.b),
        r: capsule.r * UNITS,
    }
}

/// Metres a tick as subunits a tick.
fn subunits(metres: f32) -> i32 {
    #[allow(clippy::cast_precision_loss)]
    let per_metre = UNITS * crate::physics::SUBUNITS_PER_UNIT as f32;
    #[allow(clippy::cast_possible_truncation)]
    let whole = libm::roundf(metres * per_metre) as i32;
    whole
}

impl ZoneSimulation {
    /// The foe `creature_id` is under this zone's fresh rules (#1916), if it is one.
    fn foe_kind(&self, creature_id: crate::CreatureId) -> Option<&'static sim_fight::FoeKind> {
        let (_, template) = Self::creature_content(&self.content, creature_id).ok()?;
        self.content.foe(template.id)
    }

    /// What `creature_id`'s AI reads of the foe it is (#1916); `None` for a creature that fights
    /// by its own body.
    pub(crate) fn foe_rules(&self, creature_id: crate::CreatureId) -> Option<FoeRules> {
        let kind = self.foe_kind(creature_id)?;
        #[allow(clippy::cast_possible_truncation)]
        let reach = libm::roundf(kind.reach * UNITS) as i32;
        Some(FoeRules {
            separation: separation(kind),
            reach,
            speed: subunits(kind.speed / f32::from(crate::TICK_HZ)),
            cooldown: kind.cooldown,
            heavy_percent: kind.heavy_percent,
        })
    }

    /// Where a foe's body stands now for its fight rules.
    fn foe_stand(
        &self,
        creature_id: crate::CreatureId,
        kind: &sim_fight::FoeKind,
    ) -> Option<Stand> {
        let unit = EntityRef::Creature(creature_id);
        let body = self.world.body(body_id(unit))?;
        #[allow(clippy::cast_precision_loss)]
        let half = body.half_extents().y as f32;
        let [x, y, z] = body.exact_position();
        let facing = self.creatures.get(&creature_id)?.facing;
        Some(sim_fight::Foe::stand(
            kind,
            in_metres([x, y - half, z]),
            heading(facing),
        ))
    }

    /// How a foe's body moves this tick, toward a target in the direction `aim` (#1916): free to
    /// chase with no attack in progress, else turned and carried as its attack allows.
    pub(crate) fn foe_move(
        &self,
        creature_id: crate::CreatureId,
        aim: Option<u16>,
    ) -> Option<FoeMove> {
        let kind = self.foe_kind(creature_id)?;
        let creature = self.creatures.get(&creature_id)?;
        let steer = creature.foe.foe.steer(kind);
        let facing = aim.map(|aim| turned_toward(creature.facing, aim, steer.turn_rate));
        let [x, z] = heading(facing.unwrap_or(creature.facing));
        let ahead = subunits(steer.ahead);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let velocity = [
            libm::roundf(x * ahead as f32) as i32,
            libm::roundf(z * ahead as f32) as i32,
        ];
        Some(FoeMove {
            free: steer.free,
            facing,
            velocity,
        })
    }

    /// A foe's body walks `share` of a full walk this tick (#1916): its stride.
    pub(crate) fn foe_stride(&mut self, creature_id: crate::CreatureId, share: f32) {
        if let Some(kind) = self.foe_kind(creature_id)
            && let Some(creature) = self.creatures.get_mut(&creature_id)
        {
            creature.foe.foe.stride(kind, share);
        }
    }

    /// Whether a foe's attack is in progress (#1916).
    pub(crate) fn foe_busy(&self, creature_id: crate::CreatureId) -> bool {
        self.creatures
            .get(&creature_id)
            .is_some_and(|creature| creature.foe.foe.act.is_some())
    }

    /// The creature AI begins a foe's attack (#1916): its heavy one when `heavy` and it has one,
    /// else its first.
    pub(crate) fn foe_begin(&mut self, creature_id: crate::CreatureId, heavy: bool) -> bool {
        let Some(kind) = self.foe_kind(creature_id) else {
            return false;
        };
        let (Some(attack), Some(stand)) = (kind.pick(heavy), self.foe_stand(creature_id, kind))
        else {
            return false;
        };
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return false;
        };
        creature.foe.foe.begin(kind, attack, &stand);
        true
    }

    /// Whether `unit` is a heavy foe that a hit of `weight` neither interrupts nor throws now
    /// (#2115, #2145).
    fn shrugs(&self, unit: EntityRef, weight: sim_fight::Weight) -> bool {
        let EntityRef::Creature(id) = unit else {
            return false;
        };
        self.foe_kind(id)
            .zip(self.creatures.get(&id))
            .is_some_and(|(kind, creature)| creature.foe.foe.shrugs(kind, weight))
    }

    /// Whether `unit` shrugs off the ability that lands now (#2115): a fighter's move loosed it at
    /// a heavy foe.
    pub(crate) fn shrugs_ability(&self, unit: EntityRef) -> bool {
        let (Some((EntityRef::Player(_), ability)), Some(rules)) =
            (self.resolving_ability, self.content.fight_rules())
        else {
            return false;
        };
        self.shrugs(unit, rules.weight(ability))
    }

    /// A foe was staggered, stunned or thrown, by whatever did it: a heavy one is braced (#2145).
    pub(crate) fn foe_interrupted(&mut self, creature_id: crate::CreatureId) {
        if let Some(kind) = self.foe_kind(creature_id)
            && let Some(creature) = self.creatures.get_mut(&creature_id)
        {
            creature.foe.foe.on_interrupted(kind);
        }
    }

    /// A blow landed on a foe (#1916): it flinches.
    pub(crate) fn foe_hurt(&mut self, creature_id: crate::CreatureId) {
        if let Some(kind) = self.foe_kind(creature_id)
            && let Some(creature) = self.creatures.get_mut(&creature_id)
        {
            creature.foe.foe.on_hurt(kind);
        }
    }

    /// A foe died (#1916): it drops its attack and falls.
    pub(crate) fn foe_died(&mut self, creature_id: crate::CreatureId) {
        if self.foe_kind(creature_id).is_some()
            && let Some(creature) = self.creatures.get_mut(&creature_id)
        {
            creature.foe.foe.on_death();
        }
    }

    /// One tick of a foe's attack (#1916), after the bodies moved: it moves on where the body
    /// now stands, and what it lands is answered. `stopped` calls the attack off (its fight is
    /// over or it casts); `stunned` ends it and sags the body.
    pub(crate) fn advance_foe(
        &mut self,
        creature_id: crate::CreatureId,
        stopped: bool,
        stunned: bool,
    ) -> Result<(), ZoneError> {
        self.foe_frames.remove(&creature_id);
        let Some(kind) = self.foe_kind(creature_id) else {
            return Ok(());
        };
        let Some(stand) = self.foe_stand(creature_id, kind) else {
            return Ok(());
        };
        self.tick_work.foe_attacks_ticked += 1;
        let tick = self.tick;
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return Ok(());
        };
        if stopped {
            creature.foe.foe.cancel();
        }
        // A chill (#1771) holds the attack on some ticks, as it holds any wind-up.
        let held = crate::synergy::windup_held(&creature.auras, tick);
        let mut events = Vec::new();
        creature.foe.foe.tick(
            kind,
            &sim_fight::FoeFacts {
                stand,
                stunned,
                held,
            },
            &mut events,
        );
        for event in events {
            match event {
                sim_fight::FoeEvent::Cut { thick } => {
                    self.foe_cut(creature_id, kind, &stand, thick)?;
                }
                sim_fight::FoeEvent::Bite => self.foe_bite(creature_id, kind, &stand)?,
                sim_fight::FoeEvent::Ring { centre, radius } => {
                    self.foe_ring(creature_id, kind, centre, radius)?;
                }
            }
        }
        Ok(())
    }

    /// The units a foe fights: every player and minion on its threat table it may still hit.
    fn foe_targets(&self, creature_id: crate::CreatureId) -> Vec<EntityRef> {
        let source = EntityRef::Creature(creature_id);
        let Some(creature) = self.creatures.get(&creature_id) else {
            return Vec::new();
        };
        creature
            .threat
            .iter()
            .map(|entry| entry.entity)
            .filter(|&unit| match unit {
                EntityRef::Player(id) => self.players.get(&id).is_some_and(|p| p.is_alive()),
                EntityRef::Minion(id) => self.minions.contains_key(&id),
                EntityRef::Creature(_) | EntityRef::Npc(_) => false,
            })
            .filter(|&unit| !self.combat_blocked(source, unit))
            .collect()
    }

    /// The attack in progress of `creature_id`, its index among its foe's.
    fn foe_attack(
        &self,
        creature_id: crate::CreatureId,
        kind: &'static sim_fight::FoeKind,
    ) -> Option<&'static sim_fight::foe::Attack> {
        kind.attack(self.creatures.get(&creature_id)?.foe.foe.act?.attack)
    }

    /// The blow a foe has begun lands on `target`, the one unit it strikes.
    fn foe_strikes(
        &mut self,
        creature_id: crate::CreatureId,
        kind: &'static sim_fight::FoeKind,
        target: EntityRef,
    ) -> Result<(), ZoneError> {
        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.foe.foe.struck(unit_code(target));
        }
        let Some(attack) = self.foe_attack(creature_id, kind) else {
            return Ok(());
        };
        self.foe_lands(
            creature_id,
            target,
            (attack.damage_percent, attack.reaction, attack.throw_cm),
        )
    }

    /// A foe's weapon cuts this tick: its line is sampled between the last tick's pose and this
    /// one's, and the first unit it fights that a sample touches, in sight, takes the blow.
    fn foe_cut(
        &mut self,
        creature_id: crate::CreatureId,
        kind: &'static sim_fight::FoeKind,
        stand: &Stand,
        thick: f32,
    ) -> Result<(), ZoneError> {
        let bodies: Vec<(EntityRef, Vec<Capsule>)> = self
            .foe_targets(creature_id)
            .into_iter()
            .filter_map(|unit| Some((unit, self.fight_body(unit, None)?)))
            .collect();
        self.tick_work.foe_cut_bodies += bodies.len();
        let eye = crate::physics::to_units(in_units([
            stand.feet[0],
            stand.feet[1] + SIGHT * stand.height,
            stand.feet[2],
        ]));
        let Some(mut foe) = self.creatures.get(&creature_id).map(|c| c.foe.foe) else {
            return Ok(());
        };
        let mut swept = Vec::new();
        let mut struck = None;
        for sample in 1..=sim_fight::SWEEP_STEPS {
            let Some(line) = foe.limb_line(kind, stand, sample) else {
                break;
            };
            self.tick_work.foe_sweep_samples += 1;
            swept.push(line.map(in_units));
            if !foe.may_strike() {
                continue;
            }
            for (unit, capsules) in &bodies {
                let Some(touch) = sim_fight::sweep::touch(line, capsules, thick) else {
                    continue;
                };
                let point = crate::physics::to_units(in_units(touch.point));
                if !self.sight_between(eye, point) {
                    continue;
                }
                foe.struck(unit_code(*unit));
                struck = Some(*unit);
                break;
            }
        }
        self.foe_frames.entry(creature_id).or_default().swept = swept;
        let Some(target) = struck else {
            return Ok(());
        };
        self.foe_strikes(creature_id, kind, target)
    }

    /// The striking part of an authored animal or monster clip at contact. Its
    /// descriptor gives the centre and radius in zone units. Resolve it against
    /// the same capsules as the sampled wolf's jaw, without a second hit roll.
    pub(crate) fn fight_creature_contact(
        &self,
        id: crate::CreatureId,
        target: EntityRef,
        heavy: bool,
    ) -> bool {
        let Some((point, radius)) = self.blow_ball(EntityRef::Creature(id), heavy) else {
            return false;
        };
        let contact = capsule_in_metres([point, point], radius);
        self.foe_touches(target, &contact)
    }

    fn foe_touches(&self, target: EntityRef, contact: &Capsule) -> bool {
        self.hurt_of(target).is_some_and(|body| {
            body.volumes().any(|volume| {
                let capsule = capsule_in_metres(volume.capsule.ends, volume.capsule.radius);
                sim_fight::sweep::touch([contact.a, contact.b], &[capsule], contact.r).is_some()
            })
        })
    }

    /// A foe's head is driven at its prey this tick: the prey, if the head meets its body.
    fn foe_bite(
        &mut self,
        creature_id: crate::CreatureId,
        kind: &'static sim_fight::FoeKind,
        stand: &Stand,
    ) -> Result<(), ZoneError> {
        let Some(head) = self
            .creatures
            .get(&creature_id)
            .and_then(|creature| creature.foe.foe.head(kind, stand))
        else {
            return Ok(());
        };
        self.foe_frames.entry(creature_id).or_default().bite = Some(capsule_in_units(&head));
        let Some(prey) = self.smoke_view(creature_id) else {
            return Ok(());
        };
        if !self.foe_targets(creature_id).contains(&prey) {
            return Ok(());
        }
        if !self.foe_touches(prey, &head) {
            return Ok(());
        }
        self.foe_strikes(creature_id, kind, prey)
    }

    /// A heavy blow's ring lands: every unit the foe fights that stands on the ground inside
    /// it, but the one its weapon struck.
    fn foe_ring(
        &mut self,
        creature_id: crate::CreatureId,
        kind: &'static sim_fight::FoeKind,
        centre: V,
        radius: f32,
    ) -> Result<(), ZoneError> {
        let Some(ring) = self
            .foe_attack(creature_id, kind)
            .and_then(|attack| attack.ring)
        else {
            return Ok(());
        };
        let struck = self
            .creatures
            .get(&creature_id)
            .and_then(|creature| creature.foe.foe.struck_unit());
        let centre = in_units(centre);
        let reach = radius * UNITS;
        for unit in self.foe_targets(creature_id) {
            if struck == Some(unit_code(unit)) {
                continue;
            }
            // A body in the air (a jump) is over the ring.
            let aloft = matches!(unit, EntityRef::Player(id)
                if self.players.get(&id).is_some_and(|p| p.fight.fighter.body.air));
            let Ok(at) = self.unit_position(unit) else {
                continue;
            };
            #[allow(clippy::cast_precision_loss)]
            let off = libm::hypotf(at[0] as f32 - centre[0], at[2] as f32 - centre[2]);
            if aloft || off > reach {
                continue;
            }
            self.foe_lands(
                creature_id,
                unit,
                (ring.damage_percent, ring.reaction, ring.throw_cm),
            )?;
        }
        Ok(())
    }

    /// A foe's blow meets `target`: it is accepted there at the creature's damage by the blow's
    /// share, without a miss or a critical, with its throw. A roll's middle lets it pass.
    fn foe_lands(
        &mut self,
        creature_id: crate::CreatureId,
        target: EntityRef,
        (percent, reaction, throw_cm): (u16, Reaction, u32),
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Creature(creature_id);
        let content = std::sync::Arc::clone(&self.content);
        let (_, template) = Self::creature_content(&content, creature_id)?;
        if let EntityRef::Player(player_id) = target
            && self.rolls_through(player_id)
        {
            self.notify(player_id, ZoneEvent::Miss { source, target });
            return Ok(());
        }
        let Some(level) = self.creatures.get(&creature_id).map(|c| c.level) else {
            return Ok(());
        };
        let base = self.landed_damage(source, template.damage_at(level));
        let amount = (base * u32::from(percent) / 100).max(1);
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return Ok(());
        };
        let amount = creature.scale_damage(&content, template.id, amount);
        creature.combat_timer = crate::unit::COMBAT_LINGER_TICKS;
        self.accept_blow(
            source,
            Some(target),
            Blow::Foe {
                amount,
                reaction,
                throw_cm,
            },
            None,
        );
        Ok(())
    }

    /// The capsules of a foe's body with its body centred at `centre` (units), in zone units:
    /// its hurt volumes (#1916). `None` for a creature that keeps its own body.
    fn foe_body(&self, creature_id: crate::CreatureId, centre: [f32; 3]) -> Option<FightBody> {
        let kind = self.foe_kind(creature_id)?;
        let creature = self.creatures.get(&creature_id)?;
        #[allow(clippy::cast_precision_loss)]
        let half = self
            .world
            .body(body_id(EntityRef::Creature(creature_id)))?
            .half_extents()
            .y as f32;
        let feet = [centre[0], centre[1] - half, centre[2]];
        let stand = sim_fight::Foe::stand(kind, in_metres(feet), heading(creature.facing));
        Some(FightBody(creature.foe.foe.figure_during(
            kind,
            &stand,
            creature.special_progress(),
        )))
    }

    /// How far (units) from its feet's axis a foe's body may reach (#1916): twice its height, a
    /// bound for its hurt volumes. `None` for any other unit.
    pub(crate) fn foe_extent(&self, unit: EntityRef) -> Option<i32> {
        let EntityRef::Creature(creature_id) = unit else {
            return None;
        };
        let kind = self.foe_kind(creature_id)?;
        #[allow(clippy::cast_possible_truncation)]
        let extent = libm::roundf(2.0 * kind.height() * UNITS) as i32;
        Some(extent)
    }

    /// Every foe's body this tick, by creature ID (#1916): all a client draws of the zone's
    /// creatures that fight on a skeleton, the fallen among them. Empty outside the fresh rules.
    #[must_use]
    pub fn foe_skeletons(&self) -> Vec<(crate::CreatureId, FoeSkeleton)> {
        if self.content.fight_rules().is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (&creature_id, creature) in self.creatures.iter() {
            let Some(kind) = self.foe_kind(creature_id) else {
                continue;
            };
            let (stand, foe) = match creature.life {
                crate::creature::Life::Alive => {
                    let Some(stand) = self.foe_stand(creature_id, kind) else {
                        continue;
                    };
                    (stand, creature.foe.foe)
                }
                crate::creature::Life::Corpse { died_at, position } => {
                    let Ok((_, template)) = Self::creature_content(&self.content, creature_id)
                    else {
                        continue;
                    };
                    #[allow(clippy::cast_precision_loss)]
                    let feet = [
                        position[0] as f32,
                        (position[1] - template.half_extents[1]) as f32,
                        position[2] as f32,
                    ];
                    let mut foe = creature.foe.foe;
                    foe.on_death();
                    foe.fallen =
                        u16::try_from(self.tick.saturating_sub(died_at)).unwrap_or(u16::MAX);
                    (
                        sim_fight::Foe::stand(kind, in_metres(feet), heading(creature.facing)),
                        foe,
                    )
                }
                crate::creature::Life::Despawned { .. } => continue,
            };
            let figure = foe.figure_during(kind, &stand, creature.special_progress());
            let ring = foe.ring(kind).map(|ring| FoeRing {
                centre: in_units(ring.centre),
                radius: ring.radius * UNITS,
                fill: ring.fill,
            });
            out.push((
                creature_id,
                foe_picture(
                    kind,
                    figure,
                    foe.wolf_pose(kind, &stand),
                    ring,
                    foe.alive,
                    creature.bracing_crossbow(),
                    self.foe_frames.get(&creature_id),
                ),
            ));
        }
        out
    }
}

/// A foe's name, as its data writes it.
fn kind_name(kind: &'static sim_fight::FoeKind) -> &'static str {
    kind.name.as_str()
}

/// Public animation data only. The entity index refers to this projection's visible prefix.
/// Motion channels include any blend from an interrupted pose. No hit ledger is replicated.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FoePose {
    pub index: u8,
    pub kind: u8,
    pub half_height: u16,
    pub alive: bool,
    pub motion: FoeMotion,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FoeMotion {
    Humanoid {
        crossbow: bool,
        angles: [i16; sim_fight::figure::CHANNELS],
        ring: Option<([i32; 3], u16, u16)>,
    },
    Wolf {
        sampled: bool,
        stride: u32,
        shares: [u8; 3],
        fallen: u16,
        flinch: u8,
        attack: Option<(u8, u16)>,
    },
}

impl FoePose {
    #[must_use]
    pub const fn crossbow(&self) -> bool {
        matches!(self.motion, FoeMotion::Humanoid { crossbow: true, .. })
    }

    #[must_use]
    pub fn kind(&self) -> Option<&'static sim_fight::FoeKind> {
        let rules = if matches!(self.motion, FoeMotion::Wolf { sampled: true, .. }) {
            crate::content::fight::authored_rules()
        } else {
            crate::fight_rules()
        };
        let kind = rules.foe(rules.foe_names().nth(usize::from(self.kind))?)?;
        match (&kind.build, &self.motion) {
            (sim_fight::foe::Build::Humanoid { .. }, FoeMotion::Humanoid { .. }) => Some(kind),
            (sim_fight::foe::Build::Wolf, FoeMotion::Wolf { attack, stride, .. }) => {
                if !f32::from_bits(*stride).is_finite() {
                    return None;
                }
                if let Some((id, tick)) = attack
                    && *tick > kind.attack(*id)?.ticks()
                {
                    return None;
                }
                Some(kind)
            }
            _ => None,
        }
    }

    /// Fit a humanoid to a model whose root will be scaled to the foe's height.
    #[must_use]
    pub fn local_parts(&self, bind_height: f32) -> Option<Parts> {
        let kind = self.kind()?;
        let stand = Stand::new([0.; 3], [0., 1.], bind_height);
        Some(parts_in_units(&self.humanoid(kind, &stand)?))
    }

    /// The clip alone for a client that interpolates the animal's root.
    #[must_use]
    pub fn wolf_clip(&self) -> Option<sim_fight::wolf::Pose> {
        let kind = self.kind()?;
        self.wolf()?
            .wolf_pose(kind, &sim_fight::Foe::stand(kind, [0.; 3], [0., 1.]))
    }

    fn wolf(&self) -> Option<sim_fight::Foe> {
        let FoeMotion::Wolf {
            stride,
            shares,
            fallen,
            flinch,
            attack,
            ..
        } = &self.motion
        else {
            return None;
        };
        let [moving, crouch, lunge] = shares.map(|v| f32::from(v) / 255.);
        let foe = sim_fight::Foe {
            alive: self.alive,
            gait: f32::from_bits(*stride),
            moving,
            crouch,
            lunge,
            fallen: *fallen,
            flinch: *flinch,
            act: attack.map(|(attack, tick)| sim_fight::foe::FoeAct {
                attack,
                tick,
                from_pose: None,
                struck: None,
                ring: None,
            }),
            ..sim_fight::Foe::REST
        };
        Some(foe)
    }

    fn humanoid(&self, kind: &sim_fight::FoeKind, stand: &Stand) -> Option<Parts> {
        let sim_fight::foe::Build::Humanoid { gear, .. } = &kind.build else {
            return None;
        };
        let FoeMotion::Humanoid { angles, .. } = &self.motion else {
            return None;
        };
        Some(sim_fight::figure::parts(
            &angles.map(|a| f32::from(a) / 16.),
            stand,
            gear,
        ))
    }

    /// The public pose at the projected creature's feet.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn skeleton(
        &self,
        entities: &[crate::EntitySnapshot],
    ) -> Option<(crate::CreatureId, FoeSkeleton)> {
        let unit = entities.get(usize::from(self.index))?;
        let EntityRef::Creature(id) = unit.entity() else {
            return None;
        };
        let mut feet = unit.position.map(|p| p as f32);
        feet[1] -= f32::from(self.half_height);
        let kind = self.kind()?;
        let stand = sim_fight::Foe::stand(kind, in_metres(feet), heading(unit.facing));
        let (figure, pose, ring) = match &self.motion {
            FoeMotion::Humanoid { ring, .. } => (
                sim_fight::foe::FoeFigure::Humanoid(self.humanoid(kind, &stand)?),
                None,
                ring.map(|(centre, radius, fill)| FoeRing {
                    centre: centre.map(|v| v as f32),
                    radius: f32::from(radius),
                    fill: f32::from(fill) / 65535.,
                }),
            ),
            FoeMotion::Wolf { .. } => {
                let foe = self.wolf()?;
                (foe.figure(kind, &stand), foe.wolf_pose(kind, &stand), None)
            }
        };
        Some((
            id,
            foe_picture(kind, figure, pose, ring, self.alive, self.crossbow(), None),
        ))
    }
}

fn foe_picture(
    kind: &'static sim_fight::FoeKind,
    figure: sim_fight::foe::FoeFigure,
    pose: Option<sim_fight::wolf::Pose>,
    ring: Option<FoeRing>,
    alive: bool,
    crossbow: bool,
    frame: Option<&FoeFrame>,
) -> FoeSkeleton {
    let weapon = match &figure {
        sim_fight::foe::FoeFigure::Humanoid(parts) => {
            let line = if crossbow {
                [parts.hand, parts.off]
            } else {
                parts.weapon
            };
            Some(line.map(in_units))
        }
        _ => None,
    };
    FoeSkeleton {
        crossbow,
        pose,
        bite: frame.and_then(|frame| frame.bite),
        foe: kind_name(kind),
        capsules: figure.capsules().iter().map(capsule_in_units).collect(),
        parts: figure.parts().to_vec(),
        weapon,
        swept: frame.map(|frame| frame.swept.clone()).unwrap_or_default(),
        ring,
        alive,
    }
}

impl ZoneSimulation {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn foe_poses(&self, entities: &[crate::EntitySnapshot]) -> Vec<FoePose> {
        let Some(rules) = self.content.fight_rules() else {
            return Vec::new();
        };
        entities
            .iter()
            .enumerate()
            .filter_map(|(index, unit)| {
                let EntityRef::Creature(id) = unit.entity() else {
                    return None;
                };
                let kind = self.foe_kind(id)?;
                let creature = self.creatures.get(&id)?;
                let (_, template) = Self::creature_content(&self.content, id).ok()?;
                let mut foe = creature.foe.foe;
                if let crate::creature::Life::Corpse { died_at, .. } = creature.life {
                    foe.on_death();
                    foe.fallen =
                        u16::try_from(self.tick.saturating_sub(died_at)).unwrap_or(u16::MAX);
                }
                let motion = match &kind.build {
                    sim_fight::foe::Build::Humanoid { .. } => FoeMotion::Humanoid {
                        crossbow: creature.bracing_crossbow(),
                        angles: foe
                            .pose(kind, None, creature.special_progress())
                            .map(|a| (a * 16.).round() as i16),
                        ring: foe.ring(kind).map(|r| {
                            (
                                in_units(r.centre).map(|v| v.round() as i32),
                                (r.radius * UNITS).round() as u16,
                                (r.fill * 65535.).round() as u16,
                            )
                        }),
                    },
                    sim_fight::foe::Build::Wolf => FoeMotion::Wolf {
                        sampled: kind.sampled_wolf,
                        stride: foe.gait.to_bits(),
                        shares: [foe.moving, foe.crouch, foe.lunge]
                            .map(|s| (s * 255.).round() as u8),
                        fallen: foe.fallen,
                        flinch: foe.flinch,
                        attack: foe.act.map(|act| (act.attack, act.tick)),
                    },
                };
                Some(FoePose {
                    index: u8::try_from(index).ok()?,
                    kind: u8::try_from(rules.foe_names().position(|name| name == kind.name)?)
                        .ok()?,
                    half_height: u16::try_from(template.half_extents[1]).ok()?,
                    alive: foe.alive,
                    motion,
                })
            })
            .collect()
    }
}
