//! Zone-owned hit reactions (#1627, Atlas 5.2.i1627): the flinch, stagger, knockback or shove a
//! struck unit shows, kept by the zone per unit so every viewer draws the same reaction and the
//! hurt volumes follow it ([`ZoneSimulation::hurt_track`]).
//!
//! - **Which.** A damaging blow on a living player or creature flinches it toward the side the
//!   blow came from, a critical one staggers it; a forced move that starts (Atlas 5.2.72) throws
//!   it: a knockback, or a large creature's shove. A harder reaction takes over from a running
//!   one ([`HitReaction::replaces`]). A flinch never shows over the unit's own strike, roll or
//!   attack, as the clients never drew one over them; a stagger never over a roll.
//! - **How long.** Each runs [`HitReaction::ticks`], its clip's length as the clients draw it
//!   on the unit's body plan (the wolf's, rat's, boar's, bear's, spider's and marsh lurker's
//!   their own, #1672), counted from the blow's tick; a thrown beast is held until its own
//!   get-up. Death ends any; a roll, strike, swing, cast or attack the
//!   unit begins ends a flinch or stagger early; a thrown body runs its course.
//! - **Holds** (owner decision, Atlas 5.2.i1627-3). A flinch leaves the unit's actions alone.
//!   A stagger interrupts the cast, channel, swing or strike in progress (a cast as any
//!   interrupt does, without a school lockout) and then locks the unit's actions for
//!   [`sim_combat::reaction::STAGGER_LOCKOUT_TICKS`]; it may still walk. A thrown body loses
//!   its action in progress the same way and can neither act nor move until it is back up
//!   ([`HitReaction::hold_ticks`]). Meanwhile abilities, strikes and swings are refused with
//!   [`crate::ErrorCode::Stunned`] and rolls and jumps are dropped; a held creature neither
//!   attacks, casts nor moves on its own. A knockback's travel is its forced move, through the
//!   movement and physics path like any other.
//!
//! The running reactions are canonical, so replay and recovery place the same bodies and holds.

use crate::{EntityRef, HitReaction, ZoneError, ZoneSimulation};

/// What a reaction holds now (#1627, Atlas 5.2.i1627-3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActionHold {
    /// Ticks the unit's actions stay locked, from this one.
    pub ticks: u16,
    /// The unit's own movement is held too: a thrown body that is not up yet.
    pub movement: bool,
}

/// A reaction running on a unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReactionState {
    pub reaction: HitReaction,
    /// Ticks since the blow: 0 on its tick.
    pub elapsed: u16,
}

/// A unit's reaction as the viewers see it: which, and the ticks since the blow, at most
/// [`REACTION_VIEW_ELAPSED_MAX`]. A drop in `elapsed`, or a new reaction, starts a new one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReactionView {
    pub reaction: HitReaction,
    pub elapsed: u8,
}

/// The most ticks since the blow a projection says; a client that saw the start counts on.
pub const REACTION_VIEW_ELAPSED_MAX: u8 = 31;

impl ZoneSimulation {
    /// Whether `unit` shows hit reactions: a living player or creature, not a prop.
    fn reacts(&self, unit: EntityRef) -> bool {
        matches!(unit, EntityRef::Player(_) | EntityRef::Creature(_))
            && self.unit_alive_now(unit)
            && !self.is_prop(unit)
    }

    /// Whether `unit` is in an action a flinch or stagger never cuts short: a roll, a basic
    /// strike from its press through its recovery, a timed swing or a creature's attack.
    fn acting(&self, unit: EntityRef) -> bool {
        match unit {
            // A fresh fighter (#1904) is in what its own fighter says it is in.
            EntityRef::Player(id) if self.fights_fresh(unit) => {
                self.fight_acting(id).unwrap_or(false)
            }
            EntityRef::Player(id) => {
                matches!(
                    self.action_track(unit),
                    Some((
                        sim_combat::hurt::HurtTrack::Roll | sim_combat::hurt::HurtTrack::Strike(..),
                        _,
                        _
                    ))
                ) || self
                    .players
                    .get(&id)
                    .is_some_and(|player| player.swing.is_some() || player.melee.pending.is_some())
            }
            EntityRef::Creature(id) => self
                .creatures
                .get(&id)
                .is_some_and(|creature| creature.attack.is_some()),
            EntityRef::Npc(_) | EntityRef::Minion(_) => false,
        }
    }

