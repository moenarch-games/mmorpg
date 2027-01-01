//! The blows of one tick land together (#1912, Atlas 5.2.i1912).
//!
//! Two fighters whose attacks reach each other in the same tick trade blows: both land. So a
//! touch is only **accepted** where the adapter finds it (a fighter's cut or an ability that
//! strikes at once in [`ZoneSimulation::advance_fight`], a foe's blow in the creature swing
//! step), with everything it takes from its striker fixed there: its damage, the way it throws,
//! where its blade met the body and who was in the middle of a roll. All accepted blows **land**
//! once the last attack of the tick was worked out ([`ZoneSimulation::settle_exchange`]):
//!
//! 1. each takes its health, gives its credit and tells where it met the body, through the
//!    zone's own damage functions. A striker that fell to another of them still lands its own;
//!    nobody dies or is paid twice;
//! 2. each pair that struck one another is told once ([`ZoneEvent::MutualImpact`]);
//! 3. the weapons' and foes' blows stagger and throw whoever still stands.
//!
//! What a blow does is seen by the next tick's fighters, so a blow one tick earlier still ends an
//! attack that has not landed. There is no wider window than the tick.
//!
//! **No ID decides who lands.** Blows land weapon blows first, then abilities by their catalogue
//! ID, then foes' blows, so what one does to another's is decided by what they are. A fighter's
//! blow before a foe's means one that falls while felling a foe is still credited with it. IDs
//! only order equal blows; between two killers of a third unit that picks the one named.
//!
//! **Which attacks take part.** A creature that strikes by its own clip's contact point does so
//! at once in the same swing step (its specials as their casts end), before any accepted blow
//! lands, and a minion too, so they trade blows by the same rule until they fight on a skeleton
//! (#1896). No path makes a creature strike a creature. A shot in the air is its own: it was
//! loosed earlier, nothing here takes it back, and its hit is no part of a mutual impact.

use std::collections::BTreeSet;

use sim_fight::MoveRef;
use sim_fight::source::Reaction;

use crate::entity::EntityRef;
use crate::{Ability, AbilityEffect, PlayerId, ZoneError, ZoneEvent, ZoneSimulation};

/// An accepted blow: everything of its striker it needs, whatever becomes of the striker.
#[derive(Clone, Copy, Debug)]
pub(super) struct Landing {
    source: EntityRef,
    /// The unit it touched; `None` for an area round the striker or a point.
    target: Option<EntityRef>,
    /// The way a throw carries the target (XZ).
    away: [i64; 2],
    blow: Blow,
    /// Where the weapon met the target's body (#1817).
    contact: Option<crate::BladeContact>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Blow {
    /// A fighter's weapon by its move, at its damage.
    Weapon {
        mv: MoveRef,
        token: u32,
        amount: u32,
        reaction: Reaction,
        throw_cm: u32,
    },
    /// A fighter's ability that strikes at once: on the target, else round `at`, else round the
    /// fighter.
    Ability {
        ability: &'static Ability,
        token: u32,
        at: Option<[i32; 3]>,
    },
    /// A foe's blow, at its damage.
    Foe {
        amount: u32,
        reaction: Reaction,
        throw_cm: u32,
    },
}

impl Blow {
    /// Where the blow stands among the tick's: by what it is, never by whose.
    fn order(&self) -> (u8, u32) {
        match self {
            Self::Weapon { .. } => (0, 0),
            Self::Ability { ability, .. } => (1, ability.id.get()),
            Self::Foe { .. } => (2, 0),
        }
    }
}

/// The blows of the tick in progress. Never canonical: empty between ticks.
#[derive(Debug, Default)]
pub(crate) struct Exchange {
    accepted: Vec<Landing>,
    /// The players in the evading middle of a roll when the fighters struck.
    rolled: Vec<PlayerId>,
    /// A fighter's blow is landing: whether its target rolled was decided when it was accepted.
    landing: bool,
    /// The tick's attacks are being worked out: who strikes whom is kept in `struck`.
    open: bool,
    struck: Vec<(EntityRef, EntityRef)>,
}

/// Whether an ability resolved round its fighter strikes others at once, and so lands with the
/// tick's blows; anything else helps, moves or summons for the fighter and happens when loosed.
pub(super) const fn strikes_others(effect: AbilityEffect) -> bool {
    match effect {
        AbilityEffect::WeaponStrike { .. }
        | AbilityEffect::Bash { .. }
        | AbilityEffect::Cleave { .. }
        | AbilityEffect::DamageOverTime { .. }
        | AbilityEffect::Snare { .. }
        | AbilityEffect::Bolt { .. }
        | AbilityEffect::Nova { .. }
        | AbilityEffect::Blizzard { .. }
        | AbilityEffect::Blast { .. }
        | AbilityEffect::Stomp { .. }
        | AbilityEffect::Smash { .. }
        | AbilityEffect::Cone { .. }
        | AbilityEffect::Beam { .. }
        | AbilityEffect::Chain { .. }
        | AbilityEffect::Drain { .. }
        | AbilityEffect::Root { .. }
        | AbilityEffect::Splash { .. }
        | AbilityEffect::CorpseBurst { .. }
        | AbilityEffect::Reckoning { .. }
        | AbilityEffect::Hook { .. }
        | AbilityEffect::Status { .. } => true,
        AbilityEffect::HealOverTime { .. }
        | AbilityEffect::Haste { .. }
        | AbilityEffect::Absorb { .. }
        | AbilityEffect::Bandage { .. }
        | AbilityEffect::Charge { .. }
        | AbilityEffect::Smoke { .. }
        | AbilityEffect::Summon { .. }
        | AbilityEffect::SummonTerrain { .. }
        | AbilityEffect::Leap { .. }
        | AbilityEffect::Blink { .. }
        | AbilityEffect::Companion { .. }
        | AbilityEffect::RaiseDead { .. }
        | AbilityEffect::Shapeshift { .. }
        | AbilityEffect::SignalCall => false,
    }
}

impl ZoneSimulation {
    /// Before a tick's fighters strike: nothing is accepted, and who evades is what every one of
    /// them meets.
    pub(super) fn begin_exchange(&mut self) {
        self.exchange.accepted.clear();
        self.exchange.rolled.clear();
        let feel = self.content.movement_feel();
        self.exchange.rolled.extend(
            self.players
                .iter()
                .filter(|(_, player)| player.roll.invulnerable(feel))
                .map(|(&id, _)| id),
        );
    }

