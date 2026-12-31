//! The brain: one fighter played by rules instead of a person, through the presses a person
//! has.
//!
//! A bot sees late (what it knows of its enemy is its reaction time old), aims with a wandering
//! hand, rolls out of only some of the blows it saw coming, and picks the right ability only
//! some of the time. Which move a press begins, what it reaches and what it costs are the
//! zone's: the bot only decides when to press what, from the kit's own data (a move's reach, an
//! ability's effect, range and combos in the catalogue), never from an ability's name.

use std::collections::{BTreeMap, VecDeque};

use mmorpg_core::rng::ZoneRng;
use mmorpg_core::sim_fight::{Move, MoveRef};
use mmorpg_core::{
    Ability, AbilityEffect, AuraKind, ComboCondition, EntityRef, FightAim, FightInput, FightKit,
    MAX_AIM_PITCH, PlayerId, ZoneCommand, ZoneSimulation, ability_by_id,
};

use crate::Skill;
use crate::sight::{Began, HZ, Own, Sight, Status, Unit, View, yaw};

/// Seconds in a tick.
const DT: f32 = 1.0 / HZ;
/// How fast the bot's look turns toward where it means to aim, in radians a second (540°).
const TURN: f32 = 9.424_778;
/// How long the hand's wander remembers itself, in seconds.
const WANDER_SECONDS: f32 = 0.35;
/// A ranged fighter keeps at least this far from its enemy, and at most half its range or this.
const BAND_NEAR: f32 = 9.0;
const BAND_FAR: f32 = 20.0;
/// A ranged fighter is crowded inside this distance.
const CROWDED: f32 = 4.5;
/// It turns away this long before it blinks out, and blinks this far into the turn.
const ESCAPE_TICKS: u64 = 24;
const BLINK_AFTER_TICKS: u64 = 23;
/// A basic press may come this many ticks before the last move's recovery ends: it waits.
const EARLY_PRESS_TICKS: u16 = 4;
/// A roll is timed this long before the blow lands, in seconds.
const ROLL_LEAD: f32 = 0.1;
/// A blow nearer than this many ticks is too late to roll out of.
const TOO_LATE_TICKS: u64 = 2;
/// How far a creature's blow reaches when nothing says, in metres.
const CREATURE_REACH: f32 = 4.5;

/// What the bot knew of its enemy at one tick.
struct Seen {
    tick: u64,
    at: [f32; 3],
    velocity: [f32; 2],
    statuses: Vec<Status>,
}

/// A blow the bot saw beginning.
struct Threat {
    /// The tick it began at: the bot knows of it its reaction time later.
    seen: u64,
    unit: EntityRef,
    /// The tick it lands at.
    lands: u64,
    /// How far from its source it reaches, in metres.
    reach: f32,
    /// A shot or a burst: stepped out of sideways, not backwards.
    side: bool,
}

/// A charge the bot holds.
#[derive(Clone, Copy)]
struct Hold {
    /// It lets go once the charge was held longer than this.
    ticks: u16,
    /// And the blow would reach: within this many metres.
    reach: f32,
    /// At the latest at this tick.
    until: u64,
}

/// What a class slot is for, read off its ability's data.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Heal,
    /// A leap of this many metres.
    Leap(f32),
    Blink,
    Haste,
    /// Placed on the ground within this many metres.
    Ground(f32),
    /// Stronger on an enemy that carries a status.
    Payoff,
    /// Anything else: it sets the enemy up.
    Setup,
}

/// One class slot the bot may press now.
struct Slot {
    index: u8,
    mv: &'static Move,
    ability: &'static Ability,
    role: Role,
}