    /// Whether `unit` has begun an action a running flinch or stagger yields to: a roll, a
    /// basic strike winding up, a timed swing, a cast or channel, or a creature's attack. A
    /// strike's recovery after an interrupted strike does not count.
    fn busy(&self, unit: EntityRef) -> bool {
        match unit {
            EntityRef::Player(id) if self.fights_fresh(unit) => {
                self.fight_acting(id).unwrap_or(false)
            }
            EntityRef::Player(id) => self.players.get(&id).is_some_and(|player| {
                player.roll.rolling().is_some()
                    || player.swing.is_some()
                    || player.melee.pending.is_some()
                    || player.cast.is_some()
            }),
            EntityRef::Creature(id) => self
                .creatures
                .get(&id)
                .is_some_and(|creature| creature.attack.is_some() || creature.cast.is_some()),
            EntityRef::Npc(_) | EntityRef::Minion(_) => false,
        }
    }

    /// The body plan whose clips `unit`'s reactions run by (#1672): a beast's own, a Druid's in
    /// wolf form the wolf's, else the humanoid's.
    fn reaction_plan(&self, unit: EntityRef) -> sim_combat::hurt::BodyPlan {
        self.body_plan(unit)
            .map_or(sim_combat::hurt::BodyPlan::Humanoid, |(plan, _, _)| plan)
    }

    /// Whether `unit` is mid-roll, which no stagger shows over.
    fn rolling(&self, unit: EntityRef) -> bool {
        matches!(unit, EntityRef::Player(id)
            if self.players.get(&id).is_some_and(|player| player.roll.rolling().is_some()))
    }

    /// What `unit`'s running reaction holds now (Atlas 5.2.i1627-3), if anything.
    #[must_use]
    pub fn hold(&self, unit: EntityRef) -> Option<ActionHold> {
        let state = self.reaction(unit)?;
        let ticks = state
            .reaction
            .hold_ticks(self.reaction_plan(unit))
            .checked_sub(state.elapsed)?;
        (ticks > 0).then_some(ActionHold {
            ticks,
            movement: state.reaction.holds_movement(),
        })
    }

    /// Whether `unit`'s actions are held now.
    pub(crate) fn held(&self, unit: EntityRef) -> bool {
        self.hold(unit).is_some()
    }

    /// A stagger or a thrown body (#1627) cuts `unit`'s action in progress short: its cast or
    /// channel is interrupted as any interrupt does, its timed swing, its winding strike and a
    /// waiting press are dropped, and a creature's attack is called off.
    fn interrupt_actions(&mut self, unit: EntityRef, by: Option<EntityRef>) {
        self.interrupt_cast(unit, by, None);
        match unit {
            EntityRef::Player(id) => {
                let fresh = self.fights_fresh(unit);
                self.update_player(id, |player| {
                    player.swing = None;
                    player.melee.pending = None;
                    player.swing_queued = false;
                    // A fresh fighter's move, charge and waiting press end with it (#1904).
                    if fresh {
                        player.fight.fighter.on_stunned();
                    }
                });
            }
            EntityRef::Creature(id) => {
                if let Some(creature) = self.creatures.get_mut(&id) {
                    creature.attack = None;
                }
                self.foe_interrupted(id);
            }
            EntityRef::Npc(_) | EntityRef::Minion(_) => {}
        }
    }

    /// The facing of a player or creature.
    fn reaction_facing(&self, unit: EntityRef) -> Option<u16> {
        match unit {
            EntityRef::Player(id) => self.players.get(&id).map(|player| player.facing),
            EntityRef::Creature(id) => self.creatures.get(&id).map(|creature| creature.facing),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        }
    }

    /// `source` dealt `target` a damaging blow (#1627): it flinches toward the blow's side, or
    /// staggers from a `critical` one.
    pub(crate) fn react_to_blow(&mut self, source: EntityRef, target: EntityRef, critical: bool) {
        if !self.reacts(target) {
            return;
        }
        let reaction = if critical {
            if self.rolling(target) {
                return;
            }
            HitReaction::Stagger
        } else {
            if self.acting(target) {
                return;
            }
            HitReaction::flinch(self.blow_from_left(source, target))
        };
        self.start_reaction(target, reaction, Some(source));
    }

    /// Whether the blow `source` dealt `target` came from `target`'s left, its own +X; from
    /// itself, the zone or straight ahead or behind, every other tick alternates.
    fn blow_from_left(&self, source: EntityRef, target: EntityRef) -> bool {
        let across = (source != target)
            .then(|| {
                let from = self.unit_position(source).ok()?;
                let at = self.unit_position(target).ok()?;
                let (x, z) = crate::trig::direction(self.reaction_facing(target)?);
                let d = [i64::from(from[0] - at[0]), i64::from(from[2] - at[2])];
                // The blow's direction along the body's +X: yaw 0 faces +Z with +X its +X.
                Some(d[0] * i64::from(z) - d[1] * i64::from(x))
            })
            .flatten()
            .unwrap_or(0);
        match across {
            0 => self.tick.is_multiple_of(2),
            across => across > 0,
        }
    }