    /// Whether what connects from here on, until the next call or [`Self::settle_exchange`], is an
    /// attack of this tick: a shot launched earlier and an aura's bite are none.
    pub(crate) fn open_exchange(&mut self, open: bool) {
        self.exchange.open = open && self.content.fight_rules().is_some();
    }

    /// `source`'s attack touched `target`: `blow` lands with the tick's others.
    pub(super) fn accept_blow(
        &mut self,
        source: EntityRef,
        target: Option<EntityRef>,
        blow: Blow,
        contact: Option<crate::BladeContact>,
    ) {
        self.tick_work.fight_blows_accepted += 1;
        let away = target.map_or([0, 0], |target| self.away_from(source, target));
        self.exchange.accepted.push(Landing {
            source,
            target,
            away,
            blow,
            contact,
        });
    }

    /// The way from `source` to `target`; along `source`'s facing for bodies on one spot.
    fn away_from(&self, source: EntityRef, target: EntityRef) -> [i64; 2] {
        if let (Ok(from), Ok(at)) = (self.unit_position(source), self.unit_position(target)) {
            let away = [i64::from(at[0] - from[0]), i64::from(at[2] - from[2])];
            if away != [0, 0] {
                return away;
            }
        }
        let facing = match source {
            EntityRef::Player(id) => self.players.get(&id).map(|player| player.facing),
            EntityRef::Creature(id) => self.creatures.get(&id).map(|creature| creature.facing),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        };
        let (x, z) = crate::trig::direction(facing.unwrap_or(0));
        [i64::from(x), i64::from(z)]
    }

    /// Whether `player_id` is in the evading middle of a roll for the blow that lands now: as it
    /// was when a fighter's blow was accepted, not after the bodies moved on.
    pub(crate) fn rolls_through(&self, player_id: PlayerId) -> bool {
        if self.exchange.landing {
            return self.exchange.rolled.contains(&player_id);
        }
        self.players
            .get(&player_id)
            .is_some_and(|player| player.roll.invulnerable(self.content.movement_feel()))
    }

    /// A blow of `source` connected with `target`, as the shared damage functions report it.
    pub(crate) fn blow_connected(&mut self, source: EntityRef, target: EntityRef) {
        if self.exchange.open {
            self.exchange.struck.push((source, target));
        }
    }

    /// Every blow accepted this tick lands (the module's three steps).
    pub(crate) fn settle_exchange(&mut self, now: u64) -> Result<(), ZoneError> {
        if self.content.fight_rules().is_none() {
            return Ok(());
        }
        let mut accepted = std::mem::take(&mut self.exchange.accepted);
        // Stable: equal blows keep the order they were accepted in.
        accepted.sort_by_key(|landing| landing.blow.order());
        for landing in &mut accepted {
            self.exchange.landing = matches!(landing.source, EntityRef::Player(_));
            let heard = self.hits_heard(landing.source);
            let landed = self.blow_lands_on(landing, now);
            self.exchange.landing = false;
            self.tell_contact(landing, heard);
            if !landed? {
                // Nothing of it is left to react to.
                landing.target = None;
            }
        }
        self.exchange.open = false;
        self.tell_mutual_impacts();
        for landing in &accepted {
            self.blow_reacts(landing);
        }
        self.lay_down_the_fallen(&accepted);
        accepted.clear();
        self.exchange.accepted = accepted;
        Ok(())
    }