/// One bot: its skill, its dice and what it remembers between ticks.
pub struct Bot {
    skill: Skill,
    rng: ZoneRng,
    sight: Sight,
    target: Option<EntityRef>,
    /// What it saw of its target, oldest first, as far back as its reaction time.
    seen: VecDeque<Seen>,
    /// The hand's wander round the aim: heading and pitch, in degrees.
    wander: [f32; 2],
    /// Seconds until it decides again.
    think_left: f32,
    /// The way it circles, and the seconds until it turns round.
    strafe: i8,
    strafe_left: f32,
    /// The move each hostile fighter was last seen in, with the tick it began at.
    acts: BTreeMap<EntityRef, (MoveRef, u64)>,
    threats: Vec<Threat>,
    /// The tick it means to roll at, and whether sideways.
    roll: Option<(u64, bool)>,
    /// Slots it means to press at a tick.
    pending: Vec<(u64, u8)>,
    hold: Option<Hold>,
    /// It runs from its enemy until this tick.
    escape_until: u64,
    /// Where it looks: heading and pitch, in radians. `None` until it first sees.
    look: Option<[f32; 2]>,
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    libm::hypotf(a[0] - b[0], a[2] - b[2])
}

/// An angle as the short way round from 0.
fn wrapped(angle: f32) -> f32 {
    libm::atan2f(libm::sinf(angle), libm::cosf(angle))
}

fn metres(units: i32) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let units = units as f32;
    units / 100.0
}

/// The ticks `seconds` take; none for a time already past.
fn ticks(seconds: f32) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ticks = libm::roundf(seconds.max(0.0) * HZ) as u64;
    ticks
}

fn carries(statuses: &[Status], kind: AuraKind) -> bool {
    statuses.iter().any(|status| status.kind == kind)
}

/// The seconds the longest status of `kind` has left.
fn left(statuses: &[Status], kind: AuraKind) -> f32 {
    statuses
        .iter()
        .filter(|status| status.kind == kind)
        .map(|status| status.left)
        .fold(0.0, f32::max)
}

/// The catalogue ability the kit's move `named` looses or lands with.
fn ability_of(kit: &FightKit, named: MoveRef) -> Option<&'static Ability> {
    kit.ability(named).and_then(ability_by_id)
}

/// Whether `statuses` already hold what `ability` leaves on a unit: its own aura or a status
/// its combos apply.
fn already(ability: &Ability, statuses: &[Status]) -> bool {
    let own = ability.aura().map(|aura| aura.kind);
    let applied = ability
        .combos
        .iter()
        .filter_map(|combo| combo.apply)
        .filter_map(|status| Some(ability_by_id(status)?.aura()?.kind));
    own.into_iter()
        .chain(applied)
        .any(|kind| carries(statuses, kind))
}

/// Whether one of `ability`'s combos finds its condition on a unit that carries `statuses`.
fn pays_off(ability: &Ability, statuses: &[Status]) -> bool {
    ability.combos.iter().any(|combo| match combo.condition {
        Some(ComboCondition::Kind(kind)) => carries(statuses, kind),
        Some(ComboCondition::Own(own)) => statuses.iter().any(|status| status.ability == own),
        None => false,
    })
}

/// How far `ability`'s effect reaches from its source, in metres, when its effect says.
fn effect_reach(ability: &Ability) -> Option<f32> {
    match ability.effect {
        AbilityEffect::Cone { range, .. } | AbilityEffect::Smash { range, .. } => {
            Some(metres(range))
        }
        AbilityEffect::Nova { radius, .. } | AbilityEffect::Stomp { radius, .. } => {
            Some(metres(radius))
        }
        _ => None,
    }
}

impl Bot {
    /// A bot of `skill` whose dice start from `seed`: the same seed in the same fight decides
    /// the same way.
    #[must_use]
    pub fn new(skill: Skill, seed: u64) -> Self {
        let mut bot = Self {
            skill,
            rng: ZoneRng::from_state(mmorpg_core::rng::splitmix64(seed)),
            sight: Sight::default(),
            target: None,
            seen: VecDeque::new(),
            wander: [0.0; 2],
            think_left: 0.0,
            strafe: 1,
            strafe_left: 1.0,
            acts: BTreeMap::new(),
            threats: Vec::new(),
            roll: None,
            pending: Vec::new(),
            hold: None,
            escape_until: 0,
            look: None,
        };
        bot.think_left = bot.unit() * skill.think;
        bot.strafe = if bot.unit() < 0.5 { -1 } else { 1 };
        bot
    }

