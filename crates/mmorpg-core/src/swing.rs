//! Timed swings and clashes (#679, Atlas 5.2.i679, 5.2.i679-2): arena combat first.
//!
//! A zone whose content carries [`TimedCombat`] (the Battle Royale practice arena) runs a
//! directed strike as a **timed swing** instead of resolving it in the tick its command
//! arrives. The command begins the swing: the strike's ordinary validation, cost, cooldowns
//! and guard release apply at once, and observers see [`crate::ZoneEvent::SwingBegan`], so an
//! opponent sees the wind-up coming. Then:
//!
//! - **Startup** ([`SwingTiming::startup_ms`]): the wind-up. Nothing is struck yet.
//! - **Active** ([`SwingTiming::active_ms`]): the blade sweeps the slash measured from the clip
//!   the strike table names for the aim (#1802, the same slash as an immediate directed
//!   strike), one equal share of its frames per active tick, approach, contact and
//!   follow-through in order, so the hit lands where and when the clip draws the blade
//!   ([`swing_contact_ticks`]). Each tick every eligible unit its share covers takes the
//!   ordinary weapon strike, physical cover still blocking: the blade carves through every body
//!   on its arc (#909, #1802). Each unit is struck once per swing, and a swing strikes at most
//!   its row's cleave ([`Swing::cleave`], at most [`SWING_HITS`]) units, nearest first within a
//!   share, then in `EntityRef` order; every struck unit takes the full strike and reports its
//!   own [`crate::ZoneEvent::StrikeSwept`]. A swing that strikes nobody reports its whiff on its
//!   last active tick.
//! - **Recovery**: the action graph's `DirectedSlash` recovery, committed when the active phase
//!   ends, exactly as after an immediate strike.
//!
//! Clashes resolve in the zone's present tick, never by rewind (#680), in stable order, before
//! any sweep strikes in that tick. Their starting rules are tunable data ([`ClashRules`]):
//!
//! - **Swing against swing**: two hostile swings both in their active phase, each one's whole
//!   slash covering the other swinger, clash. Neither deals damage; both go straight into
//!   recovery. Pairs are examined in player-ID order, and a swing clashes at most once.
//! - **Swing against projectile**: an active swing destroys a clashable hostile projectile
//!   whose path this tick passes through its side's arc and lane (not yet the blade); the swing
//!   continues.
//! - **Projectile against projectile**: two clashable projectiles of opposing owners whose
//!   paths this tick come within their clash radii of each other both vanish. Pairs are
//!   examined in projectile-ID order.
//!
//! Content declares interception permissions separately for plain arrows and Firebolts,
//! independent of free or homing flight. Arena arrows permit ordinary melee parries and arrow
//! interception; Firebolts permit Firebolt interception but never ordinary sword parries.
//! Unsupported shots stay out. Health alone decides fights: a clash moves nobody (5.2.i679-2).
//!
//! The rules are part of the zone content, so its revision binds a recovered zone to them, and
//! a running swing is canonical player state: a zone restored mid-swing continues it exactly.
//! There is no second combat engine: the swing is the action graph's `DirectedSlash` running
//! its startup and active phases, and its strike is the ordinary directed strike.

use std::collections::BTreeSet;

use crate::ability::{Shot, ids};
use crate::entity::body_id;
use crate::projectile::{Projectile, ProjectileKind};
use crate::strike::Sweep;
use crate::unit::PLAYER_REACH_UNITS;
use crate::{
    AbilityId, EntityRef, PLAYER_HALF_EXTENTS_UNITS, PlayerId, StrikeAim, ZoneError, ZoneEvent,
    ZoneSimulation,
};

/// The longest a swing's startup or active phase may last (about one second, 63 ticks at
/// most), so each fits the six bits [`crate::ZoneEvent::SwingBegan`] gives it on the wire.
pub const MAX_SWING_PHASE_TICKS: u16 = 63;
/// The largest clash radius a projectile may have, in units.
pub const MAX_CLASH_RADIUS_UNITS: u16 = 200;
/// The most units one timed swing strikes (#909): enough to make positioning against two to
/// four opponents pay, few enough that a crowd is not mown down.
pub const SWING_HITS: usize = 3;
/// Points sampled along a projectile's path this tick when a sweep looks for it.
const PARRY_SAMPLES: u16 = 4;

