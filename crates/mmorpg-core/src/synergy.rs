//! Class combos and cross-class synergies (#1771, Atlas 5.2.i1771).
//!
//! An ability's combos are data ([`crate::ability::Combo`], authored under `combos` in
//! `content/abilities/<class>.json`): "when the unit this lands on bears a status, the hit gains
//! a payoff". The rule here is the one generic path every combo runs through:
//!
//! - **Condition.** An aura of a kind from anyone (any Root, Chilled, Exposed, Judged, a stun),
//!   or the caster's own aura of one ability (its Serpent Sting, Poisoned Blade, Corruption). No
//!   condition always holds.
//! - **Payoff**, in this order: a refund of class resource and of the ability's own running
//!   cooldown; the matched damage over time detonated (its undelivered rest dealt at once) or the
//!   matched auras consumed; the matched aura refreshed; a status applied (Chilled, Exposed,
//!   Judged, a bleed). The hit's damage percent, leech and a chain's extra jumps go back to the
//!   effect that asked.
//! - Everything is read on the unit when the effect lands, so a combo is server-authoritative
//!   and deterministic like every other outcome.
//!
//! The shared statuses work everywhere: Exposed raises the damage its bearer takes from anyone
//! ([`ZoneSimulation::exposed`]), Chilled slows movement like a snare (`aura::speed_percent`) and
//! holds a creature's wind-up countdown on some ticks ([`windup_held`]).

#[cfg(test)]
use crate::ability::Combo;
use crate::ability::{Ability, AbilityEffect, AuraKind, ComboCondition, scaled};
use crate::aura::Aura;
use crate::{EntityRef, PlayerId, ZoneError, ZoneEvent, ZoneSimulation};

/// What one hit gains from its ability's combos on one unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Payoff {
    /// The hit's damage in percent.
    pub(crate) damage_percent: u32,
    /// The caster heals by this percent of the health the hit took.
    pub(crate) leech_percent: u32,
    pub(crate) extra_jumps: u8,
}

impl Payoff {
    pub(crate) const NONE: Self = Self {
        damage_percent: 100,
        leech_percent: 0,
        extra_jumps: 0,
    };

    /// `amount` at the payoff's damage percent.
    pub(crate) fn scale(self, amount: u32) -> u32 {
        u32::try_from(u64::from(amount) * u64::from(self.damage_percent) / 100).unwrap_or(u32::MAX)
    }
}

/// Whether `aura` is what `condition` looks for, for `caster`.
fn matches(condition: ComboCondition, caster: EntityRef, aura: &Aura) -> bool {
    match condition {
        ComboCondition::Kind(kind) => aura.kind() == Some(kind),
        ComboCondition::Own(ability) => aura.ability == ability && aura.caster == caster,
    }
}

/// Whether `combo`'s condition holds on a unit bearing `auras`, for `caster`.
#[cfg(test)]
fn holds(combo: &Combo, caster: EntityRef, auras: &[Aura]) -> bool {
    combo
        .condition
        .is_none_or(|condition| auras.iter().any(|aura| matches(condition, caster, aura)))
}