    /// A draw from 0 up to, not including, 1.
    fn unit(&mut self) -> f32 {
        #[allow(clippy::cast_precision_loss)]
        let draw = (self.rng.next_u64() >> 40) as f32;
        draw / 16_777_216.0
    }

    /// A draw from the bell curve round 0.
    fn gauss(&mut self) -> f32 {
        let (a, b) = (self.unit(), self.unit());
        libm::sqrtf(-2.0 * libm::logf(1.0 - a * 0.999_999)) * libm::cosf(core::f32::consts::TAU * b)
    }

    /// The commands `me` sends before the coming tick: a movement command with where it looks,
    /// then the fight inputs or the roll it decided on. Empty when `me` is not a living fighter
    /// of a zone that plays by the fresh rules.
    pub fn play(&mut self, zone: &ZoneSimulation, me: PlayerId) -> Vec<ZoneCommand> {
        let Some(view) = self.sight.read(zone, me) else {
            return Vec::new();
        };
        let look = *self.look.get_or_insert([view.own.facing, 0.0]);
        let mut turn = Turn {
            zone,
            me,
            own: &view.own,
            look,
            keys: (0, 0),
            inputs: Vec::new(),
            roll: false,
            aim: None,
        };
        self.decide(&view, &mut turn);
        turn.commands()
    }