/// How long a timed swing winds up and sweeps.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SwingTiming {
    /// The wind-up before the blade sweeps; may be zero.
    pub startup_ms: u32,
    /// The sweep across the strike's arc; at least one tick.
    pub active_ms: u32,
}

/// Which supported attacks may intercept this projectile (#679).
/// Both projectiles must permit their opponent before a meeting destroys both.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ProjectileInterception {
    pub ordinary_melee: bool,
    pub arrows: bool,
    pub firebolts: bool,
}

impl ProjectileInterception {
    fn permits(self, kind: ProjectileKind) -> bool {
        match kind {
            ProjectileKind::Arrow => self.arrows,
            ProjectileKind::Missile => self.firebolts,
            _ => false,
        }
    }
}

/// Which meetings clash, and how large clashable projectiles are (units).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ClashRules {
    /// Two hostile active swings that cover each other clash.
    pub swings: bool,
    /// Two clashable projectiles of opposing owners that meet clash.
    pub projectiles: bool,
    /// An active swing destroys a clashable hostile projectile its arc meets.
    pub parries: bool,
    /// A plain arrow's clash radius.
    pub arrow_radius_units: u16,
    /// A free or homing Firebolt's clash radius.
    pub firebolt_radius_units: u16,
    pub arrow_interception: ProjectileInterception,
    pub firebolt_interception: ProjectileInterception,
}

/// Timed swings and clashes for one zone's content (#679).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TimedCombat {
    pub swing: SwingTiming,
    pub clashes: ClashRules,
}

impl TimedCombat {
    /// The arena's starting values (5.2.i679), to tune in play: an arcade 0.25 s wind-up and a 0.1 s
    /// sweep (#1802: the measured slash's six ticks, four before its contact and two after), every
    /// clash switch on, with per-attack permissions below. Radii: arrows 15 cm,
    /// Firebolts 25 cm.
    pub const ARENA: Self = Self {
        swing: SwingTiming {
            startup_ms: 250,
            active_ms: 100,
        },
        clashes: ClashRules {
            swings: true,
            projectiles: true,
            parries: true,
            arrow_radius_units: 15,
            firebolt_radius_units: 25,
            arrow_interception: ProjectileInterception {
                ordinary_melee: true,
                arrows: true,
                firebolts: false,
            },
            firebolt_interception: ProjectileInterception {
                ordinary_melee: false,
                arrows: false,
                firebolts: true,
            },
        },
    };

    /// The wind-up in ticks.
    #[must_use]
    pub const fn startup_ticks(&self) -> u16 {
        crate::ticks_from_ms(self.swing.startup_ms)
    }

    /// The sweep in ticks.
    #[must_use]
    pub const fn active_ticks(&self) -> u16 {
        crate::ticks_from_ms(self.swing.active_ms)
    }

    pub(crate) fn validate(&self) -> Result<(), ZoneError> {
        let ms = (MAX_SWING_PHASE_TICKS as u32 * 1_000) / crate::TICK_HZ as u32;
        if self.swing.startup_ms > ms
            || self.swing.active_ms > ms
            || self.startup_ticks() > MAX_SWING_PHASE_TICKS
            || self.active_ticks() == 0
            || self.active_ticks() > MAX_SWING_PHASE_TICKS
        {
            return Err(ZoneError::new("timed swing phases are out of range"));
        }
        if self.clashes.arrow_radius_units > MAX_CLASH_RADIUS_UNITS
            || self.clashes.firebolt_radius_units > MAX_CLASH_RADIUS_UNITS
        {
            return Err(ZoneError::new("projectile clash radius is out of range"));
        }
        Ok(())
    }

    /// Interception data depends on the attack, never its trajectory. Unsupported shots
    /// fail closed; adding a projectile kind alone does not opt it into clashes.
    fn interception(&self, projectile: &Projectile) -> Option<(f32, ProjectileInterception)> {
        if projectile.is_stuck() || projectile.is_burst() || projectile.shot() != Shot::Plain {
            return None;
        }
        let (radius, rules) = match projectile.kind {
            ProjectileKind::Arrow => (
                self.clashes.arrow_radius_units,
                self.clashes.arrow_interception,
            ),
            ProjectileKind::Missile if projectile.ability == ids::FIREBOLT => (
                self.clashes.firebolt_radius_units,
                self.clashes.firebolt_interception,
            ),
            _ => return None,
        };
        Some((f32::from(radius), rules))
    }
}