    /// One blow takes its health and gives its credit; whether it landed.
    fn blow_lands_on(&mut self, landing: &Landing, now: u64) -> Result<bool, ZoneError> {
        match (landing.blow, landing.source) {
            (
                Blow::Weapon {
                    mv, token, amount, ..
                },
                EntityRef::Player(player_id),
            ) => {
                let Some(target) = landing
                    .target
                    .filter(|&target| self.attackable_by_player(player_id, target))
                else {
                    return Ok(false);
                };
                let before = (self.fight_health(target), self.training_hits(player_id));
                self.fight_striking(player_id, Some(mv));
                let struck = self.fight_crediting(player_id, Some(token), |zone| {
                    zone.player_damages_unit(player_id, target, amount, false, now)
                });
                self.fight_striking(player_id, None);
                struck?;
                let landed = self.fight_health(target) < before.0
                    || self.training_hits(player_id) > before.1;
                if landed {
                    self.blow_drills(player_id, mv, target);
                }
                Ok(landed)
            }
            (Blow::Ability { ability, token, at }, EntityRef::Player(player_id)) => {
                let target = landing
                    .target
                    .filter(|&target| self.attackable_by_player(player_id, target));
                if landing.target.is_some() && target.is_none() && at.is_none() {
                    return Ok(false);
                }
                self.fight_crediting(player_id, Some(token), |zone| match (target, at) {
                    (None, Some(at)) => zone.player_burst(player_id, ability, at, now),
                    (target, _) => zone.apply_player_effect(player_id, ability, target, now),
                })?;
                // A blow that only leaves a status connects as well.
                if let Some(target) = target
                    && self.just_put(landing.source, target, ability)
                {
                    self.blow_connected(landing.source, target);
                }
                Ok(true)
            }
            (Blow::Foe { amount, .. }, source @ EntityRef::Creature(creature_id)) => {
                match landing.target {
                    Some(EntityRef::Player(player_id)) => {
                        self.creature_damages_player(creature_id, player_id, amount, false)?;
                    }
                    Some(target @ EntityRef::Minion(minion))
                        if self.minions.contains_key(&minion) =>
                    {
                        self.damage_minion(source, minion, amount, false)?;
                        self.blow_connected(source, target);
                    }
                    _ => return Ok(false),
                }
                Ok(true)
            }
            // Only a fighter strikes with a move, and only a foe with a foe's blow.
            _ => Ok(false),
        }
    }

    /// The hits `source` has dealt so far this tick, by the fight's account.
    fn hits_heard(&self, source: EntityRef) -> usize {
        match source {
            EntityRef::Player(id) => self.fight_hits(id).len(),
            _ => 0,
        }
    }

    /// Every client marks a blow that landed where the blade met the body (#1817), and the
    /// striker's hit since its first `before` keeps the place.
    fn tell_contact(&mut self, landing: &Landing, before: usize) {
        let (EntityRef::Player(player_id), Some(target), Some(contact)) =
            (landing.source, landing.target, landing.contact)
        else {
            return;
        };
        let landed = self.fight_hits(player_id)[before..]
            .iter()
            .position(|hit| hit.target == target && hit.amount > 0);
        if let Some(landed) = landed
            && let Some(frame) = self.fight_frames.get_mut(&player_id)
        {
            frame.hits[before + landed].contact = Some(contact);
        }
        // A practice dummy's blow is journaled, never a hit of the fight's account.
        if landed.is_some() || self.is_training_dummy(target) {
            self.notify_units(
                [Some(landing.source), Some(target)],
                contact.event(player_id, target),
            );
        }
    }

    /// The apprentice's drills a landed weapon blow counts for.
    fn blow_drills(&mut self, player_id: PlayerId, mv: MoveRef, target: EntityRef) {
        use crate::apprenticeship::Drill;
        if Drill::BuildRage.target(target) && !matches!(mv, MoveRef::Charged(_)) {
            self.try_drill(player_id, Drill::BuildRage);
        }
        // Contacts can span ticks. The current cut remembers its distinct victims.
        if Drill::Cleave.target(target)
            && let Some(act) = self
                .players
                .get(&player_id)
                .and_then(|player| player.fight.fighter.act)
            && Drill::Cleave
                .foes()
                .iter()
                .filter(|&&id| {
                    act.struck[..usize::from(act.struck_count)]
                        .contains(&super::unit_code(EntityRef::Creature(id)))
                })
                .nth(1)
                .is_some()
        {
            self.try_drill(player_id, Drill::Cleave);
        }
    }