    fn decide(&mut self, view: &View, turn: &mut Turn<'_>) {
        let now = view.tick;
        let own = &view.own;
        let skill = self.skill;
        if self
            .target
            .is_none_or(|target| !view.hostile.iter().any(|unit| unit.unit == target))
        {
            self.target = view.hostile.first().map(|unit| unit.unit);
            self.seen.clear();
        }
        let Some(enemy) = self
            .target
            .and_then(|target| view.hostile.iter().find(|unit| unit.unit == target))
            .copied()
        else {
            // Nobody to fight: it stands, and lets a held charge go.
            if own.tell.charge > 0 {
                turn.fight(FightInput::Release);
            }
            self.hold = None;
            return;
        };

        // What it sees of its enemy is `react` old.
        self.seen.push_back(Seen {
            tick: now,
            at: enemy.at,
            velocity: enemy.velocity,
            statuses: Sight::statuses(turn.zone, enemy.unit),
        });
        let react = ticks(skill.react);
        while self.seen.len() > 1 && self.seen[1].tick + react <= now {
            self.seen.pop_front();
        }
        self.watch(view, now);
        self.heed(view, now, react);
        self.pending.retain(|&(at, slot)| {
            if now < at {
                return true;
            }
            turn.fight(FightInput::Ability(slot));
            false
        });

        // Aim: where the enemy is believed to be, with a wandering hand.
        let spread = libm::sqrtf(2.0 * DT / WANDER_SECONDS);
        for (axis, share) in [(0, 1.0), (1, 0.5)] {
            let draw = self.gauss();
            self.wander[axis] +=
                -self.wander[axis] * DT / WANDER_SECONDS + skill.aim * share * spread * draw;
        }
        let seen = &self.seen[0];
        #[allow(clippy::cast_precision_loss)]
        let lag = (now - seen.tick) as f32 * DT;
        let statuses = seen.statuses.clone();
        let velocity = seen.velocity;
        let mut at = [
            seen.at[0] + velocity[0] * lag * skill.wits,
            seen.at[1] + 0.1 * enemy.height,
            seen.at[2] + velocity[1] * lag * skill.wits,
        ];
        let kit = own.kit;
        let weapon = &kit.kit.weapon;
        let ranged = weapon.ranged;
        let distance = flat(own.at, at);
        let gap = distance - enemy.radius;
        // What the enemy holds is what its body shows (#1908): its tell names its hands.
        let shooter = enemy.tell.is_some_and(|tell| {
            let kit = mmorpg_core::fight_rules().kit(tell.arms, tell.class);
            kit.kit.weapon.ranged
        });
        let tell = own.tell;
        // A drawn shot is led over its flight.
        if tell.charge > 0
            && ranged
            && let Some(kind) =
                ability_of(kit, MoveRef::Charged(0)).and_then(|ability| ability.projectile)
        {
            let flight = skill.wits * distance / (kind.speed() * HZ / 100.0);
            at[0] += velocity[0] * flight;
            at[2] += velocity[1] * flight;
        }
        let escaping = self.escape_until > now;
        let (want_yaw, want_pitch) = if escaping {
            (libm::atan2f(own.at[0] - at[0], own.at[2] - at[2]), 0.0)
        } else {
            (
                libm::atan2f(at[0] - own.at[0], at[2] - own.at[2]),
                libm::atan2f(at[1] - own.at[1], distance.max(0.01)),
            )
        };
        let step = TURN * DT;
        let off = [self.wander[0].to_radians(), self.wander[1].to_radians()];
        let look = [
            turn.look[0] + wrapped(want_yaw + off[0] - turn.look[0]).clamp(-step, step),
            turn.look[1] + (want_pitch + off[1] - turn.look[1]).clamp(-step, step),
        ];
        self.look = Some(look);
        turn.look = look;

        self.strafe_left -= DT;
        if self.strafe_left <= 0.0 {
            self.strafe = -self.strafe;
            self.strafe_left = 0.8 + self.unit() * 1.6;
        }
        let free = !tell.held && !tell.committed;
        if let Some((at, side)) = self.roll
            && now >= at
        {
            self.roll = None;
            if free && tell.roll_ready && tell.grounded {
                if tell.charge > 0 {
                    turn.fight(FightInput::Cancel);
                    self.hold = None;
                }
                // Out of a blow backwards; out of a shot's line sideways, a striker closing in.
                let forward = match (side, ranged) {
                    (false, _) => -1,
                    (true, true) => 0,
                    (true, false) => 1,
                };
                turn.keys = (forward, self.strafe);
                turn.roll = true;
                return;
            }
        }

        // Movement: to the distance this weapon wants.
        let next = &weapon.chain[usize::from(own.fight.chain.min(2))];
        let tier = weapon.charged.first();
        turn.keys = if escaping {
            (1, 0)
        } else if ranged {
            let far = (weapon.range * 0.5).min(BAND_FAR);
            let forward = if gap < BAND_NEAR {
                -1
            } else if gap > far {
                1
            } else {
                0
            };
            (forward, self.strafe)
        } else {
            let reach = match tier {
                Some(tier) if tell.charge > 0 => tier.reach,
                _ => next.reach,
            };
            // Stop inside the press threshold even after the last movement step.
            // At the outer edge a stationary foe can otherwise stay just beyond
            // the next cut forever, particularly when its body is low.
            let want = (reach - 0.55).max(0.0);
            let forward = if gap > want + 0.15 {
                1
            } else if gap < want * 0.4 {
                -1
            } else {
                0
            };
            let circling = skill.dodge > 0.0 && forward == 0 && tell.recovery > 0;
            (forward, if circling { self.strafe } else { 0 })
        };

        // A charge held: let go when it is full enough and the blow would reach, or when it
        // has been held too long.
        if tell.charge > 0 {
            let release = self.hold.is_none_or(|hold| {
                (tell.charge > hold.ticks && (ranged || gap <= hold.reach - 0.3))
                    || now > hold.until
            });
            if release {
                self.hold = None;
                turn.fight(FightInput::Release);
            }
        } else {
            self.hold = None;
        }

        self.think_left -= DT;
        if self.think_left > 0.0 {
            return;
        }
        self.think_left = skill.think * (0.7 + 0.6 * self.unit());
        if !free || tell.charge > 0 || own.fight.ring.is_some() || tell.waiting || escaping {
            return;
        }
        // Only a bot that has its wits about it this time reaches for an ability or a charge.
        let smart = self.unit() < skill.wits;
        let slots = if smart { ready_slots(own) } else { Vec::new() };
        let slot = |role: Role| slots.iter().find(|slot| slot.role == role);
        let bar = u32::from(own.fight.bar[0]) * 100 / u32::from(own.fight.bar[1].max(1));
        let opening = own.fight.opening > 0;
        let stun = left(&statuses, AuraKind::Stun);
        let bound = left(&statuses, AuraKind::Snare).max(left(&statuses, AuraKind::Root));
        // A placed move goes to the enemy's feet, as far off as the hand wanders.
        let (sin, cos) = (libm::sinf(off[0]), libm::cosf(off[0]));
        let (dx, dz) = (at[0] - own.at[0], at[2] - own.at[2]);
        let feet = [
            own.at[0] + dx * cos + dz * sin,
            enemy.at[1] - enemy.height / 2.0,
            own.at[2] - dx * sin + dz * cos,
        ];

        if ranged {
            if gap < CROWDED && smart {
                // Crowded: turn and blink out, else roll back.
                if let Some(blink) = slot(Role::Blink) {
                    self.escape_until = now + ESCAPE_TICKS;
                    self.pending.push((now + BLINK_AFTER_TICKS, blink.index));
                    return;
                }
                if tell.roll_ready {
                    turn.keys = (-1, 0);
                    turn.roll = true;
                    return;
                }
            }
            if let Some(haste) = slot(Role::Haste)
                && gap < 26.0
            {
                return turn.fight(FightInput::Ability(haste.index));
            }
            // A ground move goes on an enemy that is held or chilled, or when the bar is full.
            if let Some(placed) = slots.iter().find(|slot| {
                matches!(slot.role, Role::Ground(range) if gap < range - 1.0)
                    && (stun > 0.25
                        || bound > 0.5
                        || carries(&statuses, AuraKind::Chilled)
                        || bar >= 85)
            }) {
                return turn.place(placed.index, feet);
            }
            if let Some(payoff) = slot(Role::Payoff)
                && gap < weapon.range - 2.0
                && (pays_off(payoff.ability, &statuses) || opening || bar >= 75)
            {
                return turn.fight(FightInput::Ability(payoff.index));
            }
            if let Some(setup) = slots.iter().find(|slot| {
                slot.role == Role::Setup
                    && match slot.ability.effect {
                        AbilityEffect::Cone { range, .. } => gap < metres(range) - 1.2,
                        _ => !already(slot.ability, &statuses),
                    }
            }) {
                return turn.fight(FightInput::Ability(setup.index));
            }
            if smart && let Some(tier) = tier {
                let draw = self.unit();
                let held = stun > 0.25 || bound > 0.5;
                if (held && draw < 0.7) || (!held && gap > 12.0 && draw < 0.2) {
                    return self.charge(turn, tier, f32::INFINITY, now + ticks(2.5));
                }
            }
            // A move that only breathes ahead is not wasted at range.
            let breath = ability_of(kit, tell.basic)
                .and_then(effect_reach)
                .is_some_and(|reach| gap > reach - 0.5);
            if tell.recovery <= EARLY_PRESS_TICKS && !breath {
                turn.press();
            }
            return;
        }

        if let Some(heal) = slot(Role::Heal)
            && u64::from(own.health) * 100 < u64::from(own.max_health) * 55
        {
            return turn.fight(FightInput::Ability(heal.index));
        }
        if let Some(leap) = slots
            .iter()
            .find(|slot| matches!(slot.role, Role::Leap(range) if gap > 5.0 && gap < range - 1.0))
        {
            return turn.place(leap.index, feet);
        }
        let within = |slot: &Slot| {
            let reach = if slot.mv.motion.cut.is_some() {
                slot.mv.reach
            } else {
                slot.ability.range.reach().map_or(weapon.range, metres)
            };
            gap <= reach - 0.25
        };
        if let Some(payoff) = slot(Role::Payoff)
            && within(payoff)
            && (pays_off(payoff.ability, &statuses)
                || carries(&statuses, AuraKind::Exposed)
                || opening)
        {
            return turn.fight(FightInput::Ability(payoff.index));
        }
        if let Some(setup) = slots.iter().find(|slot| {
            slot.role == Role::Setup && within(slot) && !already(slot.ability, &statuses)
        }) {
            return turn.fight(FightInput::Ability(setup.index));
        }
        if smart
            && let Some(tier) = tier
            && stun > 0.7
            && gap <= tier.reach + 0.5
        {
            return self.charge(turn, tier, tier.reach, now + ticks(1.6));
        }
        // Against a shooter it closes the distance with a roll; against a fighter coming on it
        // may wind up a charged blow.
        if smart && shooter && gap > 3.5 && tell.roll_ready && tell.grounded {
            turn.keys = (1, 0);
            turn.roll = true;
            return;
        }
        if smart
            && let Some(tier) = tier
            && !shooter
            && gap > 4.0
            && gap < 9.0
            && self.unit() < 0.3
        {
            return self.charge(turn, tier, tier.reach, now + ticks(2.6));
        }
        if tell.recovery <= EARLY_PRESS_TICKS
            && let Some(mv) = kit.kit.mv(tell.basic)
        {
            let chain = matches!(tell.basic, MoveRef::Chain(_));
            if gap <= mv.reach - 0.3 + if chain { 0.1 } else { 0.0 } {
                turn.press();
            }
        }
    }