/// What met in a clash.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum ClashKind {
    /// Two swings: neither struck, both recover.
    Swings,
    /// Two projectiles: both vanished.
    Projectiles,
    /// A swing destroyed a projectile and swung on.
    Parry,
}

impl ClashKind {
    /// Wire code: 0 swings, 1 projectiles, 2 parry.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Swings => 0,
            Self::Projectiles => 1,
            Self::Parry => 2,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Swings),
            1 => Some(Self::Projectiles),
            2 => Some(Self::Parry),
            _ => None,
        }
    }
}

/// The phase a running swing is in for its next tick.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SwingPhase {
    Startup,
    Active,
}

/// A running timed swing; canonical player state (#679).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Swing {
    pub ability: AbilityId,
    /// The facing it was aimed from; turning afterwards does not move the blade.
    pub facing: u16,
    pub aim: StrikeAim,
    /// Ticks run since it began.
    pub elapsed: u16,
    /// Its content's wind-up and sweep, in ticks.
    pub startup: u16,
    pub active: u16,
    /// The units it already struck, in strike order, packed from the front; each unit is struck
    /// at most once and at most [`SWING_HITS`] in all (#909).
    pub struck: [Option<EntityRef>; SWING_HITS],
    /// Ticks its sweep looks back at bodies (#680); 0 without hit rewind.
    pub rewind: u16,
}

impl Swing {
    /// Whether it is a well-formed swing that has not ended.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        crate::has_directed_mode(self.ability)
            && self.active > 0
            && self.active <= MAX_SWING_PHASE_TICKS
            && self.startup <= MAX_SWING_PHASE_TICKS
            && self.elapsed < self.startup + self.active
            && self.rewind <= crate::ticks_from_ms(crate::MAX_HIT_REWIND_MS)
            && Self::packed(&self.struck)
    }

    /// Whether `struck` holds no unit after a gap.
    const fn packed(struck: &[Option<EntityRef>; SWING_HITS]) -> bool {
        let mut index = 1;
        while index < SWING_HITS {
            if struck[index].is_some() && struck[index - 1].is_none() {
                return false;
            }
            index += 1;
        }
        true
    }

    /// The phase of its next tick.
    #[must_use]
    pub const fn phase(&self) -> SwingPhase {
        if self.elapsed < self.startup {
            SwingPhase::Startup
        } else {
            SwingPhase::Active
        }
    }

    /// Ticks left of its active phase, counting the next tick.
    #[must_use]
    pub const fn active_left(&self) -> u16 {
        (self.startup + self.active).saturating_sub(self.elapsed)
    }

    /// The active tick `elapsed` is, from 0, once it has run that many ticks.
    const fn active_tick(&self) -> Option<u16> {
        if self.elapsed > self.startup && self.elapsed <= self.startup + self.active {
            Some(self.elapsed - self.startup - 1)
        } else {
            None
        }
    }

    /// The whole slash it sweeps (#1802).
    pub(crate) const fn whole(&self) -> Sweep {
        Sweep::full(self.facing, self.aim)
    }

    /// The share of the measured slash active tick `tick` sweeps (#1802). Shares are contiguous
    /// and together are its striking frames ([`crate::strike::DIRECTED_FRAMES`]), approach,
    /// contact and follow-through in order, so the blade meets bodies where and when the clip
    /// draws it.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn slice(&self, tick: u16) -> Sweep {
        let frames = crate::strike::DIRECTED_FRAMES as u32;
        let active = u32::from(self.active.max(1));
        let from = u32::from(tick) * frames / active;
        let to = (u32::from(tick) + 1) * frames / active;
        Sweep {
            frames: [from as u8, to.min(frames) as u8],
            ..self.whole()
        }
    }

    /// The most units this swing carves through: its strike-table row's cleave (#1802).
    #[must_use]
    pub fn cleave(&self) -> usize {
        usize::from(crate::strike::directed_row(self.aim).cleave).min(SWING_HITS)
    }
}

