//! A competent player's rotation per class (#1765): an ordered priority list of class
//! abilities with the condition a player would use each under, then the class's filler. The
//! bot reads only its own projection (health, resource, cooldowns, auras, its target's cast
//! and auras, the units around it) and sends ordinary commands; the zone decides everything.
//!
//! Melee classes close in and keep pressing attack, circling a foe that turns frontal blows;
//! casters stand and cast, step back from a rooted foe, and swing their staff only at a foe
//! hugging them or when they cannot afford their filler.

use std::collections::BTreeMap;

use mmorpg_core::ability::{AbilityRange, ability_by_id};
use mmorpg_core::{
    AbilityEffect, AbilityId, AbilityUser, AuraKind, CreatureFamily, EntityKind, EntityRef,
    FamilyMelee, PlayerClass, WeaponFamily, ZoneCommand, ZoneEvent, ZoneSimulation, ZoneSnapshot,
    trig,
};

use super::{PLAYER, Skill};

/// When a rule fires, beyond the ability being learned, ready and affordable.
#[derive(Clone, Copy, Debug)]
enum When {
    /// Whenever usable.
    Always,
    /// To open: the target is still more than 6 m away.
    Opener,
    /// The target lacks this ability's aura.
    TargetLacks,
    /// The caster lacks this ability's aura.
    SelfLacks,
    /// The caster's health is below this percentage.
    HealthBelow(u32),
    /// The caster's health is below this percentage and it lacks the ability's aura.
    HurtAndLacks(u32),
    /// At least this many living creatures stand within 5 m of the caster.
    Crowd(usize),
    /// The target is casting.
    TargetCasting,
    /// The caster has no minion or companion.
    NoMinion,
    /// The target is within this many units.
    Within(i64),
}

#[derive(Clone, Copy, Debug)]
struct Rule {
    ability: u32,
    when: When,
}