    /// Begins a charge it will let go once `tier` is held, the blow would reach within `reach`
    /// metres, or tick `until` has come.
    fn charge(&mut self, turn: &mut Turn<'_>, tier: &Move, reach: f32, until: u64) {
        turn.fight(FightInput::Hold);
        self.hold = Some(Hold {
            ticks: tier.hold + 3,
            reach,
            until,
        });
    }

    /// Notes the blows the hostile units begin: a fighter's move as its body shows it, a
    /// creature's attack as the zone announces it.
    fn watch(&mut self, view: &View, now: u64) {
        let own = &view.own;
        self.acts
            .retain(|unit, _| view.hostile.iter().any(|other| other.unit == *unit));
        for unit in &view.hostile {
            let Some(tell) = unit.tell else { continue };
            let doing = tell
                .doing
                .map(|(mv, tick)| (mv, now.saturating_sub(u64::from(tick))));
            if doing == self.acts.get(&unit.unit).copied() {
                continue;
            }
            match doing {
                Some(act) => {
                    self.acts.insert(unit.unit, act);
                    if let Some(threat) = fighter_threat(own, unit, now) {
                        self.threats.push(threat);
                    }
                }
                None => {
                    self.acts.remove(&unit.unit);
                }
            }
        }
        for &Began {
            source,
            lands_in,
            ability,
        } in &view.began
        {
            if !view.hostile.iter().any(|unit| unit.unit == source) {
                continue;
            }
            let reach = ability
                .and_then(ability_by_id)
                .and_then(effect_reach)
                .map_or(CREATURE_REACH, |reach| reach + 0.5);
            self.threats.push(Threat {
                seen: now,
                unit: source,
                lands: now + u64::from(lands_in),
                reach,
                side: false,
            });
        }
    }