/// Ticks from a timed swing's start to the tick its blade is on the slash's contact frame
/// (#1802): its startup, then the active tick whose share holds that frame. Both clients fit the
/// clip's contact frame to it.
#[must_use]
pub const fn swing_contact_ticks(startup: u16, active: u16) -> u16 {
    let frames = crate::strike::DIRECTED_FRAMES as u32;
    let active = if active == 0 { 1 } else { active as u32 };
    let tick = ((sim_combat::trace::CONTACT_FRAME as u32 + 1) * active - 1) / frames;
    startup + 1 + tick as u16
}

impl ZoneSimulation {
    /// The zone's timed swing and clash rules, if its content has them (#679).
    #[must_use]
    pub fn timed_combat(&self) -> Option<TimedCombat> {
        self.content.timed_combat()
    }

    /// The running timed swing of `player_id`, if any (#679).
    #[must_use]
    pub fn swing_of(&self, player_id: PlayerId) -> Option<Swing> {
        self.players.get(&player_id).and_then(|player| player.swing)
    }

    /// A directed strike begins a timed swing: observers see its wind-up.
    pub(crate) fn begin_swing(
        &mut self,
        player_id: PlayerId,
        ability: AbilityId,
        facing: u16,
        aim: StrikeAim,
        timed: TimedCombat,
    ) {
        let swing = Swing {
            ability,
            facing,
            aim,
            elapsed: 0,
            startup: timed.startup_ticks(),
            active: timed.active_ticks(),
            struck: [None; SWING_HITS],
            // Fixed now, from the lateness the zone measured itself (#680).
            rewind: self
                .content
                .hit_rewind()
                .map_or(0, |rewind| rewind.rewind_for(self.resolving_late)),
        };
        self.update_player(player_id, |player| player.swing = Some(swing));
        let source = EntityRef::Player(player_id);
        #[allow(clippy::cast_possible_truncation)]
        self.notify_units(
            [Some(source), None],
            ZoneEvent::SwingBegan {
                source,
                ability,
                facing,
                aim,
                startup: swing.startup as u8,
                active: swing.active as u8,
            },
        );
    }

    /// Every running swing advances one tick, in player-ID order: a dead or stunned swinger's
    /// swing ends, swings clash, sweeps parry projectiles, then each active slice strikes.
    pub(crate) fn advance_swings(&mut self, now: u64) -> Result<(), ZoneError> {
        let Some(timed) = self.content.timed_combat() else {
            return Ok(());
        };
        let swinging: Vec<PlayerId> = self
            .players
            .iter()
            .filter(|(_, player)| player.swing.is_some())
            .map(|(&id, _)| id)
            .collect();
        self.tick_work.player_swings_advanced += swinging.len();
        let mut active = Vec::new();
        for player_id in swinging {
            let Some(player) = self.players.get_mut(&player_id) else {
                continue;
            };
            let Some(mut swing) = player.swing else {
                continue;
            };
            if !player.is_alive() || crate::aura::has_kind(&player.auras, crate::AuraKind::Stun) {
                player.swing = None;
                continue;
            }
            swing.elapsed += 1;
            player.swing = Some(swing);
            if let Some(tick) = swing.active_tick() {
                active.push((player_id, tick));
            }
        }
        if timed.clashes.swings {
            let mut clashed = BTreeSet::new();
            for (index, &(first, _)) in active.iter().enumerate() {
                for &(second, _) in &active[index + 1..] {
                    if clashed.contains(&first) {
                        break;
                    }
                    if clashed.contains(&second)
                        || self.practising(first)
                        || self.practising(second)
                        || !self.players_are_hostile(first, second)
                    {
                        continue;
                    }
                    if self.swing_reaches(first, second)? && self.swing_reaches(second, first)? {
                        clashed.extend([first, second]);
                        self.clash_swings(first, second);
                    }
                }
            }
            active.retain(|(player_id, _)| !clashed.contains(player_id));
        }
        if timed.clashes.parries {
            for &(player_id, _) in &active {
                if !self.practising(player_id) {
                    self.parry_projectiles(player_id, timed)?;
                }
            }
        }
        for (player_id, tick) in active {
            let Some(player) = self.players.get(&player_id) else {
                continue;
            };
            let Some(mut swing) = player.swing else {
                continue;
            };
            // A blow earlier in this tick may have felled or stunned the swinger.
            if !player.is_alive() || crate::aura::has_kind(&player.auras, crate::AuraKind::Stun) {
                self.update_player(player_id, |player| player.swing = None);
                continue;
            }
            let last = tick + 1 >= swing.active;
            let hits = swing.struck.iter().flatten().count();
            let cleave = swing.cleave();
            if hits < cleave {
                // Bodies only, rewound by the swing's own rewind (#680); clashes above stay
                // in the present. Units struck earlier in the swing are struck once (#909), up
                // to its row's cleave (#1802).
                let victims = self.sweep_victims(
                    player_id,
                    swing.slice(tick),
                    swing.rewind,
                    &swing.struck,
                    cleave - hits,
                )?;
                for (slot, &victim) in swing.struck[hits..].iter_mut().zip(&victims) {
                    *slot = Some(victim);
                }
                if !victims.is_empty() {
                    self.update_player(player_id, |player| player.swing = Some(swing));
                }
                for &victim in &victims {
                    self.pending_contact =
                        self.directed_contact(player_id, victim, swing.slice(tick), swing.rewind);
                    self.strike_resolves(player_id, swing.ability, Some(victim), swing.aim, now)?;
                    self.pending_contact = None;
                }
                if last && hits == 0 && victims.is_empty() {
                    self.strike_resolves(player_id, swing.ability, None, swing.aim, now)?;
                }
            }
            if last {
                self.end_swing(player_id, swing.ability);
            }
        }
        Ok(())
    }