    /// Whether `target` carries the status of `source`'s `ability` as it was put there.
    fn just_put(&self, source: EntityRef, target: EntityRef, ability: &Ability) -> bool {
        let auras = match target {
            EntityRef::Player(id) => self.players.get(&id).map(|player| &player.auras),
            EntityRef::Creature(id) => self.creatures.get(&id).map(|creature| &creature.auras),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        };
        ability.aura().is_some_and(|spec| {
            auras.into_iter().flatten().any(|aura| {
                aura.caster == source
                    && aura.ability == ability.id
                    && aura.remaining == spec.duration
            })
        })
    }

    /// The reaction and throw of a weapon's or a foe's blow that landed, on a body that stands.
    /// An ability brings its own with its effect.
    fn blow_reacts(&mut self, landing: &Landing) {
        let Some(target) = landing.target else { return };
        let mut pushed = None;
        let (reaction, throw_cm, by) = match (landing.blow, landing.source) {
            (
                Blow::Weapon {
                    mv,
                    reaction,
                    throw_cm,
                    ..
                },
                EntityRef::Player(player_id),
            ) => {
                pushed = matches!(mv, MoveRef::Charged(_)).then_some(player_id);
                // A large creature shrugs the blade off: no chain of blows locks it out of its own
                // attacks. A heavy foe shrugs off the light ones (#2115), and the finisher while it
                // is braced (#2145).
                let large = matches!(target, EntityRef::Creature(id)
                    if Self::creature_content(&self.content, id)
                        .is_ok_and(|(_, template)| template.is_large()));
                if large || self.shrugs(target, mv.weight()) {
                    return;
                }
                (reaction, throw_cm, Some(player_id))
            }
            // A foe's blow only throws.
            (
                Blow::Foe {
                    reaction: Reaction::Knockback,
                    throw_cm,
                    ..
                },
                _,
            ) => (Reaction::Knockback, throw_cm, None),
            _ => return,
        };
        if !self.unit_alive_now(target) || self.is_prop(target) {
            return;
        }
        match reaction {
            Reaction::None => {}
            Reaction::Stagger => self.stagger(target, landing.source),
            Reaction::Knockback => {
                let at = self.unit_position(target).ok();
                let thrown = self.knock_back(
                    target,
                    landing.away,
                    i32::try_from(throw_cm).unwrap_or(i32::MAX),
                    by,
                    crate::HitReaction::Knockback,
                );
                // A charged blow that throws a patrol's member off its line (#911).
                if thrown
                    && let Some(player_id) = pushed
                    && let Some(at) = at
                {
                    self.patrol_push(target, player_id, [at[0], at[2]]);
                }
            }
        }
    }

    /// Tells each pair that struck one another this tick, and whoever sees both, once.
    fn tell_mutual_impacts(&mut self) {
        let mut struck = std::mem::take(&mut self.exchange.struck);
        if struck.len() > 1 {
            struck.sort_unstable();
            struck.dedup();
            for &(source, target) in &struck {
                if source < target && struck.binary_search(&(target, source)).is_ok() {
                    self.tell_mutual_impact(source, target);
                }
            }
        }
        struck.clear();
        self.exchange.struck = struck;
    }

    fn tell_mutual_impact(&mut self, source: EntityRef, target: EntityRef) {
        let event = ZoneEvent::MutualImpact { source, target };
        // A minion's blows are its summoner's.
        let told: BTreeSet<PlayerId> = [source, target]
            .into_iter()
            .filter_map(|unit| self.controller(unit))
            .collect();
        for &player_id in &told {
            self.notify(player_id, event);
        }
        self.notify_observers(&[source, target], &told, event);
    }

    /// Death takes a fighter off every threat table and drains a built bar. One that fell to the
    /// first of two blows and landed the second was credited after it: it leaves the tick like
    /// one who fell to the second.
    fn lay_down_the_fallen(&mut self, accepted: &[Landing]) {
        for landing in accepted {
            let EntityRef::Player(id) = landing.source else {
                continue;
            };
            let Some(player) = self
                .players
                .get_mut(&id)
                .filter(|player| !player.is_alive())
            else {
                continue;
            };
            if player
                .class
                .is_some_and(|choice| choice.class.resource().is_built())
            {
                player.resource.value = 0;
            }
            self.creatures.update_where(
                |creature| creature.concerns(landing.source),
                |creature| {
                    crate::creature::forget_departed(
                        &mut creature.threat,
                        &mut creature.cast,
                        landing.source,
                    );
                },
            );
        }
    }
}