    /// Answers the blows it has now had time to see: it means to roll out of a share of those
    /// that would reach it, shortly before they land.
    fn heed(&mut self, view: &View, now: u64, react: u64) {
        let own = &view.own;
        let skill = self.skill;
        let mut index = 0;
        while index < self.threats.len() {
            if now < self.threats[index].seen + react {
                index += 1;
                continue;
            }
            let threat = self.threats.remove(index);
            let Some(source) = view.hostile.iter().find(|unit| unit.unit == threat.unit) else {
                continue;
            };
            if flat(own.at, source.at) > threat.reach + 1.0
                || threat.lands < now + TOO_LATE_TICKS
                || self.unit() >= skill.dodge
            {
                continue;
            }
            let jitter = (self.unit() - 0.5) * 0.14 * (1.0 - skill.wits);
            #[allow(clippy::cast_precision_loss)]
            let lands = (threat.lands - now) as f32 * DT;
            let at = now + ticks(lands - ROLL_LEAD + jitter);
            if self.roll.is_none_or(|(tick, _)| at < tick) {
                self.roll = Some((at, threat.side));
            }
        }
    }
}

/// The blow `unit`'s fighter is beginning: when it lands and how far it reaches.
fn fighter_threat(own: &Own, unit: &Unit, now: u64) -> Option<Threat> {
    let tell = unit.tell?;
    let kit = mmorpg_core::fight_rules().kit(tell.arms, tell.class);
    let (named, tick) = tell.doing?;
    let mv = kit.kit.mv(named)?;
    let threat = |lands: u64, reach: f32, side: bool| Threat {
        seen: now,
        unit: unit.unit,
        lands,
        reach,
        side,
    };
    if let Some(cut) = mv.motion.cut {
        let reach = if mv.reach > 0.0 { mv.reach } else { 2.5 };
        return Some(threat(
            now + u64::from(cut.from.saturating_sub(tick)),
            reach + 0.7,
            false,
        ));
    }
    let leaves = now + u64::from(mv.motion.release?.saturating_sub(tick));
    let ability = ability_of(kit, named)?;
    if let Some(kind) = ability.projectile {
        // The shot's speed is in units a tick.
        let flight = flat(own.at, unit.at) * 100.0 / kind.speed().max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let flight = libm::roundf(flight) as u64;
        return Some(threat(leaves + flight, f32::INFINITY, true));
    }
    match ability.effect {
        AbilityEffect::Blast { .. } => Some(threat(leaves, f32::INFINITY, true)),
        AbilityEffect::Leap { distance, .. } => {
            Some(threat(now + ticks(0.5), metres(distance) + 2.0, false))
        }
        _ => effect_reach(ability).map(|reach| threat(leaves, reach + 0.5, false)),
    }
}

