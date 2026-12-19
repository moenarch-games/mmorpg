//! Why the zone decided a combat outcome (#1785, Atlas 5.6.i1785): a read-only log of the
//! decisions one tick made, for the combat sandbox's per-event inspector.
//!
//! Off by default and never canonical: a zone writes nothing here until
//! [`ZoneSimulation::set_explaining`] turns it on, and a replay turns it on for the one tick it
//! inspects. Each entry is written by the rule that made the decision, at the moment it made it,
//! from the values it used (the trace's frames and the bodies it tested, the creature's blow
//! ball and the target's volumes, the hit table's roll, the guard's lane and arc, the roll's
//! invulnerable window, each multiplier and absorb): there is no second interpreter of the
//! rules. Writing an entry reads state and changes none, so a tick explained runs, and digests,
//! exactly as it would unexplained.

use crate::hitbox_debug::{StrikeArea, UnitBody};
use crate::{CreatureAttack, EntityRef, PlayerId, StrikeHeight, ZoneSimulation};

/// One decision: which unit acted on which, and what the rule weighed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Explained {
    pub source: EntityRef,
    pub target: Option<EntityRef>,
    pub step: Step,
}

/// A body the strike tested, and whether the slash met it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub body: UnitBody,
    /// The slash (or slam) covered it this tick.
    pub covered: bool,
    /// The strike already struck it at an earlier tick, so it was not tested again (#1618).
    pub struck_before: bool,
}

/// A factor applied to an amount, in percent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Factor {
    pub name: &'static str,
    pub percent: u32,
}

/// What a step decided.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    /// The sample that reached a visible target before applying its reaction.
    Cut {
        contact: crate::hitbox_debug::CutContact,
        body: UnitBody,
        capsule: usize,
    },
    /// A weapon move scales a landed roll without another miss check.
    WeaponDamage {
        weapon: u32,
        percent: u16,
        amount: u32,
    },
    /// A player's basic strike's blade, tested over this tick's frames (#1315, #1618): every
    /// body near enough to test, and which the slash covered. `strike.slash` is aimed at the
    /// nearest unit ahead as the hitbox view draws it; each body is tested with the slash aimed
    /// at it (or at the camera's `aim`).
    Sweep {
        strike: StrikeArea,
        /// The slash frames tested this tick, `[from, to)`.
        frames: [usize; 2],
        aim: Option<i16>,
        candidates: Vec<Candidate>,
    },
    /// A jumping strike's slam at touchdown: the sector from the feet, its reach, arc and height
    /// band.
    Slam {
        strike: StrikeArea,
        candidates: Vec<Candidate>,
    },
    /// The strike's damage range: the weapon's, scaled by the strike variant's percent.
    StrikeRange {
        weapon: [u16; 2],
        percent: u32,
        range: [u16; 2],
    },
    /// A creature began an attack at its target: its XZ centre distance within its reach
    /// (plus a set piece's leap).
    AttackBegins {
        attack: Option<CreatureAttack>,
        distance: i32,
        reach: i32,
        leap: i32,
        contact: Option<u16>,
    },
    /// A creature's blow at its contact (#1539): its striking part's ball (with
    /// [`crate::CREATURE_ATTACK_SLACK_UNITS`] of slack) or a humanoid's sword slash, against the
    /// target's volumes where they stand now.
    Blow {
        attack: CreatureAttack,
        /// The ball's centre and radius, slack included; `None` for a sword.
        ball: Option<([i32; 3], i32)>,
        slack: i32,
        facing: u16,
        half_arc: u16,
        /// Something blocks combat between the two (a wall, a safe area).
        blocked: bool,
        lands: bool,
        attacker: Option<UnitBody>,
        /// The target's dodge roll at the contact (#1763): inside its invulnerable window the blow
        /// passes through, whatever it meets.
        roll: Option<RollWindow>,
        body: Option<UnitBody>,
    },
    /// The unit turned the attack aside without a roll: a creature evading home or a handoff
    /// corridor, or a ward.
    Evading { reason: &'static str },
    /// The zone's melee forgiveness (#1764) made a basic strike meet a body its exact blade
    /// missed: the blade `tolerance` units thicker and, where that alone still missed, the
    /// slash turned from the striker's `facing` to `turned`, toward the body (aim magnetism).
    Forgiven {
        tolerance: u16,
        facing: u16,
        turned: Option<u16>,
    },
    /// The shared hit table (`sim_combat::unit::roll_swing`): the percentile roll, the base
    /// damage drawn in the range, and the factors after it.
    HitTable {
        range: [u16; 2],
        roll: u32,
        miss_below: u32,
        critical_below: u32,
        base: u32,
        missed: bool,
        critical: bool,
        factors: Vec<Factor>,
        amount: u32,
    },
    /// A player's shield guard (#155): the lane it holds, the lane the blow came in, the
    /// defender's facing, the arc and the impact against the break threshold.
    Guard {
        guarded: Option<StrikeHeight>,
        struck: Option<StrikeHeight>,
        facing: u16,
        /// Yaw from the defender to the attacker.
        bearing: Option<u16>,
        arc_centre: u16,
        half_arc: u16,
        impact: Option<i64>,
        break_at: i64,
        outcome: &'static str,
    },
    /// A shield-bearing creature's front (#953): it turned the blow.
    Shield { facing: u16, half_arc: u16 },
    /// One of an ability's combos (#1771): its condition, whether it held, and its payoff.
    Combo {
        ability: u32,
        index: usize,
        combo: crate::ability::Combo,
        held: bool,
    },
    /// Damage taken: the incoming amount, a roll's invulnerable window (#1763), the factors on
    /// the target (Exposed, punish windows), what absorbs took and what was dealt.
    Damage {
        incoming: u32,
        roll: Option<RollWindow>,
        factors: Vec<Factor>,
        absorbed: u32,
        /// A floor the blow may not take health below (the courtyard veteran's).
        floor: u32,
        dealt: u32,
        outcome: &'static str,
    },
}