    /// A forced move started on `unit` (Atlas 5.2.72): it is thrown by `reaction`.
    pub(crate) fn throw(&mut self, unit: EntityRef, reaction: HitReaction) {
        if self.reacts(unit) {
            self.start_reaction(unit, reaction, None);
        }
    }

    /// `unit` staggers from a blow by `by` (#1802), unless it rolls or a harder reaction runs.
    pub(crate) fn stagger(&mut self, unit: EntityRef, by: EntityRef) {
        if self.reacts(unit) && !self.rolling(unit) {
            self.start_reaction(unit, HitReaction::Stagger, Some(by));
        }
    }

    /// `unit` reacts with `reaction` to a blow by `by`, unless a harder one runs; a stagger or
    /// thrown body cuts its action in progress short.
    fn start_reaction(&mut self, unit: EntityRef, reaction: HitReaction, by: Option<EntityRef>) {
        if self
            .reactions
            .get(&unit)
            .is_some_and(|running| !reaction.replaces(running.reaction))
        {
            return;
        }
        if reaction.interrupts() {
            self.interrupt_actions(unit, by);
        }
        self.reactions.insert(
            unit,
            ReactionState {
                reaction,
                elapsed: 0,
            },
        );
    }

    /// The reaction step, first in a tick: each running reaction counts its tick and ends once
    /// it has run out, its unit is dead or gone, or (a flinch or stagger) its unit has begun a
    /// roll, strike, swing, cast or attack.
    pub(crate) fn advance_reactions(&mut self) {
        if self.reactions.is_empty() {
            return;
        }
        self.tick_work.reactions_advanced += self.reactions.len();
        let ended: Vec<EntityRef> = self
            .reactions
            .iter()
            .filter(|&(&unit, state)| {
                state.elapsed.saturating_add(1) >= state.reaction.ticks(self.reaction_plan(unit))
                    || !self.reacts(unit)
                    || (!state.reaction.throws() && self.busy(unit))
            })
            .map(|(&unit, _)| unit)
            .collect();
        for unit in ended {
            self.reactions.remove(&unit);
        }
        for state in self.reactions.values_mut() {
            state.elapsed += 1;
        }
    }

    /// The reaction `unit` shows now, if it is alive and reacting.
    #[must_use]
    pub fn reaction(&self, unit: EntityRef) -> Option<ReactionState> {
        self.reactions
            .get(&unit)
            .copied()
            .filter(|_| self.unit_alive_now(unit))
    }

    /// The reaction viewers see on `unit` (#1627).
    pub(crate) fn reaction_view(&self, unit: EntityRef) -> Option<ReactionView> {
        self.reaction(unit).map(|state| ReactionView {
            reaction: state.reaction,
            elapsed: u8::try_from(state.elapsed)
                .unwrap_or(u8::MAX)
                .min(REACTION_VIEW_ELAPSED_MAX),
        })
    }

    /// The canonical running reactions, of living units only, in unit order.
    pub(crate) fn reaction_states(&self) -> Vec<(EntityRef, ReactionState)> {
        self.reactions
            .iter()
            .filter(|&(&unit, _)| self.unit_alive_now(unit))
            .map(|(&unit, &state)| (unit, state))
            .collect()
    }

    /// Restores the running reactions of a snapshot. Each names a player or non-prop creature
    /// once, in ascending order. One on a dead unit, or one a release with longer clips saved
    /// past this release's length, has run out and is dropped.
    pub(crate) fn restore_reactions(
        &mut self,
        states: Vec<(EntityRef, ReactionState)>,
    ) -> Result<(), ZoneError> {
        let mut last = None;
        self.reactions.clear();
        for (unit, state) in states {
            let exists = match unit {
                EntityRef::Player(id) => self.players.contains_key(&id),
                EntityRef::Creature(id) => self.creatures.contains_key(&id),
                EntityRef::Npc(_) | EntityRef::Minion(_) => false,
            };
            if last.is_some_and(|last| last >= unit) || !exists || self.is_prop(unit) {
                return Err(ZoneError::new("snapshot hit reaction is invalid"));
            }
            last = Some(unit);
            // A dead unit shows none.
            if self.unit_alive_now(unit)
                && state.elapsed < state.reaction.ticks(self.reaction_plan(unit))
            {
                self.reactions.insert(unit, state);
            }
        }
        Ok(())
    }
}