/// What a slot's ability is for; `range` is how far the weapon aims, in metres.
fn role(placed: bool, ability: &Ability, range: f32) -> Role {
    match ability.effect {
        AbilityEffect::HealOverTime { .. } | AbilityEffect::Bandage { .. } => Role::Heal,
        AbilityEffect::Leap { distance, .. } => Role::Leap(metres(distance).min(range)),
        AbilityEffect::Blink { .. } => Role::Blink,
        AbilityEffect::Haste { .. } => Role::Haste,
        _ if placed => Role::Ground(ability.range.reach().map_or(range, metres).min(range)),
        _ if ability.combos.iter().any(|combo| combo.condition.is_some()) => Role::Payoff,
        _ => Role::Setup,
    }
}

/// The class slots the fighter may press now: off cooldown, paid for, and no move locking it.
fn ready_slots(own: &Own) -> Vec<Slot> {
    let kit = own.kit;
    if own.tell.lock > 0 {
        return Vec::new();
    }
    kit.kit
        .slots
        .iter()
        .enumerate()
        .filter_map(|(index, slot)| {
            let index = u8::try_from(index).ok()?;
            let ability = ability_of(
                kit,
                MoveRef::Slot {
                    slot: index,
                    empowered: false,
                },
            )?;
            let shown = own
                .fight
                .slots
                .iter()
                .find(|shown| shown.ability == ability.id)?;
            (shown.cooldown == 0 && own.fight.bar[0] >= shown.cost).then(|| Slot {
                index,
                mv: &slot.plain,
                ability,
                role: role(slot.placed, ability, kit.kit.weapon.range),
            })
        })
        .collect()
}