const fn rule(ability: u32, when: When) -> Rule {
    Rule { ability, when }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Style {
    Melee,
    Caster,
}

/// Each class's priority list, most important first (ability IDs of `content/abilities/`).
fn rotation(class: PlayerClass) -> (Style, &'static [Rule]) {
    use When::*;
    match class {
        PlayerClass::Warden => (Style::Melee, {
            const RULES: &[Rule] = &[
                rule(17, Opener),         // Charge
                rule(3, HealthBelow(50)), // Rallying Cry
                rule(2, TargetCasting),   // Shield Bash
                rule(4, Crowd(2)),        // Cleave
                rule(1, Always),          // Heroic Strike
                rule(2, Within(250)),     // Shield Bash
            ];
            RULES
        }),
        PlayerClass::Ranger => (Style::Melee, {
            const RULES: &[Rule] = &[
                rule(7, Opener),      // Concussive Shot
                rule(8, Within(600)), // Rapid Fire
                rule(6, TargetLacks), // Serpent Sting
                rule(5, Always),      // Aimed Shot
                rule(19, Always),     // Piercing Shot
                rule(20, Always),     // Ricochet Shot
            ];
            RULES
        }),
        PlayerClass::Arcanist => (Style::Caster, {
            const RULES: &[Rule] = &[
                rule(11, SelfLacks),   // Arcane Barrier
                rule(10, Within(500)), // Frost Nova
                rule(21, Within(700)), // Frost Breath
                rule(12, Crowd(2)),    // Blizzard
                rule(16, Always),      // Fire Blast
                rule(9, Always),       // Firebolt
            ];
            RULES
        }),
        PlayerClass::Necromancer => (Style::Caster, {
            const RULES: &[Rule] = &[
                rule(29, SelfLacks),       // Bone Shield
                rule(45, NoMinion),        // Raise Skeleton
                rule(27, TargetLacks),     // Corruption
                rule(28, HealthBelow(60)), // Drain Life
                rule(26, Always),          // Shadow Bolt
            ];
            RULES
        }),
        PlayerClass::Rogue => (Style::Melee, {
            const RULES: &[Rule] = &[
                rule(42, Opener),        // Throwing Knife
                rule(33, Within(300)),   // Adrenaline Rush
                rule(32, TargetCasting), // Gouge
                rule(43, Crowd(2)),      // Venom Flask
                rule(44, Crowd(2)),      // Blasting Bomb
                rule(31, TargetLacks),   // Poisoned Blade
                rule(30, Always),        // Sinister Strike
            ];
            RULES
        }),
        PlayerClass::Cleric => (Style::Caster, {
            const RULES: &[Rule] = &[
                rule(37, SelfLacks),        // Divine Shield
                rule(35, HurtAndLacks(70)), // Renew
                rule(56, Always),           // Divine Reckoning
                rule(36, Within(1_800)),    // Holy Beam
                rule(34, Always),           // Smite
            ];
            RULES
        }),
        PlayerClass::Druid => (Style::Caster, {
            const RULES: &[Rule] = &[
                rule(41, SelfLacks),        // Barkskin
                rule(46, NoMinion),         // Call Companion
                rule(39, Within(600)),      // Entangling Roots
                rule(40, HurtAndLacks(60)), // Rejuvenation
                rule(38, Always),           // Wrath
            ];
            RULES
        }),
    }
}

/// The class's out-of-combat heal, if it has one.
const fn rest_heal(class: PlayerClass) -> Option<u32> {
    match class {
        PlayerClass::Cleric => Some(35),
        PlayerClass::Druid => Some(40),
        _ => None,
    }
}

/// Minimum ticks between two ability presses, and between two attack presses.
const PRESS_TICKS: u64 = 6;
/// Self-buffs and openers wait until a creature is this close.
const ENGAGE_UNITS: i64 = 2_600;
/// A caster swings at a foe nearer than this rather than casting at it.
const HUG_UNITS: i64 = 150;
/// A caster steps back from a rooted foe nearer than this …
const KITE_NEAR_UNITS: i64 = 700;
/// … until it is this far.
const KITE_FAR_UNITS: i64 = 1_300;
/// A skilled bot (#1770) rolls when a dodgeable blow is this many ticks from its contact: the
/// roll starts a tick later, so the contact falls inside its invulnerable window (#1763) while
/// it carries the bot sideways out of the blow's path.
const DODGE_PRESS_TICKS: u64 = 13;
/// It answers blows from attackers within this distance (10 m).
const DODGE_RANGE_UNITS: i64 = 1_000;
/// The player body's radius, which a footprint reaching it strikes.
const PLAYER_RADIUS: i64 = mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[0] as i64;
/// It walks this far beyond a footprint's edge (1 m).
const FOOTPRINT_MARGIN_UNITS: i64 = 100;
/// A cast must finish this long before a dodgeable blow lands to be started (0.25 s), the
/// cast bar's safe mark (`mmorpg-client-model::blow_clock`).
const DODGE_LEAD_TICKS: u64 = mmorpg_core::ticks_from_ms(250) as u64;

/// What a skilled bot (#1770) expects of a creature: a dodgeable blow or a special with a
/// ground footprint, landing at a zone tick.
#[derive(Clone, Copy, Debug)]
enum Threat {
    Blow { due: u64 },
    Footprint { due: u64, reach: i64 },
}

impl Threat {
    const fn due(self) -> u64 {
        match self {
            Self::Blow { due } | Self::Footprint { due, .. } => due,
        }
    }
}

/// The reach (units) of creature special `ability`'s ground footprint, if it strikes a fixed
/// area: a ring's radius, or a smash's range (its arc taken as the whole ring, to be safe).
fn footprint_reach(ability: AbilityId) -> Option<i64> {
    let ability = ability_by_id(ability)?;
    if !matches!(ability.user, AbilityUser::Creature) {
        return None;
    }
    match ability.effect {
        AbilityEffect::Stomp { radius, .. } => Some(i64::from(radius)),
        AbilityEffect::Smash { range, .. } => Some(i64::from(range)),
        _ => None,
    }
}

pub struct Bot {
    class: PlayerClass,
    style: Style,
    rules: &'static [Rule],
    sequence: u32,
    tick: u64,
    last_ability: Option<u64>,
    last_swing: Option<u64>,
    /// The held movement last sent: (forward, facing).
    held: (i8, u16),
    /// The held strafe last sent.
    strafe: i8,
    kiting: bool,
    /// The foe turns frontal blows (a shield or shell): circle it while striking.
    flank: bool,
    /// The foes' family, whose dodgeable attacks a skilled bot rolls from.
    family: CreatureFamily,
    skill: Skill,
    /// What each creature is about to do, from the projection's events (skilled only).
    threats: BTreeMap<EntityRef, Threat>,
    /// The zone tick of the last roll pressed.
    last_roll: Option<u64>,
    pub abilities_used: u32,
    pub swings: u32,
    pub rolls: u32,
}

struct Situation {
    me: [i32; 3],
    target: Option<(EntityRef, [i32; 3])>,
    distance: i64,
    facing: u16,
}

impl Bot {
    #[must_use]
    pub fn new(class: PlayerClass, flank: bool, family: CreatureFamily, skill: Skill) -> Self {
        let (style, rules) = rotation(class);
        Self {
            class,
            style,
            rules,
            sequence: 0,
            tick: 0,
            last_ability: None,
            last_swing: None,
            held: (0, 0),
            strafe: 0,
            kiting: false,
            flank,
            family,
            skill,
            threats: BTreeMap::new(),
            last_roll: None,
            abilities_used: 0,
            swings: 0,
            rolls: 0,
        }
    }

    /// Reads the projection's events for what the creatures are about to do (#1770): a beast
    /// beginning an attack that would leave it winded if missed (a charge or heavy attack), and
    /// a creature beginning a special with a ground footprint. Forgets what landed, was
    /// interrupted or died.
    fn watch(&mut self, view: &ZoneSnapshot) {
        for event in &view.events {
            match *event {
                ZoneEvent::CreatureAttackBegan {
                    source,
                    attack,
                    contact,
                } if mmorpg_core::winded_ticks(self.family, attack).is_some() => {
                    self.threats.insert(
                        source,
                        Threat::Blow {
                            due: view.tick + u64::from(contact),
                        },
                    );
                }
                ZoneEvent::CastStarted {
                    source: source @ EntityRef::Creature(_),
                    ability,
                    ticks,
                    ..
                } => {
                    if let Some(reach) = footprint_reach(ability) {
                        self.threats.insert(
                            source,
                            Threat::Footprint {
                                due: view.tick + u64::from(ticks),
                                reach,
                            },
                        );
                    }
                }
                ZoneEvent::Interrupted { target, .. } => {
                    self.threats.remove(&target);
                }
                ZoneEvent::Died { entity, .. } => {
                    self.threats.remove(&entity);
                }
                _ => {}
            }
        }
        self.threats.retain(|_, threat| threat.due() >= view.tick);
    }

    /// A skilled bot's answer to the threats (#1770): walk out of a footprint about to land, or
    /// roll sideways from a charge or heavy blow about to land. True when it moved this tick.
    fn evade(&mut self, zone: &mut ZoneSimulation, view: &ZoneSnapshot, me: [i32; 3]) -> bool {
        let position = |source: EntityRef| {
            view.entities
                .iter()
                .find(|unit| unit.entity() == source && !unit.flags.dead)
                .map(|unit| unit.position)
        };
        // A footprint first: the bot walks straight away from its caster until clear of it.
        let footprint = self
            .threats
            .iter()
            .find_map(|(&source, threat)| match *threat {
                Threat::Footprint { reach, .. } => position(source).filter(|&at| {
                    distance(me, at) <= (reach + PLAYER_RADIUS + FOOTPRINT_MARGIN_UNITS).pow(2)
                }),
                Threat::Blow { .. } => None,
            });
        if let Some(at) = footprint {
            let away = trig::yaw_from_vector(me[0] - at[0], me[2] - at[2]).unwrap_or(self.held.1);
            self.hold(zone, 1, away);
            return true;
        }
        let ready = self.last_roll.is_none_or(|tick| {
            view.tick
                > tick
                    + u64::from(mmorpg_core::roll::ROLL_TICKS)
                    + u64::from(mmorpg_core::roll::ROLL_COOLDOWN_TICKS)
        });
        if !ready {
            return false;
        }
        let blow = self
            .threats
            .iter()
            .find_map(|(&source, threat)| match *threat {
                Threat::Blow { due }
                    if (5..=DODGE_PRESS_TICKS).contains(&due.saturating_sub(view.tick)) =>
                {
                    position(source).filter(|&at| distance(me, at) <= DODGE_RANGE_UNITS.pow(2))
                }
                _ => None,
            });
        let Some(at) = blow else {
            return false;
        };
        // Sideways to the attacker: the roll follows the held strafe.
        let facing = trig::yaw_from_vector(at[0] - me[0], at[2] - me[2]).unwrap_or(self.held.1);
        self.hold_strafe(zone, 0, 1, facing);
        self.send(zone, ZoneCommand::Roll);
        self.last_roll = Some(view.tick);
        self.rolls += 1;
        true
    }

    /// Whether a skilled bot holds a cast of `ticks`: a dodgeable blow or footprint would land
    /// before it finished with time to dodge (#1770).
    fn holds_cast(&self, view: &ZoneSnapshot, ticks: u16) -> bool {
        self.skill == Skill::Skilled
            && self
                .threats
                .values()
                .any(|threat| threat.due() < view.tick + u64::from(ticks) + DODGE_LEAD_TICKS)
    }

    pub fn send(&mut self, zone: &mut ZoneSimulation, command: ZoneCommand) {
        self.sequence += 1;
        // A refusal arrives as an event; a well-formed command is never an error here.
        let _ = zone.apply_command(PLAYER, self.sequence, command);
    }

    fn hold(&mut self, zone: &mut ZoneSimulation, forward: i8, facing: u16) {
        self.hold_strafe(zone, forward, 0, facing);
    }

    fn hold_strafe(&mut self, zone: &mut ZoneSimulation, forward: i8, strafe: i8, facing: u16) {
        // Re-aim a held walk when it drifts by more than about 3°.
        let drift = self
            .held
            .1
            .wrapping_sub(facing)
            .min(facing.wrapping_sub(self.held.1));
        let moving = forward != 0 || strafe != 0;
        if self.held.0 != forward || self.strafe != strafe || (moving && drift > 550) {
            self.send(
                zone,
                ZoneCommand::Move {
                    forward,
                    strafe,
                    facing,
                },
            );
            self.held = (forward, facing);
            self.strafe = strafe;
        }
    }

    fn situation(&self, view: &ZoneSnapshot) -> Option<Situation> {
        let me = view
            .entities
            .iter()
            .find(|unit| unit.entity() == EntityRef::Player(PLAYER))?
            .position;
        let living = |unit: &&mmorpg_core::EntitySnapshot| {
            unit.kind == EntityKind::Creature && !unit.flags.dead && unit.flags.attackable
        };
        let target = view
            .viewer
            .target
            .and_then(|target| {
                view.entities
                    .iter()
                    .filter(living)
                    .find(|unit| unit.entity() == target)
            })
            .or_else(|| {
                view.entities
                    .iter()
                    .filter(living)
                    .min_by_key(|unit| (distance(me, unit.position), unit.id))
            })
            .map(|unit| (unit.entity(), unit.position));
        let (distance, facing) = target.map_or((i64::MAX, self.held.1), |(_, at)| {
            (
                distance(me, at),
                trig::yaw_from_vector(at[0] - me[0], at[2] - me[2]).unwrap_or(self.held.1),
            )
        });
        Some(Situation {
            me,
            target,
            distance,
            facing,
        })
    }

    /// One fighting tick's inputs.
    pub fn fight(&mut self, zone: &mut ZoneSimulation, view: &ZoneSnapshot) {
        self.tick += 1;
        let Some(situation) = self.situation(view) else {
            return;
        };
        // A skilled player reads wind-ups and footprints first, even mid-cast (#1770).
        // One with an interrupt ready closes in on its target's special and interrupts it
        // instead of walking out.
        if self.skill == Skill::Skilled {
            self.watch(view);
            let interrupting = view.target_detail.cast.is_some()
                && self.rules.iter().any(|rule| {
                    matches!(rule.when, When::TargetCasting) && self.usable(view, rule.ability, 0)
                });
            if !interrupting && self.evade(zone, view, situation.me) {
                return;
            }
        }
        let Some((target, _)) = situation.target else {
            self.hold(zone, 0, self.held.1);
            return;
        };
        if view.viewer.target != Some(target) {
            self.send(zone, ZoneCommand::SelectTarget(Some(target)));
        }
        if view.viewer.cast.is_some() {
            // Moving would break the cast or channel.
            return;
        }
        // A caster steps back from a rooted foe before casting again.
        let rooted = view
            .target_detail
            .auras
            .iter()
            .any(|aura| aura.kind == AuraKind::Root && aura.remaining > 30);
        if self.style == Style::Caster {
            if rooted && situation.distance < KITE_NEAR_UNITS.pow(2) {
                self.kiting = true;
            }
            if self.kiting && (!rooted || situation.distance >= KITE_FAR_UNITS.pow(2)) {
                self.kiting = false;
            }
            if self.kiting {
                self.hold(zone, 1, situation.facing.wrapping_add(32_768));
                return;
            }
        }
        if let Some(rule) = self.next_rule(view, &situation) {
            let ability = ability_by_id(AbilityId::new(rule)).expect("rotations name abilities");
            let instant = ability.cast.ticks() == 0;
            if !instant && (self.held.0 != 0 || self.strafe != 0) {
                self.hold(zone, 0, situation.facing);
                return;
            }
            let hostile = matches!(ability.range, AbilityRange::Units(_) | AbilityRange::Melee);
            self.send(
                zone,
                ZoneCommand::UseAbility {
                    ability: rule,
                    target: hostile.then_some(target),
                    facing: Some(situation.facing),
                },
            );
            self.held.1 = situation.facing;
            self.last_ability = Some(self.tick);
            self.abilities_used += 1;
            return;
        }
        // A foe hugging the caster (inside 1.5 m) is out of its bolts' line: swing instead.
        if self.style == Style::Caster
            && self.can_afford_filler(view)
            && situation.distance > HUG_UNITS.pow(2)
        {
            // Waiting for the global cooldown or a cast: stand facing the target.
            self.hold(zone, 0, situation.facing);
            return;
        }
        self.melee(zone, view, &situation);
    }

    /// One resting tick's inputs: stand still and use the class's heal while it lacks it.
    pub fn rest(&mut self, zone: &mut ZoneSimulation, view: &ZoneSnapshot) {
        self.tick += 1;
        self.hold(zone, 0, self.held.1);
        let Some(heal) = rest_heal(self.class) else {
            return;
        };
        let hurt = view.viewer.health * 100 < view.viewer.max_health * 80;
        if hurt
            && view.viewer.cast.is_none()
            && !view.auras.iter().any(|aura| aura.ability.get() == heal)
            && self.usable(view, heal, i64::MAX)
        {
            self.send(
                zone,
                ZoneCommand::UseAbility {
                    ability: heal,
                    target: None,
                    facing: None,
                },
            );
            self.last_ability = Some(self.tick);
        }
    }

    fn can_afford_filler(&self, view: &ZoneSnapshot) -> bool {
        let filler = self
            .rules
            .last()
            .expect("every rotation has a filler")
            .ability;
        let cost = ability_by_id(AbilityId::new(filler)).map_or(0, |ability| ability.cost);
        view.viewer
            .resource
            .is_some_and(|resource| resource.value >= cost)
    }

    fn usable(&self, view: &ZoneSnapshot, id: u32, distance: i64) -> bool {
        let Some(ability) = ability_by_id(AbilityId::new(id)) else {
            return false;
        };
        if ability.level > view.viewer.level
            || view.viewer.global_cooldown > 0
            || self
                .last_ability
                .is_some_and(|tick| self.tick < tick + PRESS_TICKS)
        {
            return false;
        }
        if view
            .cooldowns
            .iter()
            .any(|cooldown| cooldown.ability == ability.id && cooldown.remaining > 0)
        {
            return false;
        }
        if view
            .viewer
            .resource
            .is_none_or(|resource| resource.value < ability.cost)
        {
            return false;
        }
        match ability.range {
            AbilityRange::Units(reach) => distance <= i64::from(reach - 50).pow(2),
            AbilityRange::Melee => distance <= i64::from(ability.range.reach().unwrap_or(0)).pow(2),
            AbilityRange::SelfCentred | AbilityRange::Friendly(_) => true,
        }
    }

    fn next_rule(&self, view: &ZoneSnapshot, situation: &Situation) -> Option<u32> {
        if situation.distance > ENGAGE_UNITS.pow(2) {
            return None;
        }
        let health = view.viewer.health * 100;
        let max = view.viewer.max_health;
        self.rules
            .iter()
            .find(|rule| {
                let id = rule.ability;
                let mine = |auras: &[mmorpg_core::AuraView]| {
                    auras.iter().any(|aura| aura.ability.get() == id)
                };
                let wanted = match rule.when {
                    When::Always => true,
                    When::Opener => situation.distance > 600_i64.pow(2),
                    When::TargetLacks => !mine(&view.target_detail.auras),
                    When::SelfLacks => !mine(&view.auras),
                    When::HealthBelow(percent) => health < max * percent,
                    When::HurtAndLacks(percent) => health < max * percent && !mine(&view.auras),
                    When::Crowd(count) => {
                        view.entities
                            .iter()
                            .filter(|unit| {
                                unit.kind == EntityKind::Creature
                                    && !unit.flags.dead
                                    && distance(situation.me, unit.position) <= 500_i64.pow(2)
                            })
                            .count()
                            >= count
                    }
                    When::TargetCasting => view.target_detail.cast.is_some(),
                    When::NoMinion => !view
                        .entities
                        .iter()
                        .any(|unit| unit.kind == EntityKind::Minion && !unit.flags.dead),
                    When::Within(units) => situation.distance <= units.pow(2),
                };
                // A skilled caster holds a cast a blow would land on before it finished.
                let held = ability_by_id(AbilityId::new(id)).is_some_and(|ability| {
                    ability.cast.ticks() > 0 && self.holds_cast(view, ability.cast.ticks())
                });
                wanted && !held && self.usable(view, id, situation.distance)
            })
            .map(|rule| rule.ability)
    }

    /// Close to the weapon's standing strike reach and keep pressing attack.
    fn melee(&mut self, zone: &mut ZoneSimulation, view: &ZoneSnapshot, situation: &Situation) {
        let family = view
            .entities
            .iter()
            .find(|unit| unit.entity() == EntityRef::Player(PLAYER))
            .and_then(|unit| unit.flags.weapon)
            .unwrap_or(WeaponFamily::Unarmed);
        let reach = FamilyMelee::of(family)
            .chain
            .iter()
            .map(|strike| strike.reach_units)
            .min()
            .unwrap_or(0)
            - 10;
        if situation.distance > i64::from(reach).pow(2) {
            self.hold(zone, 1, situation.facing);
            return;
        }
        if self.flank {
            // Circle the foe so the blows land past its front.
            self.hold_strafe(zone, 0, 1, situation.facing);
        } else if self.held.0 != 0 || self.strafe != 0 {
            self.hold(zone, 0, situation.facing);
            return;
        }
        if self
            .last_swing
            .is_none_or(|tick| self.tick >= tick + PRESS_TICKS)
        {
            self.send(
                zone,
                ZoneCommand::Swing {
                    facing: situation.facing,
                    aim: None,
                },
            );
            self.held.1 = situation.facing;
            self.last_swing = Some(self.tick);
            self.swings += 1;
        }
    }
}

/// Squared XZ distance.
fn distance(a: [i32; 3], b: [i32; 3]) -> i64 {
    let dx = i64::from(b[0] - a[0]);
    let dz = i64::from(b[2] - a[2]);
    dx * dx + dz * dz
}