/// What a player's guard weighed against one blow, as far as it got: the lane it holds (none
/// when no guard protects), the lane the blow came in, the facing and the attacker's bearing,
/// and the impact once the blow was inside the arc.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GuardTrace {
    pub guarded: Option<StrikeHeight>,
    pub struck: Option<StrikeHeight>,
    pub facing: u16,
    pub bearing: Option<u16>,
    pub impact: Option<i64>,
}

/// A dodge roll when a blow arrived: ticks into it and the invulnerable window `[from, to)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RollWindow {
    pub ticks: u16,
    pub window: [u16; 2],
    pub invulnerable: bool,
}

impl ZoneSimulation {
    /// Turns the decision log on (empty) or off (#1785). Never canonical: the snapshot, digest
    /// and every outcome are the same either way.
    pub fn set_explaining(&mut self, on: bool) {
        self.explain = on.then(Vec::new);
    }

    /// The decisions logged since the last take, in the order they were made.
    pub fn take_explained(&mut self) -> Vec<Explained> {
        self.explain
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Whether decisions are being logged.
    pub(crate) const fn explaining(&self) -> bool {
        self.explain.is_some()
    }

    /// Logs one decision while explaining.
    pub(crate) fn explained(&mut self, source: EntityRef, target: Option<EntityRef>, step: Step) {
        if let Some(log) = self.explain.as_mut() {
            log.push(Explained {
                source,
                target,
                step,
            });
        }
    }

    /// Logs a basic strike's sweep (or a jumping strike's slam) that covered `victims`.
    pub(crate) fn explain_strike(
        &mut self,
        player_id: PlayerId,
        pending: &crate::PendingStrike,
        victims: &[crate::cleave::StrikeVictim],
    ) {
        if !self.explaining() {
            return;
        }
        let Some(strike) = self.strike_area(player_id, *pending) else {
            return;
        };
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let profile = crate::melee::strike_profile_of(player, pending.family, pending.variant);
        let [x, y, z] = strike.feet;
        let feet = sim_foundation::physics::Vec3i::new(x, y, z);
        let near: Vec<EntityRef> = self
            .trace_candidates(player_id, feet, profile, &[], |_| true)
            .unwrap_or_default()
            .into_iter()
            .map(|(entity, _)| entity)
            .chain(victims.iter().map(|hit| hit.target))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let candidates = near
            .into_iter()
            .filter_map(|entity| {
                Some(Candidate {
                    body: self.debug_body(entity)?,
                    covered: victims.iter().any(|hit| hit.target == entity),
                    struck_before: pending.struck.contains(&Some(entity))
                        && !victims.iter().any(|hit| hit.target == entity),
                })
            })
            .collect();
        let source = EntityRef::Player(player_id);
        let mut forgiven = Vec::new();
        let step = if pending.variant == crate::StrikeVariant::Jumping {
            Step::Slam { strike, candidates }
        } else {
            let frames = sim_combat::trace::tick_frames(
                pending.contact,
                crate::PendingStrike::countdown(pending.family, pending.variant),
            );
            // A body only the forgiveness reached says so after the sweep (#1764).
            forgiven = victims
                .iter()
                .filter_map(|hit| {
                    let victim = hit.target;
                    let step = self.strike_forgiveness(
                        player_id,
                        player.facing,
                        (pending.family, pending.variant),
                        pending.aim,
                        profile,
                        frames.clone(),
                        victim,
                    )?;
                    Some((victim, step))
                })
                .collect();
            Step::Sweep {
                strike,
                frames: [frames.start, frames.end],
                aim: pending.aim,
                candidates,
            }
        };
        self.explained(source, None, step);
        for (victim, step) in forgiven {
            self.explained(source, Some(victim), step);
        }
    }

    /// Logs a strike's damage range: the `weapon`'s scaled by the variant's `percent`.
    pub(crate) fn explain_range(
        &mut self,
        player_id: PlayerId,
        weapon: [u16; 2],
        percent: u16,
        range: [u16; 2],
    ) {
        self.explained(
            EntityRef::Player(player_id),
            None,
            Step::StrikeRange {
                weapon,
                percent: u32::from(percent),
                range,
            },
        );
    }

    /// Logs a creature's blow at `target` at its contact.
    pub(crate) fn explain_blow(
        &mut self,
        source: EntityRef,
        target: EntityRef,
        attack: CreatureAttack,
        blocked: bool,
        lands: bool,
    ) {
        if !self.explaining() {
            return;
        }
        let heavy = attack == CreatureAttack::Heavy;
        let ball = match source {
            EntityRef::Creature(id) => self.creature_blow_ball(id, heavy),
            _ => None,
        };
        let facing = match source {
            EntityRef::Creature(id) => self.creatures.get(&id).map_or(0, |c| c.facing),
            _ => 0,
        };
        let step = Step::Blow {
            attack,
            ball,
            slack: crate::CREATURE_ATTACK_SLACK_UNITS,
            facing,
            half_arc: crate::BITE_HALF_ARC,
            blocked,
            lands,
            attacker: self.debug_body(source),
            roll: match target {
                EntityRef::Player(id) => self.roll_window(id),
                _ => None,
            },
            body: self.debug_body(target),
        };
        self.explained(source, Some(target), step);
    }

    /// Logs a creature beginning an attack at `target`.
    pub(crate) fn explain_attack_begins(
        &mut self,
        creature_id: crate::CreatureId,
        target: EntityRef,
        attack: Option<CreatureAttack>,
        leap: i32,
        contact: Option<u16>,
    ) {
        if !self.explaining() {
            return;
        }
        let source = EntityRef::Creature(creature_id);
        let (Some(from), Ok(to)) = (
            self.world.body(crate::entity::body_id(source)),
            self.unit_position(target),
        ) else {
            return;
        };
        let from = from.position();
        let distance = i32::try_from(crate::trig::xz_length(from.x - to[0], from.z - to[2]))
            .unwrap_or(i32::MAX);
        let reach = Self::creature_content(&self.content, creature_id)
            .map_or(0, |(_, template)| {
                crate::ai::creature_reach(template, target)
            });
        self.explained(
            source,
            Some(target),
            Step::AttackBegins {
                attack,
                distance,
                reach,
                leap,
                contact,
            },
        );
    }

    /// Logs a hit table roll of `range` and the factors applied after it.
    pub(crate) fn explain_hit_table(
        &mut self,
        source: EntityRef,
        target: EntityRef,
        range: [u16; 2],
        roll: sim_combat::unit::SwingRoll,
        factors: Vec<Factor>,
        outcome: crate::unit::Swing,
    ) {
        if !self.explaining() {
            return;
        }
        let amount = match outcome {
            crate::unit::Swing::Hit { amount, .. } => u32::from(amount),
            crate::unit::Swing::Miss => 0,
        };
        let (missed, critical) = match roll.swing {
            crate::unit::Swing::Miss => (true, false),
            crate::unit::Swing::Hit { critical, .. } => (false, critical),
        };
        self.explained(
            source,
            Some(target),
            Step::HitTable {
                range,
                roll: roll.roll,
                miss_below: crate::unit::MISS_PERCENT,
                critical_below: crate::unit::MISS_PERCENT + crate::unit::CRITICAL_PERCENT,
                base: roll.base,
                missed,
                critical,
                factors,
                amount,
            },
        );
    }

    /// Logs a unit turning an attack aside without a roll.
    pub(crate) fn explain_evading(
        &mut self,
        source: EntityRef,
        target: EntityRef,
        reason: &'static str,
    ) {
        self.explained(source, Some(target), Step::Evading { reason });
    }

    /// Logs player `player_id`'s guard against `source`'s blow.
    pub(crate) fn explain_guard(
        &mut self,
        source: EntityRef,
        player_id: PlayerId,
        trace: GuardTrace,
        outcome: crate::guard::GuardOutcome,
    ) {
        if !self.explaining() {
            return;
        }
        let outcome = match outcome {
            crate::guard::GuardOutcome::Unguarded if trace.guarded.is_none() => "no guard raised",
            crate::guard::GuardOutcome::Unguarded if trace.struck != trace.guarded => {
                "guarded the wrong lane"
            }
            crate::guard::GuardOutcome::Unguarded => "outside the guard's arc",
            crate::guard::GuardOutcome::Blocked(_) => "blocked",
            crate::guard::GuardOutcome::Broken(_) => "guard broken",
        };
        self.explained(
            source,
            Some(EntityRef::Player(player_id)),
            Step::Guard {
                guarded: trace.guarded,
                struck: trace.struck,
                facing: trace.facing,
                bearing: trace.bearing,
                arc_centre: trace.facing.wrapping_add(crate::guard::GUARD_ARC_OFFSET),
                half_arc: crate::guard::GUARD_ARC_HALF_WIDTH,
                impact: trace.impact,
                break_at: i64::from(crate::guard::GUARD_BREAK_IMPACT),
                outcome,
            },
        );
    }

    /// Logs a shield-bearing creature turning player `attacker`'s blow on its front (#953).
    pub(crate) fn explain_shield(&mut self, attacker: PlayerId, creature_id: crate::CreatureId) {
        if !self.explaining() {
            return;
        }
        let facing = self.creatures.get(&creature_id).map_or(0, |c| c.facing);
        self.explained(
            EntityRef::Player(attacker),
            Some(EntityRef::Creature(creature_id)),
            Step::Shield {
                facing,
                half_arc: crate::FLANK_FRONT_HALF_ARC,
            },
        );
    }

    /// Logs creature `creature_id`'s hit table roll in `range` at `target`, its `attack`'s and
    /// its boss profile's factors and the `outcome` they made.
    pub(crate) fn explain_creature_swing(
        &mut self,
        creature_id: crate::CreatureId,
        (target, range): (EntityRef, [u16; 2]),
        roll: sim_combat::unit::SwingRoll,
        attack: CreatureAttack,
        outcome: crate::unit::Swing,
    ) {
        if !self.explaining() {
            return;
        }
        let mut factors = Vec::new();
        if attack.damage(100) != 100 {
            factors.push(Factor {
                name: "heavy attack",
                percent: attack.damage(100),
            });
        }
        if let crate::unit::Swing::Hit { amount, critical } = outcome {
            let raw = if critical {
                roll.base * 3 / 2
            } else {
                roll.base
            };
            let before = attack.damage(raw);
            if before > 0 && u32::from(amount) != before {
                factors.push(Factor {
                    name: "boss attempt profile",
                    percent: u32::from(amount) * 100 / before,
                });
            }
        }
        self.explain_hit_table(
            EntityRef::Creature(creature_id),
            target,
            range,
            roll,
            factors,
            outcome,
        );
    }

    /// The roll `player_id` is in when a blow arrives, if any.
    pub(crate) fn roll_window(&self, player_id: PlayerId) -> Option<RollWindow> {
        let player = self.players.get(&player_id)?;
        let sim_movement::Roll::Rolling { ticks, .. } = player.roll else {
            return None;
        };
        let feel = self.content.movement_feel();
        Some(RollWindow {
            ticks,
            window: feel.roll_invulnerable_ticks,
            invulnerable: player.roll.invulnerable(feel),
        })
    }

    /// The strongest Exposed on `target` (#1771) as a factor; none without one.
    pub(crate) fn exposed_factor(&self, target: EntityRef) -> Vec<Factor> {
        let percent = self.exposed_percent(target);
        (percent > 0)
            .then(|| Factor {
                name: "exposed",
                percent: 100 + u32::try_from(percent).unwrap_or(u32::MAX - 100),
            })
            .into_iter()
            .collect()
    }

    /// Logs damage to `target`: `incoming` before the target's own factors, then what absorbs
    /// took and what it lost.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn explain_damage(
        &mut self,
        source: EntityRef,
        target: EntityRef,
        incoming: u32,
        absorbed: u32,
        floor: u32,
        dealt: u32,
        outcome: &'static str,
    ) {
        if !self.explaining() {
            return;
        }
        let roll = match target {
            EntityRef::Player(id) => self.roll_window(id),
            _ => None,
        };
        let mut factors = self.exposed_factor(target);
        // A beast winded after its missed charge or heavy attack takes the punish window's more (#1770).
        if let EntityRef::Creature(id) = target
            && self
                .creatures
                .get(&id)
                .is_some_and(|creature| creature.winded > 0)
        {
            factors.push(Factor {
                name: "winded: punish window",
                percent: u32::from(
                    crate::content::greyhaven_vale::combat_tuning::winded().damage_percent,
                ),
            });
        }
        self.explained(
            source,
            Some(target),
            Step::Damage {
                incoming,
                roll,
                factors,
                absorbed,
                floor,
                dealt,
                outcome,
            },
        );
    }
}