/// One tick's commands as they are decided.
struct Turn<'a> {
    zone: &'a ZoneSimulation,
    me: PlayerId,
    own: &'a Own,
    /// Where the bot looks: heading and pitch, in radians.
    look: [f32; 2],
    /// The movement keys, forward and to the right, measured from the look.
    keys: (i8, i8),
    inputs: Vec<ZoneCommand>,
    roll: bool,
    /// This tick's aim along the look, once an input needed it.
    aim: Option<FightAim>,
}

impl Turn<'_> {
    /// One fight input along the look.
    fn fight(&mut self, input: FightInput) {
        let aim = match self.aim {
            Some(aim) => aim,
            None => {
                let (rise, level) = (libm::sinf(self.look[1]), libm::cosf(self.look[1]));
                let at = self.own.at;
                let aim = self.aim_at([
                    at[0] + libm::sinf(self.look[0]) * level * 30.0,
                    at[1] + rise * 30.0,
                    at[2] + libm::cosf(self.look[0]) * level * 30.0,
                ]);
                self.aim = Some(aim);
                aim
            }
        };
        self.inputs.push(ZoneCommand::Fight { input, aim });
    }

    /// A placed slot cast on the ground point `ground`: one input presses and releases it.
    fn place(&mut self, slot: u8, ground: [f32; 3]) {
        let aim = self.aim_at(ground);
        self.inputs.push(ZoneCommand::Fight {
            input: FightInput::Ability(slot),
            aim,
        });
    }

    /// The basic input pressed and let go.
    fn press(&mut self) {
        self.fight(FightInput::Basic);
        self.fight(FightInput::BasicUp);
    }

    /// The aim a centred reticle looking at `toward` sends; along the look when the zone gives
    /// none.
    fn aim_at(&self, toward: [f32; 3]) -> FightAim {
        Sight::reticle(self.zone, self.me, self.own.at, toward).unwrap_or_else(|| {
            let most = f32::from(MAX_AIM_PITCH);
            #[allow(clippy::cast_possible_truncation)]
            let pitch =
                (self.look[1] * (65_536.0 / core::f32::consts::TAU)).clamp(-most, most) as i16;
            FightAim {
                yaw: yaw(self.look[0]),
                pitch,
            }
        })
    }

    /// The tick's commands: the movement keys with the look, the fight inputs, then the roll.
    fn commands(mut self) -> Vec<ZoneCommand> {
        // As a client does, it keeps the aim of the move under way current (#2098).
        if self.inputs.is_empty() && self.own.fight.aiming {
            self.fight(FightInput::Aim);
        }
        let mut commands = Vec::with_capacity(self.inputs.len() + 2);
        commands.push(ZoneCommand::Move {
            forward: self.keys.0,
            strafe: self.keys.1,
            facing: yaw(self.look[0]),
        });
        commands.extend(self.inputs);
        if self.roll {
            commands.push(ZoneCommand::Roll);
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sight::radians;

    #[test]
    fn the_same_seed_draws_the_same_and_another_seed_differently() {
        let draws = |seed| {
            let mut bot = Bot::new(Skill::AVERAGE, seed);
            (0..8).map(|_| bot.gauss().to_bits()).collect::<Vec<_>>()
        };
        assert_eq!(draws(7), draws(7));
        assert_ne!(draws(7), draws(8));
        let mut bot = Bot::new(Skill::AVERAGE, 3);
        assert!((0..1_000).all(|_| (0.0..1.0).contains(&bot.unit())));
    }

    #[test]
    fn an_angle_wraps_the_short_way() {
        let quarter = core::f32::consts::FRAC_PI_2;
        assert!((wrapped(radians(49_152)) + quarter).abs() < 1e-4);
        assert!(wrapped(core::f32::consts::TAU).abs() < 1e-4);
    }
}