    /// Whether `player_id`'s swing, over its whole arc and lane, covers `other`.
    fn swing_reaches(&self, player_id: PlayerId, other: PlayerId) -> Result<bool, ZoneError> {
        let Some(swing) = self.swing_of(player_id) else {
            return Ok(false);
        };
        // In the present, never rewound (#680).
        Ok(self
            .sweep_distance(player_id, swing.whole(), EntityRef::Player(other), 0)?
            .is_some())
    }

    /// The swing ends and commits to the graph's `DirectedSlash` recovery.
    fn end_swing(&mut self, player_id: PlayerId, ability: AbilityId) {
        let recovery = self.recovery_of(player_id, crate::action::ActionId::DirectedSlash, ability);
        self.update_player(player_id, |player| {
            player.swing = None;
            player.strike_recovery = recovery;
        });
    }

    /// Two swings met: neither strikes, both recover.
    fn clash_swings(&mut self, first: PlayerId, second: PlayerId) {
        for player_id in [first, second] {
            if let Some(swing) = self.swing_of(player_id) {
                self.end_swing(player_id, swing.ability);
            }
        }
        let (source, target) = (EntityRef::Player(first), EntityRef::Player(second));
        self.notify_units(
            [Some(source), Some(target)],
            ZoneEvent::Clashed {
                source,
                target,
                kind: ClashKind::Swings,
            },
        );
    }