/// The share of a creature wind-up Chilled adds, in percent: the strongest Chilled's.
fn windup_percent(auras: &[Aura]) -> u64 {
    auras
        .iter()
        .filter_map(|aura| match crate::ability_by_id(aura.ability)?.effect {
            AbilityEffect::Status {
                kind: AuraKind::Chilled,
                windup_percent,
                ..
            } => Some(u64::from(windup_percent)),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// Whether a creature bearing `auras` holds its attack's wind-up countdown on `tick` (#1771):
/// Chilled's `p` percent holds `p` of every `100 + p` ticks, spread evenly, so a wind-up runs
/// `p` percent longer.
pub(crate) fn windup_held(auras: &[Aura], tick: u64) -> bool {
    let percent = windup_percent(auras);
    percent > 0 && {
        let cycle = 100 + percent;
        (tick + 1) * percent / cycle > tick * percent / cycle
    }
}

/// The damage over time `aura` has not delivered yet: its total less its pulses so far.
fn undelivered(aura: &Aura) -> u32 {
    let Some(spec) = aura.spec() else {
        return 0;
    };
    let pulses = spec.duration.checked_div(spec.period).unwrap_or(0);
    if pulses == 0 {
        return 0;
    }
    let done = aura.elapsed() / spec.period;
    let delivered = u32::from(aura.amount) * u32::from(done) / u32::from(pulses);
    u32::from(aura.amount).saturating_sub(delivered)
}

impl ZoneSimulation {
    /// The auras `unit` bears; none for a unit that keeps none.
    pub(crate) fn auras_of(&self, unit: EntityRef) -> &[Aura] {
        match unit {
            EntityRef::Player(id) => self.players.get(&id).map_or(&[], |p| &p.auras),
            EntityRef::Creature(id) => self.creatures.get(&id).map_or(&[], |c| &c.auras),
            EntityRef::Npc(_) | EntityRef::Minion(_) => &[],
        }
    }

    /// `amount` of damage to `target` raised by its strongest Exposed (#1771), from anyone.
    pub(crate) fn exposed(&self, target: EntityRef, amount: u32) -> u32 {
        let percent = self.exposed_percent(target);
        u32::try_from(u64::from(amount) * (100 + percent) / 100).unwrap_or(u32::MAX)
    }

    /// The strongest Exposed on `target` in percent, 0 without one.
    pub(crate) fn exposed_percent(&self, target: EntityRef) -> u64 {
        self.auras_of(target)
            .iter()
            .filter(|aura| aura.kind() == Some(AuraKind::Exposed))
            .map(|aura| u64::from(aura.amount))
            .max()
            .unwrap_or(0)
    }

    /// Runs `ability`'s combos on `victim` as `player_id`'s hit lands, applying their side
    /// effects, and returns what the hit itself gains.
    pub(crate) fn combo_hit(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        victim: EntityRef,
        now: u64,
    ) -> Result<Payoff, ZoneError> {
        let mut payoff = Payoff::NONE;
        if ability.combos.is_empty() || !self.attackable_by_player(player_id, victim) {
            return Ok(payoff);
        }
        let caster = EntityRef::Player(player_id);
        let level = self
            .players
            .get(&player_id)
            .map_or(1, |player| player.level);
        for (index, combo) in ability.combos.iter().enumerate() {
            let matched: Vec<Aura> = match combo.condition {
                None => Vec::new(),
                Some(condition) => self
                    .auras_of(victim)
                    .iter()
                    .filter(|aura| matches(condition, caster, aura))
                    .copied()
                    .collect(),
            };
            let held = combo.condition.is_none() || !matched.is_empty();
            if self.explaining() {
                let step = crate::explain::Step::Combo {
                    ability: ability.id.get(),
                    index,
                    combo: *combo,
                    held,
                };
                self.explained(caster, Some(victim), step);
            }
            if !held {
                continue;
            }
            payoff.damage_percent = payoff.damage_percent * u32::from(combo.damage_percent) / 100;
            payoff.leech_percent += u32::from(combo.leech_percent);
            payoff.extra_jumps = payoff.extra_jumps.saturating_add(combo.extra_jumps);
            self.refund(player_id, combo.refund);
            if combo.cooldown_percent < 100 {
                self.update_player(player_id, |player| {
                    for cooldown in &mut player.cooldowns {
                        if cooldown.ability == ability.id {
                            cooldown.remaining = u16::try_from(
                                u32::from(cooldown.remaining) * u32::from(combo.cooldown_percent)
                                    / 100,
                            )
                            .unwrap_or(cooldown.remaining);
                        }
                    }
                    player.cooldowns.retain(|cooldown| cooldown.remaining > 0);
                });
            }
            if combo.detonate || combo.consume {
                for aura in &matched {
                    self.remove_aura(victim, *aura);
                    if combo.detonate {
                        let rest = undelivered(aura);
                        if rest > 0 {
                            self.player_damages_unit(player_id, victim, rest, false, now)?;
                        }
                    }
                }
            }
            if combo.refresh {
                for aura in matched {
                    if let Some(spec) = aura.spec() {
                        self.put_aura(
                            victim,
                            Aura {
                                remaining: spec.duration,
                                ..aura
                            },
                        );
                    }
                }
            }
            if let Some(status) = combo.apply.and_then(crate::ability_by_id)
                && let Some(spec) = status.aura()
            {
                let amount = match status.effect {
                    AbilityEffect::Status { percent, .. } => percent,
                    AbilityEffect::DamageOverTime {
                        base, per_level, ..
                    } => scaled(base, per_level, level),
                    _ => 0,
                };
                let aura = Aura {
                    ability: status.id,
                    caster,
                    remaining: spec.duration,
                    amount,
                };
                self.hostile_aura(player_id, victim, aura)?;
            }
        }
        Ok(payoff)
    }

    /// Heals `player_id` by `payoff`'s leech share of the `taken` health a hit of `ability`
    /// cost its victim.
    pub(crate) fn combo_leech(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        payoff: Payoff,
        taken: u32,
    ) {
        let heal = taken * payoff.leech_percent / 100;
        if heal > 0 {
            self.heal_player(player_id, EntityRef::Player(player_id), ability.id, heal);
        }
    }

    /// A hit of `amount` from `player_id`'s `ability` on `victim` with its combos: their side
    /// effects, the damage at the payoff's percent (a melee blow through guards and stance), and
    /// the leech. Returns the payoff.
    pub(crate) fn combo_damage(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        victim: EntityRef,
        amount: u32,
        now: u64,
    ) -> Result<Payoff, ZoneError> {
        let payoff = self.combo_hit(player_id, ability, victim, now)?;
        let before = self.struck_health(victim);
        self.player_damages_unit(player_id, victim, payoff.scale(amount), false, now)?;
        let taken = before.saturating_sub(self.struck_health(victim));
        self.combo_leech(player_id, ability, payoff, taken);
        Ok(payoff)
    }

    /// Removes `aura` from `unit` and reports it, as a consuming combo does.
    fn remove_aura(&mut self, unit: EntityRef, aura: Aura) {
        let auras = match unit {
            EntityRef::Player(id) => self.players.get_mut(&id).map(|p| &mut p.auras),
            EntityRef::Creature(id) => self.creatures.get_mut(&id).map(|c| &mut c.auras),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        };
        let Some(auras) = auras else {
            return;
        };
        let before = auras.len();
        auras.retain(|other| (other.ability, other.caster) != (aura.ability, aura.caster));
        if auras.len() < before {
            self.notify_units(
                [Some(aura.caster), Some(unit)],
                ZoneEvent::AuraRemoved {
                    source: aura.caster,
                    target: unit,
                    ability: aura.ability,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ability::ids;

    fn aura(ability: crate::AbilityId, caster: u32, remaining: u16, amount: u16) -> Aura {
        Aura {
            ability,
            caster: EntityRef::Player(caster),
            remaining,
            amount,
        }
    }

    #[test]
    fn chilled_holds_its_share_of_a_wind_up() {
        let chilled = [aura(ids::CHILLED, 1, 100, 30)];
        let held = (0..130).filter(|&tick| windup_held(&chilled, tick)).count();
        assert_eq!(
            held, 30,
            "30 of every 130 ticks: a wind-up runs 30 % longer"
        );
        assert!((0..130).all(|tick| !windup_held(&[], tick)));
    }

    #[test]
    fn a_damage_over_time_detonates_its_undelivered_rest() {
        let sting = crate::ability_by_id(ids::SERPENT_STING).unwrap();
        let spec = sting.aura().unwrap();
        let fresh = aura(ids::SERPENT_STING, 1, spec.duration, 50);
        assert_eq!(undelivered(&fresh), 50);
        // Two of five pulses delivered: 20 of 50.
        let later = aura(ids::SERPENT_STING, 1, spec.duration - 2 * spec.period, 50);
        assert_eq!(undelivered(&later), 30);
    }

    #[test]
    fn own_conditions_need_the_casters_aura_and_kinds_take_anyones() {
        let piercing = crate::ability_by_id(ids::PIERCING_SHOT).unwrap();
        let detonate = piercing.combos[0];
        let caster = EntityRef::Player(1);
        assert!(holds(
            &detonate,
            caster,
            &[aura(ids::SERPENT_STING, 1, 60, 30)]
        ));
        assert!(!holds(
            &detonate,
            caster,
            &[aura(ids::SERPENT_STING, 2, 60, 30)]
        ));
        let wrath = crate::ability_by_id(ids::WRATH).unwrap();
        let rooted = [aura(ids::FROST_NOVA, 7, 60, 0)];
        assert!(holds(&wrath.combos[0], caster, &rooted));
        assert!(!holds(&wrath.combos[0], caster, &[]));
    }
}