    /// An active swing destroys every clashable hostile projectile whose path this tick passes
    /// through its arc and lane, in projectile-ID order.
    fn parry_projectiles(
        &mut self,
        player_id: PlayerId,
        timed: TimedCombat,
    ) -> Result<(), ZoneError> {
        let Some(swing) = self.swing_of(player_id) else {
            return Ok(());
        };
        let swinger = EntityRef::Player(player_id);
        let origin = self.player_position(player_id)?;
        #[allow(clippy::cast_precision_loss)]
        let (x, z, feet) = (
            origin.x as f32,
            origin.z as f32,
            (origin.y - PLAYER_HALF_EXTENTS_UNITS[1]) as f32,
        );
        let (centre, half_width, [low, high]) = swing.whole().parry_arc();
        let (dir_x, dir_z) = crate::trig::direction(centre);
        #[allow(clippy::cast_precision_loss)]
        let (dir_x, dir_z) = (
            dir_x as f32 / crate::trig::TRIG_ONE as f32,
            dir_z as f32 / crate::trig::TRIG_ONE as f32,
        );
        #[allow(clippy::cast_precision_loss)]
        let min_cos = crate::trig::cos(half_width) as f32 / crate::trig::TRIG_ONE as f32;
        #[allow(clippy::cast_precision_loss)]
        let (low, high, reach) = (low as f32, high as f32, PLAYER_REACH_UNITS as f32);
        let mut parried = Vec::new();
        for projectile in self.projectiles.values() {
            let Some((radius, interception)) = timed.interception(projectile) else {
                continue;
            };
            if !interception.ordinary_melee
                || !self.projectile_meets(projectile.owner, body_id(swinger))
            {
                continue;
            }
            let [vx, vy, vz] = self.projectile_velocity(projectile);
            let meets = (0..=PARRY_SAMPLES).any(|step| {
                let t = f32::from(step) / f32::from(PARRY_SAMPLES);
                let [px, py, pz] = projectile.position;
                let (dx, dz) = (px + vx * t - x, pz + vz * t - z);
                let height = py + vy * t - feet;
                let distance = libm::hypotf(dx, dz);
                distance <= reach + radius
                    && (distance == 0.0 || dx * dir_x + dz * dir_z >= distance * min_cos)
                    && height >= low - radius
                    && height <= high + radius
            });
            if meets {
                parried.push((projectile.id, projectile.owner));
            }
        }
        for (id, owner) in parried {
            self.projectiles.remove(&id);
            self.notify_units(
                [Some(swinger), Some(owner)],
                ZoneEvent::Clashed {
                    source: swinger,
                    target: owner,
                    kind: ClashKind::Parry,
                },
            );
        }
        Ok(())
    }

    /// Clashable projectiles of opposing owners whose paths this tick come within their clash
    /// radii both vanish, pairs in projectile-ID order; each clashes at most once.
    pub(crate) fn clash_projectiles(&mut self) {
        let Some(timed) = self.content.timed_combat() else {
            return;
        };
        if !timed.clashes.projectiles {
            return;
        }
        let flying: Vec<(Projectile, f32, ProjectileInterception)> = self
            .projectiles
            .values()
            .filter_map(|projectile| {
                if matches!(projectile.owner, EntityRef::Player(id) if self.practising(id)) {
                    return None;
                }
                let (radius, rules) = timed.interception(projectile)?;
                let mut path = *projectile;
                path.velocity = self.projectile_velocity(projectile);
                Some((path, radius, rules))
            })
            .collect();
        let mut gone = BTreeSet::new();
        let mut clashes = Vec::new();
        for (index, (first, first_radius, first_rules)) in flying.iter().enumerate() {
            for (second, second_radius, second_rules) in &flying[index + 1..] {
                if gone.contains(&first.id) {
                    break;
                }
                if gone.contains(&second.id)
                    || !first_rules.permits(second.kind)
                    || !second_rules.permits(first.kind)
                    || first.owner == second.owner
                    || !self.projectile_meets(first.owner, body_id(second.owner))
                {
                    continue;
                }
                if closest_approach(first, second) <= first_radius + second_radius {
                    gone.extend([first.id, second.id]);
                    clashes.push((first.owner, second.owner));
                }
            }
        }
        for id in gone {
            self.projectiles.remove(&id);
        }
        for (source, target) in clashes {
            self.notify_units(
                [Some(source), Some(target)],
                ZoneEvent::Clashed {
                    source,
                    target,
                    kind: ClashKind::Projectiles,
                },
            );
        }
    }
}

/// The closest two projectiles come while each flies its velocity this tick.
fn closest_approach(first: &Projectile, second: &Projectile) -> f32 {
    let offset: [f32; 3] = std::array::from_fn(|axis| first.position[axis] - second.position[axis]);
    let motion: [f32; 3] = std::array::from_fn(|axis| first.velocity[axis] - second.velocity[axis]);
    let speed = motion.iter().map(|axis| axis * axis).sum::<f32>();
    let t = if speed > 0.0 {
        (-(offset[0] * motion[0] + offset[1] * motion[1] + offset[2] * motion[2]) / speed)
            .clamp(0.0, 1.0)
    } else {
        0.0
    };
    let at: [f32; 3] = std::array::from_fn(|axis| offset[axis] + motion[axis] * t);
    (at[0] * at[0] + at[1] * at[1] + at[2] * at[2]).sqrt()
}
