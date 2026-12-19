//! Targeting, auto-attack, damage, death and recovery of units: tick steps
//! 1 (player intents), 6 (combat resolution) and 7 (timers).
//!
//! Well-formed intents that are not allowed right now produce an
//! [`ErrorCode`] event for the player and never fail the tick.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::physics::Vec3i;
use sim_combat::hurt::{HurtWork, PlacedHurt};

use crate::action::authored::Step;
use crate::ai::creature_reach;
use crate::creature::Life;
use crate::creature_store::Activity;
use crate::entity::body_id;
use crate::events::push_event;
use crate::guard::GuardOutcome;
use crate::reach::xz_distance_squared;
use crate::snapshot::{CreatureAi, PlayerIntent};
use crate::unit::{
    COMBAT_LINGER_TICKS, CORPSE_TICKS, REGEN_DELAY_TICKS, REGEN_INTERVAL_TICKS, REGEN_PERCENT,
    RELEASE_HEALTH_PERCENT, SWING_BAND_UNITS, Swing, percent_of, roll_swing_detail,
};
use crate::zone::{Axis, physics_error};
use crate::{
    CreatureId, EntityRef, ErrorCode, INTEREST_RADIUS_UNITS, PLAYER_HALF_EXTENTS_UNITS, PlayerId,
    ZoneError, ZoneEvent, ZoneSimulation,
};

/// Whether a creature's swing step would change nothing (#1086): dead, or out of a fight with
/// no timer running and no attack winding up.
fn swing_quiet(creature: &crate::creature::CreatureState) -> bool {
    !creature.is_alive()
        || (creature.swing_timer == 0
            && creature.combat_timer == 0
            && creature.attack.is_none()
            && !creature.foe.is_running()
            && creature.ai != CreatureAi::Engaged)
}

/// How far past a strike's reach a body's centre may stand and still meet one of its trace's
/// balls: a large creature's half width and a ball's radius.
const TRACE_BROAD_UNITS: i32 = 300;

/// How an item trait stretches a strike's trace (#1315): its reach and arc against the strike
/// its weapon's look reaches without one (#1378), in permille.
pub(crate) fn trace_scale(
    family: crate::WeaponFamily,
    variant: crate::StrikeVariant,
    main_hand: Option<crate::ItemId>,
    profile: crate::StrikeProfile,
) -> sim_combat::trace::TraceScale {
    let base = crate::looked_strike(family, variant, main_hand);
    sim_combat::trace::TraceScale {
        reach_permille: profile.reach_units * 1_000 / base.reach_units.max(1),
        radius_permille: i32::from(profile.half_width) * 1_000 / i32::from(base.half_width.max(1)),
    }
}

/// `facing` turned toward the XZ `offset` by at most `max` yaw units (#1764), or `None` when it
/// already points there, `max` is 0 or the offset is zero.
pub(crate) fn magnetized(facing: u16, [x, z]: [i32; 2], max: u16) -> Option<u16> {
    if max == 0 {
        return None;
    }
    let bearing = sim_foundation::trig::yaw_from_vector(x, z)?;
    #[allow(clippy::cast_possible_wrap)]
    let delta = bearing.wrapping_sub(facing) as i16;
    let max = i16::try_from(max).unwrap_or(i16::MAX);
    #[allow(clippy::cast_sign_loss)]
    let turn = delta.clamp(-max, max) as u16;
    (turn != 0).then(|| facing.wrapping_add(turn))
}

/// The authored trace of a basic strike, reusable for one projected body.
pub(crate) struct BasicTrace {
    trace: sim_combat::trace::StrikeTrace,
    scale: sim_combat::trace::TraceScale,
}

impl BasicTrace {
    pub(crate) fn new(
        family: crate::WeaponFamily,
        variant: crate::StrikeVariant,
        main_hand: Option<crate::ItemId>,
        profile: crate::StrikeProfile,
    ) -> Self {
        let look = crate::WeaponLook::of_item(main_hand);
        let (_, trace) = crate::strike_geometry(family, variant, look);
        Self {
            trace,
            scale: trace_scale(family, variant, main_hand, profile),
        }
    }

    /// The trace with its blade `tolerance` units thicker (#1764): the reach tolerance a zone's
    /// [`crate::CombatRules`] grants a basic strike, so a blade drawn grazing a body strikes it.
    /// Its bounds widen with it.
    #[must_use]
    pub(crate) fn with_tolerance(mut self, tolerance: u16) -> Self {
        let radius = i32::from(self.trace.radius).max(1);
        // radius · permille / 1000 grows by the tolerance (rounded up).
        self.scale.radius_permille += (i32::from(tolerance) * 1_000 + radius - 1) / radius;
        self
    }

    /// The directed strike toward `aim` (#1802): the slash measured from the clip the strike
    /// table names for its cell, at its measured reach and thickness.
    pub(crate) const fn directed(aim: crate::StrikeAim) -> Self {
        Self {
            trace: sim_combat::melee::directed_trace(crate::strike::strike_cell(aim)),
            scale: sim_combat::trace::TraceScale::ONE,
        }
    }

    /// The reference sword's first strike (#1539) for a humanoid creature or a skeleton
    /// `height` units tall: its blow traced like a player's, its reach and thickness scaled to
    /// its stature.
    pub(crate) fn humanoid_blow(height: i32) -> Self {
        let permille = height * 1_000 / (2 * PLAYER_HALF_EXTENTS_UNITS[1]);
        Self {
            trace: sim_combat::melee::strike_trace(
                crate::WeaponFamily::Sword,
                crate::StrikeVariant::First,
            ),
            scale: sim_combat::trace::TraceScale {
                reach_permille: permille,
                radius_permille: permille,
            },
        }
    }

    /// The slash placed from `feet` toward `facing`, aimed at the camera's `aim` (#1319) or,
    /// without one, high or low at `body`.
    pub(crate) fn placed(
        &self,
        feet: Vec3i,
        facing: u16,
        aim: Option<i16>,
        body: &PlacedHurt,
    ) -> sim_combat::trace::PlacedTrace {
        let [low, high] = body.span();
        let pitch = aim.unwrap_or_else(|| {
            sim_combat::trace::aim_pitch(&self.trace, low - feet.y, high - feet.y)
        });
        sim_combat::trace::place(feet, facing, &self.trace, pitch, self.scale)
    }

    /// A bound of the slash's `frames` at every pitch `aim` allows (#1653): a body whose
    /// whole-body bound it misses is one no frame meets. `None` without a frame.
    pub(crate) fn bound(
        &self,
        frames: std::ops::Range<usize>,
        aim: Option<i16>,
    ) -> Option<sim_combat::trace::SlashBound> {
        sim_combat::trace::slash_bound(
            &self.trace,
            frames,
            sim_combat::trace::pitch_range(aim),
            self.scale,
        )
    }

    /// Whether the slash passes within its thickness of one of `body`'s volumes (#1539).
    pub(crate) fn covers(
        &self,
        feet: Vec3i,
        facing: u16,
        aim: Option<i16>,
        body: &PlacedHurt,
        work: &mut HurtWork,
    ) -> bool {
        self.covers_frames(feet, facing, aim, body, 0..usize::MAX, work)
    }

    /// The first accepted contact in these frames, using the same capsule predicate as coverage,
    /// and the blade tip's direction of travel through that frame.
    pub(crate) fn contact(
        &self,
        feet: Vec3i,
        facing: u16,
        aim: Option<i16>,
        body: &PlacedHurt,
        frames: std::ops::Range<usize>,
        work: &mut HurtWork,
    ) -> Option<(sim_combat::hurt::SegmentContact, [i32; 3])> {
        let count = self.trace.segments.len();
        let mut frames = frames.start.min(count)..frames.end.min(count);
        if frames.is_empty() {
            return None;
        }
        let slash = self.placed(feet, facing, aim, body);
        let (index, contact) = frames.find_map(|index| {
            body.segment_contact(slash.segments[index], slash.radius, work)
                .map(|contact| (index, contact))
        })?;
        let tip = |index: usize| slash.segments[index][1];
        let (from, to) = if index > 0 {
            (tip(index - 1), tip(index))
        } else if count > 1 {
            (tip(0), tip(1))
        } else {
            (tip(0), tip(0))
        };
        Some((contact, [0, 1, 2].map(|axis| to[axis] - from[axis])))
    }

    /// Whether the slash's `frames` (#1618: the ones its blade passes this tick,
    /// [`sim_combat::trace::tick_frames`]) pass within its thickness of one of `body`'s volumes.
    pub(crate) fn covers_frames(
        &self,
        feet: Vec3i,
        facing: u16,
        aim: Option<i16>,
        body: &PlacedHurt,
        frames: std::ops::Range<usize>,
        work: &mut HurtWork,
    ) -> bool {
        let count = self.trace.segments.len();
        let frames = frames.start.min(count)..frames.end.min(count);
        if frames.is_empty() {
            return false;
        }
        let slash = self.placed(feet, facing, aim, body);
        slash.segments[frames]
            .iter()
            .any(|&ends| body.touches_segment(ends, slash.radius, work))
    }
}

impl ZoneSimulation {
    /// Step 1: every player's queued intents in `(player id, sequence)` order.
    pub(crate) fn consume_intents(&mut self) -> Result<(), ZoneError> {
        let ids: Vec<_> = self.players.keys().copied().collect();
        for player_id in ids {
            let (intents, dropped) = match self.players.get_mut(&player_id) {
                Some(player) => (
                    std::mem::take(&mut player.intents),
                    std::mem::take(&mut player.intents_dropped),
                ),
                None => continue,
            };
            // Intents the action graph holds or buffers wait in the queue:
            // Warden melee during landing recovery (#155), a Shield Bash
            // before the combo opens (#157).
            let mut waiting = Vec::new();
            let mut trigger_seen = false;
            for queued in intents {
                // The authoritative zone answers the sandbox controls (#1783).
                if !self.practice_only
                    && let PlayerIntent::Training(control) = queued.intent
                    && self.sandbox_control(player_id, control)
                {
                    continue;
                }
                if !self.practice_only {
                    let explicit = match queued.intent {
                        PlayerIntent::UseAbility { target, .. }
                        | PlayerIntent::SelectTarget(target) => target,
                        _ => None,
                    };
                    if matches!(queued.intent, PlayerIntent::Training(_))
                        || explicit.is_some_and(|target| self.is_training_dummy(target))
                    {
                        self.notify(
                            player_id,
                            ZoneEvent::Error {
                                code: ErrorCode::NotAttackable,
                                target: explicit,
                            },
                        );
                        continue;
                    }
                }
                // Both arms round a load (#1077): nothing that needs a hand starts, authored or
                // not.
                if crate::carry::needs_hands(&queued.intent)
                    && self.carrying(player_id)
                    && self.players.get(&player_id).is_some_and(|p| p.is_alive())
                {
                    self.notify(
                        player_id,
                        ZoneEvent::Error {
                            code: ErrorCode::HandsFull,
                            target: None,
                        },
                    );
                    continue;
                }
                // A fighting input under the fresh rules (#1904) is a press for the fighter's
                // coming tick: the action graph and the queue window never see it, and what
                // cannot begin yet waits in the fighter, not here.
                if let PlayerIntent::Fight { input, aim } = queued.intent {
                    self.fight_input(player_id, input, aim);
                    continue;
                }
                // An authored action's trigger waits out its startup (or its
                // charge), then resolves as its active phase begins (#414).
                // A refused or held input never starts one. Its lateness
                // (#415) matters only to edges and a follow-up's window.
                let step = self.authored_step(player_id, &queued, trigger_seen);
                trigger_seen |= step.is_trigger();
                match step {
                    Step::Startup | Step::Buffer => {
                        waiting.push(queued);
                        continue;
                    }
                    Step::Start(slot) | Step::Chain(slot) => {
                        if self.start_authored(player_id, slot, &queued.intent) {
                            self.release_authored(player_id, queued.intent)?;
                        } else {
                            waiting.push(queued);
                        }
                        continue;
                    }
                    Step::Release => {
                        self.release_authored(player_id, queued.intent)?;
                        continue;
                    }
                    Step::Drop => {
                        self.update_player(player_id, |player| player.authored = None);
                        continue;
                    }
                    Step::Cancel => self.update_player(player_id, |player| player.authored = None),
                    Step::Miss => self.miss_follow_up(player_id),
                    Step::Ordinary => {}
                }
                let (waits, refused) =
                    self.players
                        .get(&player_id)
                        .map_or((false, false), |player| {
                            (
                                crate::action::waits(self.action_graph, player, &queued),
                                crate::action::refuses(self.action_graph, player, &queued.intent),
                            )
                        });
                // An experimental graph may refuse an attack in water (#413).
                if refused {
                    self.notify(
                        player_id,
                        ZoneEvent::Error {
                            code: ErrorCode::NotWhileSwimming,
                            target: None,
                        },
                    );
                } else if waits {
                    waiting.push(queued);
                } else if self.queues_ability(player_id, &queued) {
                    // The queue window (#1764): a press close to the end of the global
                    // cooldown or a cast waits and fires the first tick it may; the latest
                    // such press replaces an earlier one.
                    waiting.retain(|earlier| !self.queues_ability(player_id, earlier));
                    waiting.push(queued);
                } else {
                    // Edges read the intent's lateness while it resolves (#415).
                    self.resolving_late = queued.late;
                    let applied = self.apply_intent(player_id, queued.intent, self.tick + 1);
                    self.resolving_late = 0;
                    applied?;
                }
            }
            if !waiting.is_empty() {
                self.update_player(player_id, |player| {
                    waiting.append(&mut player.intents);
                    player.intents = waiting;
                });
            }
            // The dropped intents followed every queued one.
            if dropped {
                self.notify(
                    player_id,
                    ZoneEvent::Error {
                        code: ErrorCode::TooManyIntents,
                        target: None,
                    },
                );
            }
        }
        Ok(())
    }

    /// Whether `queued` is an ordinary ability press the zone's queue window holds (#1764): the
    /// player's class has learned it, no action-graph edge answers it (a follow-up keeps its own
    /// timing), and what refuses it now (the global cooldown, the player's own cast or channel,
    /// the ability's own cooldown) ends within [`crate::CombatRules::queue_window_ticks`]. It
    /// then waits among the pending intents and resolves the first tick nothing refuses it for
    /// those reasons; every other check runs as it fires.
    pub(crate) fn queues_ability(&self, player_id: PlayerId, queued: &crate::QueuedIntent) -> bool {
        let window = self.content.combat_rules().queue_window_ticks;
        let PlayerIntent::UseAbility { ability, .. } = queued.intent else {
            return false;
        };
        if window == 0 {
            return false;
        }
        let Some(player) = self.players.get(&player_id) else {
            return false;
        };
        let Some(choice) = player.class else {
            return false;
        };
        let Some(definition) =
            crate::ability::learned(choice.class, player.level, crate::AbilityId::new(ability))
        else {
            return false;
        };
        if !player.is_alive()
            || crate::action::input_of(&queued.intent).is_some_and(|input| {
                crate::action::follow_up(self.action_graph, player, input, queued.late).is_some()
            })
        {
            return false;
        }
        let cast = player.cast.map_or(0, |cast| {
            crate::ability_by_id(cast.ability).map_or(0, |running| {
                running.cast.ticks().saturating_sub(cast.elapsed)
            })
        });
        let cooldown = player
            .cooldowns
            .iter()
            .filter(|cooldown| cooldown.ability == definition.id)
            .map(|cooldown| cooldown.remaining)
            .max()
            .unwrap_or(0);
        let wait = player.global_cooldown.max(cast).max(cooldown);
        wait > 0 && wait <= window
    }

    /// Applies one intent; `true` when it was refused.
    pub(crate) fn apply_intent(
        &mut self,
        player_id: PlayerId,
        intent: PlayerIntent,
        now: u64,
    ) -> Result<bool, ZoneError> {
        let Some(player) = self.players.get(&player_id) else {
            return Ok(true);
        };
        let alive = player.is_alive();
        let refusal = match intent {
            PlayerIntent::Training(control) => self.training_control(player_id, control, now),
            PlayerIntent::Swing { .. } if !alive => Some((ErrorCode::YouAreDead, None)),
            // A stagger or a fall (#1627) refuses the press outright.
            PlayerIntent::Swing { .. } if self.held(EntityRef::Player(player_id)) => {
                Some((ErrorCode::Stunned, None))
            }
            // The swing turns the player; combat resolution swings once the timer allows.
            PlayerIntent::Swing { facing, aim } => {
                self.update_player(player_id, |player| {
                    player.facing = facing;
                    player.swing_queued = true;
                    player.swing_aim = aim.map(sim_combat::trace::clamp_aim);
                    player.weapon_drawn = true;
                    player.sitting = crate::Sitting::No;
                });
                None
            }
            // Outside the intent queue (a practice range) a fighting input is taken in at once.
            PlayerIntent::Fight { input, aim } => {
                self.fight_input(player_id, input, aim);
                None
            }
            PlayerIntent::SetWeaponDrawn(_) if !alive => Some((ErrorCode::YouAreDead, None)),
            PlayerIntent::SetWeaponDrawn(drawn) => {
                self.update_player(player_id, |player| {
                    player.weapon_drawn = drawn;
                    if !drawn {
                        // Committed swings and casts continue through cosmetic stowing (#802).
                        player.guard.raised = None;
                    }
                });
                None
            }
            PlayerIntent::Notice(code) => Some((code, None)),
            PlayerIntent::ReleaseSpirit if alive => Some((ErrorCode::NotDead, None)),
            PlayerIntent::ReleaseSpirit => {
                self.release_spirit(player_id)?;
                None
            }
            PlayerIntent::ResetCharacter => self.reset_character(player_id)?,
            PlayerIntent::ChooseClass { class, sex } => self.choose_class(player_id, class, sex),
            // The cast turns the living player to the facing it was aimed along (#884) first.
            PlayerIntent::UseAbility {
                ability,
                target,
                facing,
            } => {
                if let Some(facing) = facing.filter(|_| alive) {
                    self.update_player(player_id, |player| player.facing = facing);
                }
                self.use_ability(player_id, ability, target, now)?
            }
            PlayerIntent::DirectedStrike {
                ability,
                facing,
                aim,
            } => self.directed_strike(player_id, ability, facing, aim, now)?,
            PlayerIntent::CancelCast => {
                self.cancel_cast(player_id);
                None
            }
            PlayerIntent::CommandMinions(order) => self.command_minions(player_id, order)?,
            PlayerIntent::Repair(piece) => {
                if alive {
                    if piece.is_some()
                        && self.players.get(&player_id).is_some_and(|p| p.weapon_drawn)
                    {
                        Some((ErrorCode::WeaponDrawn, None))
                    } else {
                        self.start_repair(player_id, piece)?
                    }
                } else {
                    Some((ErrorCode::YouAreDead, None))
                }
            }
            // Held like movement; the dead hold no guard.
            PlayerIntent::Guard(lane) => {
                if alive {
                    self.update_player(player_id, |player| {
                        player.guard.raised = lane;
                        if lane.is_some() {
                            player.weapon_drawn = true;
                        }
                    });
                }
                None
            }
            // Dead players can only release their spirit.
            PlayerIntent::SelectTarget(_)
            | PlayerIntent::MoveItem { .. }
            | PlayerIntent::EquipItem { .. }
            | PlayerIntent::UnequipItem { .. }
            | PlayerIntent::BuyItem { .. }
            | PlayerIntent::SellItem { .. }
            | PlayerIntent::Loot(_)
            | PlayerIntent::AcceptQuest { .. }
            | PlayerIntent::CompleteQuest { .. }
            | PlayerIntent::UseDoor { .. }
            | PlayerIntent::Sit(_)
            | PlayerIntent::RaidAid(_)
            | PlayerIntent::RaidPrepare(_)
            | PlayerIntent::Gather(_)
            | PlayerIntent::Inspect(_)
            | PlayerIntent::QuestAction(_)
            | PlayerIntent::Decide(..)
            | PlayerIntent::Operate(_)
            | PlayerIntent::Lift(_)
            | PlayerIntent::SetDown
            | PlayerIntent::Skin(_)
            | PlayerIntent::ClaimDepthsDrop { .. }
                if !alive =>
            {
                Some((ErrorCode::YouAreDead, None))
            }
            PlayerIntent::UseDoor { .. }
            | PlayerIntent::BuyItem { .. }
            | PlayerIntent::SellItem { .. }
            | PlayerIntent::AcceptQuest { .. }
            | PlayerIntent::CompleteQuest { .. }
            | PlayerIntent::Sit(Some(_))
            | PlayerIntent::RaidAid(_)
            | PlayerIntent::RaidPrepare(_)
            | PlayerIntent::Gather(_)
            | PlayerIntent::Inspect(_)
            | PlayerIntent::QuestAction(_)
            | PlayerIntent::Decide(..)
            | PlayerIntent::Skin(_)
                if self.players.get(&player_id).is_some_and(|p| p.weapon_drawn) =>
            {
                Some((ErrorCode::WeaponDrawn, None))
            }
            // Nothing economically meaningful begins at a cross-zone seam (#145).
            PlayerIntent::Loot(_)
            | PlayerIntent::ClaimDepthsDrop { .. }
            | PlayerIntent::BuyItem { .. }
            | PlayerIntent::SellItem { .. }
            | PlayerIntent::AcceptQuest { .. }
            | PlayerIntent::CompleteQuest { .. }
            | PlayerIntent::AbandonQuest { .. }
            | PlayerIntent::RaidAid(_)
            | PlayerIntent::RaidPrepare(_)
            | PlayerIntent::Gather(_)
            | PlayerIntent::Inspect(_)
            | PlayerIntent::QuestAction(_)
            | PlayerIntent::Decide(..)
            | PlayerIntent::Operate(_)
            | PlayerIntent::Skin(_)
                if self.in_handoff_corridor(player_id) =>
            {
                Some((ErrorCode::HandoffCorridor, None))
            }
            PlayerIntent::MoveItem {
                source,
                destination,
                quantity,
            } => {
                let player = self
                    .players
                    .get_mut(&player_id)
                    .ok_or_else(|| ZoneError::new("inventory owner is absent"))?;
                let mut candidate = player.inventory.clone();
                match candidate.move_stack(usize::from(source), usize::from(destination), quantity)
                {
                    Err(crate::InventoryError::NoCapacity) => {
                        Some((ErrorCode::InventoryFull, None))
                    }
                    Err(_) => Some((ErrorCode::InvalidInventoryMove, None)),
                    Ok(()) => player
                        .commit_bag(candidate, None)
                        .err()
                        .map(|code| (code, None)),
                }
            }
            PlayerIntent::EquipItem { bag_slot } => {
                let class = self
                    .players
                    .get(&player_id)
                    .and_then(|player| player.class)
                    .map(|choice| choice.class);
                self.change_equipment(player_id, |equipment, bag| {
                    equipment.equip(bag, usize::from(bag_slot), class)
                })?
            }
            PlayerIntent::UnequipItem { equipment_slot } => self
                .change_equipment(player_id, |equipment, bag| {
                    equipment.unequip(bag, equipment_slot)
                })?,
            PlayerIntent::Loot(claim) => self.claim_loot(player_id, claim)?,
            PlayerIntent::UseDoor { door, open } => self.use_door(player_id, door, open)?,
            PlayerIntent::Sit(seat) => self.sit(player_id, seat)?,
            PlayerIntent::Chat(message) => {
                self.speak(player_id, message, now)?;
                None
            }
            PlayerIntent::BuyItem {
                npc,
                offer,
                quantity,
            } => self.trade(
                player_id,
                npc,
                crate::vendor::Trade::Buy { offer, quantity },
            )?,
            PlayerIntent::SellItem {
                npc,
                bag_slot,
                quantity,
            } => self.trade(
                player_id,
                npc,
                crate::vendor::Trade::Sell { bag_slot, quantity },
            )?,
            PlayerIntent::AcceptQuest { npc, quest } => {
                self.quest_request(player_id, crate::quest::QuestRequest::Accept { npc, quest })?
            }
            PlayerIntent::CompleteQuest { npc, quest, choice } => self.quest_request(
                player_id,
                crate::quest::QuestRequest::Complete { npc, quest, choice },
            )?,
            PlayerIntent::AbandonQuest { quest } => {
                self.quest_request(player_id, crate::quest::QuestRequest::Abandon { quest })?
            }
            PlayerIntent::UseWaystone(waystone) => {
                let refusal = self.use_waystone(player_id, waystone)?;
                if refusal.is_none() {
                    self.update_player(player_id, |player| player.sitting = crate::Sitting::No);
                }
                refusal
            }
            PlayerIntent::RaidAid(task) => self.aid_raid(player_id, task)?,
            PlayerIntent::RaidPrepare(prep) => self.prepare_raid(player_id, prep)?,
            PlayerIntent::Gather(node) => self.gather(player_id, node)?,
            PlayerIntent::Inspect(spot) => self.inspect(player_id, spot)?,
            PlayerIntent::QuestAction(npc) => self.quest_action(player_id, npc, None)?,
            PlayerIntent::Decide(npc, option) => self.quest_action(player_id, npc, Some(option))?,
            PlayerIntent::Operate(mechanism) => self.operate(player_id, mechanism, now)?,
            PlayerIntent::Lift(source) => self.lift(player_id, source)?,
            PlayerIntent::SetDown => self.set_down(player_id, now)?,
            PlayerIntent::Skin(creature) => self.skin(player_id, creature)?,
            // Eligible characters may answer even dead (Atlas 5.1.35).
            PlayerIntent::RollDepthsDrop { run, drop, choice } => {
                self.answer_roll(player_id, run, drop, choice)?
            }
            PlayerIntent::ClaimDepthsDrop { run, drop } => self.claim_drop(player_id, run, drop)?,
            PlayerIntent::SelectTarget(None) => {
                self.update_player(player_id, |player| player.target = None);
                None
            }
            PlayerIntent::SelectTarget(Some(target)) => {
                if self.visible_to(player_id, target)? {
                    self.update_player(player_id, |player| player.target = Some(target));
                    None
                } else {
                    Some((ErrorCode::InvalidTarget, Some(target)))
                }
            }
        };
        let refused = refusal.is_some();
        if let Some((code, target)) = refusal {
            self.notify(player_id, ZoneEvent::Error { code, target });
        }
        Ok(refused)
    }

    /// Whether the creature ignores the player's attack: it is evading, or the
    /// player stands in a handoff corridor, where no kill begins (#145).
    pub(crate) fn creature_evades(&self, player_id: PlayerId, creature_id: CreatureId) -> bool {
        self.creatures
            .get(&creature_id)
            .is_some_and(|creature| matches!(creature.ai, CreatureAi::Evading { .. }))
            || self.in_handoff_corridor(player_id)
    }

    pub(crate) fn update_player(
        &mut self,
        player_id: PlayerId,
        update: impl FnOnce(&mut crate::zone::PlayerState),
    ) {
        if let Some(player) = self.players.get_mut(&player_id) {
            update(player);
        }
    }

    pub(crate) fn notify(&mut self, player_id: PlayerId, event: ZoneEvent) {
        self.training_event(player_id, event);
        if let Some(player) = self.players.get_mut(&player_id) {
            push_event(&mut player.events, event);
        }
    }

    /// Observation-only delivery. Every named identity must pass the existing
    /// interest policy; participants keep their original feedback and priorities.
    pub(crate) fn notify_observers(
        &mut self,
        refs: &[EntityRef],
        excluded: &BTreeSet<PlayerId>,
        event: ZoneEvent,
    ) {
        let Some([x, _, z]) = refs
            .first()
            .and_then(|entity| self.unit_position(*entity).ok())
        else {
            return;
        };
        let (candidates, _) = self.interest.candidates(x, z);
        let recipients: Vec<_> = candidates
            .into_iter()
            .filter_map(|entity| match entity {
                EntityRef::Player(id)
                    if !excluded.contains(&id)
                        && refs
                            .iter()
                            .all(|entity| self.visible_to(id, *entity).unwrap_or(false)) =>
                {
                    Some(id)
                }
                _ => None,
            })
            .collect();
        for id in recipients {
            self.notify(id, event);
        }
    }

    fn observe_damage(&mut self, source: EntityRef, target: EntityRef, dealt: u32, critical: bool) {
        if dealt == 0 {
            return;
        }
        self.tick_work.damage_applications += 1;
        // The struck body flinches or staggers (#1627).
        self.react_to_blow(source, target, critical);
        let participants = [source, target]
            .into_iter()
            .filter_map(|entity| match entity {
                EntityRef::Player(id) => Some(id),
                _ => None,
            })
            .collect();
        self.notify_observers(
            &[source, target],
            &participants,
            ZoneEvent::DamageObserved {
                source,
                target,
                amount: u16::try_from(dealt).unwrap_or(u16::MAX),
                critical,
            },
        );
    }

    /// Whether `target` exists and is within the viewer's interest radius:
    /// a player, a living creature or corpse, or an NPC.
    pub(crate) fn visible_to(
        &self,
        viewer: PlayerId,
        target: EntityRef,
    ) -> Result<bool, ZoneError> {
        let center = self.player_position(viewer)?;
        let position = match target {
            EntityRef::Player(player_id) => {
                if !self.players.contains_key(&player_id) {
                    return Ok(false);
                }
                let position = self.player_position(player_id)?;
                [position.x, position.y, position.z]
            }
            EntityRef::Creature(creature_id) => match self.creatures.get(&creature_id) {
                Some(creature) => match self.creature_position(creature_id, creature)? {
                    Some(position) => position,
                    None => return Ok(false),
                },
                None => return Ok(false),
            },
            EntityRef::Npc(npc_id) => match self.npc_feet(npc_id) {
                Some(feet) => [feet[0], 0, feet[1]],
                None => return Ok(false),
            },
            EntityRef::Minion(minion_id) => {
                if !self.minions.contains_key(&minion_id) {
                    return Ok(false);
                }
                self.unit_position(target)?
            }
        };
        Ok(crate::reach::within_xz(
            [center.x, center.z],
            [position[0], position[2]],
            INTEREST_RADIUS_UNITS,
        ))
    }

    /// Where a released spirit stands: the graveyard, or the first spot on rings around it
    /// clear of every other living player, so spirits released together never stand inside
    /// each other (#534).
    fn release_spot(&self, player_id: PlayerId) -> Result<[i32; 2], ZoneError> {
        let graveyard = self
            .depths_release_point()
            .unwrap_or(self.content.graveyard());
        let spacing = 2 * PLAYER_HALF_EXTENTS_UNITS[0] + 2;
        let mut others = Vec::new();
        for (&other, player) in &self.players {
            if other != player_id && player.is_alive() {
                let position = self.player_position(other)?;
                others.push([position.x, position.z]);
            }
        }
        let clear = |[x, z]: [i32; 2]| {
            others.iter().all(|other| {
                xz_distance_squared([x, z], *other) >= i64::from(spacing) * i64::from(spacing)
            })
        };
        let rings = (1..=8).flat_map(|ring: i32| {
            let (straight, diagonal) = (ring * spacing, ring * spacing * 7 / 10);
            [
                [straight, 0],
                [-straight, 0],
                [0, straight],
                [0, -straight],
                [diagonal, diagonal],
                [diagonal, -diagonal],
                [-diagonal, diagonal],
                [-diagonal, -diagonal],
            ]
        });
        Ok(std::iter::once([0, 0])
            .chain(rings)
            .map(|[dx, dz]| [graveyard[0] + dx, graveyard[1] + dz])
            .find(|&spot| clear(spot))
            .unwrap_or(graveyard))
    }

    /// A dead player returns to the graveyard with half health, out of combat.
    pub(crate) fn release_spirit(&mut self, player_id: PlayerId) -> Result<(), ZoneError> {
        self.respawn(player_id)?;
        self.update_player(player_id, |player| {
            player.health = percent_of(player.max_health(), RELEASE_HEALTH_PERCENT);
        });
        Ok(())
    }

    /// The respawn of a released spirit and of Reset Character (#1525): the player's body
    /// stands still at its release spot, out of combat, with no swing, strike or forced move
    /// carried over. Health is the caller's.
    pub(crate) fn respawn(&mut self, player_id: PlayerId) -> Result<(), ZoneError> {
        let [x, z] = self.release_spot(player_id)?;
        let body = body_id(EntityRef::Player(player_id));
        let position = Vec3i::new(x, self.stand_y(x, z, PLAYER_HALF_EXTENTS_UNITS), z);
        self.world
            .set_position(body, position)
            .map_err(physics_error)?;
        self.world
            .set_velocity(body, Vec3i::ZERO)
            .map_err(physics_error)?;
        self.update_player(player_id, |player| {
            player.swing_queued = false;
            player.swing_timer = 0;
            player.melee = crate::MeleeState::default();
            player.combat_timer = 0;
            player.calm_ticks = 0;
        });
        // A knockback or charge from before death does not follow the spirit.
        self.forced.remove(&EntityRef::Player(player_id));
        self.place_in_interest(EntityRef::Player(player_id), position.x, position.z);
        Ok(())
    }

    /// Step 6: swings in `EntityRef` order, players first.
    pub(crate) fn resolve_combat(&mut self, now: u64) -> Result<(), ZoneError> {
        if self.content.fight_rules().is_some() {
            // The fighter has already resolved its contacts. Only combat expiry is shared.
            for player in self.players.values_mut() {
                player.combat_timer = player.combat_timer.saturating_sub(1);
            }
        } else {
            let players: Vec<_> = self.players.keys().copied().collect();
            for player_id in players {
                self.player_swing(player_id, now)?;
            }
        }
        // Only creatures whose swing bit is set (#1086): a quiet one would change nothing.
        let mut after = None;
        while let Some(creature_id) = self.creatures.next_active(Activity::Swing, after) {
            after = Some(creature_id);
            self.tick_work.creatures_visited += 1;
            self.creature_swing(creature_id)?;
            if self.creatures.get(&creature_id).is_none_or(swing_quiet) {
                self.creatures.settle(Activity::Swing, creature_id);
            }
        }
        self.minion_swings(now)
    }

    fn player_swing(&mut self, player_id: PlayerId, now: u64) -> Result<(), ZoneError> {
        let Some(player) = self.players.get_mut(&player_id) else {
            return Ok(());
        };
        // Timers run for the dead too: combat ends 5 s after the killing blow.
        player.swing_timer = player.swing_timer.saturating_sub(1);
        player.combat_timer = player.combat_timer.saturating_sub(1);
        player.guard.broken = player.guard.broken.saturating_sub(1);
        // A strike winding up (#885) lands first; no other begins meanwhile.
        if self.advance_strike(player_id, now)? {
            return Ok(());
        }
        let Some(player) = self.players.get(&player_id) else {
            return Ok(());
        };
        // The action graph decides whether the pressed swing begins now (#1221).
        if !crate::action::basic_melee_ready(self.action_graph, player)
            || self.held(EntityRef::Player(player_id))
        {
            return Ok(());
        }
        self.begin_strike(player_id)
    }

    /// Every attackable living unit a strike toward `facing` covers (#517, #885), in
    /// `EntityRef` order: within `reach` (XZ centre distance), inside `half_width` either side
    /// of the facing and overlapping `band` in height; another player only in line of sight,
    /// as melee always required. A unit centred on the striker is always covered.
    pub(crate) fn swing_coverage(
        &self,
        player_id: PlayerId,
        facing: u16,
        reach: i32,
        half_width: u16,
        band: [i32; 2],
    ) -> Result<Vec<EntityRef>, ZoneError> {
        self.coverage(player_id, facing, reach, half_width, Some(band), false)
    }

    /// Every attackable living unit a basic strike's weapon trace meets this tick (#1315,
    /// #1618), in `EntityRef` order, but those in `struck`: one of `sim-combat`'s trace segments
    /// of `family`'s `variant` among `frames`, turned to `facing`, aimed at the camera's `aim`
    /// (#1319) or, without one, high or low at that unit and stretched as `profile` (an item
    /// trait) stretches the strike's reach and arc, overlaps its body where it stands now;
    /// another player only in line of sight, as melee always required.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn trace_coverage(
        &self,
        player_id: PlayerId,
        facing: u16,
        (family, variant): (crate::WeaponFamily, crate::StrikeVariant),
        aim: Option<i16>,
        profile: crate::StrikeProfile,
        frames: std::ops::Range<usize>,
        struck: &[Option<EntityRef>],
    ) -> Result<Vec<crate::cleave::StrikeVictim>, ZoneError> {
        if frames.is_empty() {
            return Ok(Vec::new());
        }
        // The slash of the weapon drawn (#1378): its look's own, else its family's, with the
        // zone's reach tolerance (#1764).
        let main_hand = self.main_hand(player_id);
        let rules = self.content.combat_rules();
        let trace = BasicTrace::new(family, variant, main_hand, profile)
            .with_tolerance(rules.reach_tolerance_units);
        let [x, y, z] = self.player_feet(player_id)?;
        let feet = Vec3i::new(x, y, z);
        let mut covered = Vec::new();
        let mut work = HurtWork::default();
        // The aim magnetism (#1764): a blade missing a body traces again turned toward it.
        let magnet = |[ax, az]: [i32; 2]| magnetized(facing, [ax - x, az - z], rules.magnetism_yaw);
        // Bodies the frames cannot reach at any aim are never placed (#1653).
        let reach = trace.bound(frames.clone(), aim);
        let may_reach = |bound: &sim_combat::hurt::HurtBound| {
            reach.is_some_and(|reach| {
                reach.may_touch(feet, facing, bound)
                    || magnet(bound.axis).is_some_and(|turned| reach.may_touch(feet, turned, bound))
            })
        };
        let profile = crate::StrikeProfile {
            reach_units: profile.reach_units + i32::from(rules.reach_tolerance_units),
            ..profile
        };
        for (entity, body) in self.trace_candidates(player_id, feet, profile, struck, may_reach)? {
            // The camera's aim (#1319) holds for every body; without one, each is aimed at.
            let mut accepted = trace
                .contact(feet, facing, aim, &body, frames.clone(), &mut work)
                .map(|contact| (facing, contact));
            if accepted.is_none() && rules.magnetism_yaw > 0 {
                let [cx, _, cz] = self.unit_position(entity)?;
                accepted = magnet([cx, cz]).and_then(|turned| {
                    self.count_strike_retrace();
                    trace
                        .contact(feet, turned, aim, &body, frames.clone(), &mut work)
                        .map(|contact| (turned, contact))
                });
            }
            let Some((accepted_facing, contact)) = accepted else {
                continue;
            };
            if matches!(entity, EntityRef::Player(_))
                && !self.line_of_sight(EntityRef::Player(player_id), entity)?
            {
                continue;
            }
            let centre = self
                .world
                .body(body_id(entity))
                .ok_or_else(|| ZoneError::new("unit physics body is missing"))?
                .position();
            covered.push(crate::cleave::StrikeVictim::blade(
                player_id,
                entity,
                centre,
                accepted_facing,
                contact,
            ));
        }
        self.count_hurt(work);
        covered.sort_unstable_by_key(|hit| hit.target);
        Ok(covered)
    }

    /// How the zone's melee forgiveness (#1764) let a basic strike's blade meet `entity` this
    /// tick, for the decision log (#1785): `None` without forgiveness, or when the exact blade
    /// (no reach tolerance, along the striker's own `facing`) meets it as well.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn strike_forgiveness(
        &self,
        player_id: PlayerId,
        facing: u16,
        (family, variant): (crate::WeaponFamily, crate::StrikeVariant),
        aim: Option<i16>,
        profile: crate::StrikeProfile,
        frames: std::ops::Range<usize>,
        entity: EntityRef,
    ) -> Option<crate::explain::Step> {
        let rules = self.content.combat_rules();
        if rules == crate::CombatRules::NONE {
            return None;
        }
        let exact = BasicTrace::new(family, variant, self.main_hand(player_id), profile);
        let [x, y, z] = self.player_feet(player_id).ok()?;
        let feet = Vec3i::new(x, y, z);
        let body = self.hurt_for(entity, |_| true)??;
        let mut work = HurtWork::default();
        if exact.covers_frames(feet, facing, aim, &body, frames.clone(), &mut work) {
            return None;
        }
        let forgiving = exact.with_tolerance(rules.reach_tolerance_units);
        let turned = if forgiving.covers_frames(feet, facing, aim, &body, frames, &mut work) {
            None
        } else {
            let [cx, _, cz] = self.unit_position(entity).ok()?;
            magnetized(facing, [cx - x, cz - z], rules.magnetism_yaw)
        };
        Some(crate::explain::Step::Forgiven {
            tolerance: rules.reach_tolerance_units,
            facing,
            turned,
        })
    }

    /// Every unit the player may attack near enough for a strike of `profile` to trace, with
    /// its hurt volumes (#1539), in `EntityRef` order, but those it already `struck` (#1618)
    /// and those whose whole-body bound the slash cannot reach (`may_reach`, #1653).
    pub(crate) fn trace_candidates(
        &self,
        player_id: PlayerId,
        feet: Vec3i,
        profile: crate::StrikeProfile,
        struck: &[Option<EntityRef>],
        may_reach: impl Fn(&sim_combat::hurt::HurtBound) -> bool,
    ) -> Result<Vec<(EntityRef, PlacedHurt)>, ZoneError> {
        let mut candidates = Vec::new();
        let mut near = self
            .interest
            .near(feet.x, feet.z, profile.reach_units + TRACE_BROAD_UNITS);
        near.sort_unstable();
        for entity in near {
            if struck.contains(&Some(entity))
                || !self.attackable_by_player(player_id, entity)
                || !self.hurt_near(entity, [feet.x, feet.z], profile.reach_units)
            {
                continue;
            }
            let Some(body) = self
                .hurt_for(entity, &may_reach)
                .ok_or_else(|| ZoneError::new("unit physics body is missing"))?
            else {
                continue;
            };
            candidates.push((entity, body));
        }
        Ok(candidates)
    }

    /// Every unit the player may attack within `reach` (XZ centre distance)
    /// and `half_width` either side of `facing`, in `EntityRef` order. A
    /// `melee` attack covers only bodies overlapping [`SWING_BAND_UNITS`] and
    /// needs line of sight to another player; any other needs it to every unit,
    /// unless lobbed `over_cover` (a throw, #884).
    /// The geometry is `sim-combat`'s shared [`swing`] test (#754).
    pub(crate) fn facing_coverage(
        &self,
        player_id: PlayerId,
        facing: u16,
        reach: i32,
        half_width: u16,
        melee: bool,
        over_cover: bool,
    ) -> Result<Vec<EntityRef>, ZoneError> {
        let band = melee.then_some(SWING_BAND_UNITS);
        self.coverage(player_id, facing, reach, half_width, band, over_cover)
    }

    /// [`Self::facing_coverage`] with a melee attack's height `band`, `None` for any other.
    fn coverage(
        &self,
        player_id: PlayerId,
        facing: u16,
        reach: i32,
        half_width: u16,
        band: Option<[i32; 2]>,
        over_cover: bool,
    ) -> Result<Vec<EntityRef>, ZoneError> {
        let origin = self.player_position(player_id)?;
        let feet = Vec3i::new(
            origin.x,
            origin.y - crate::PLAYER_HALF_EXTENTS_UNITS[1],
            origin.z,
        );
        let mut covered = Vec::new();
        let mut work = HurtWork::default();
        let near = self.interest.near(
            origin.x,
            origin.z,
            reach + crate::hurt_volume::HURT_BROAD_UNITS,
        );
        for entity in near {
            if !self.attackable_by_player(player_id, entity)
                || !self.hurt_near(entity, [origin.x, origin.z], reach)
            {
                continue;
            }
            // A melee swing covers a volume overlapping its band above the feet (#1539); any
            // other facing attack a volume in its sector at any height.
            let from = if band.is_some() { feet } else { origin };
            let Some(body) = self
                .hurt_for(entity, |bound| {
                    bound.may_be_in_swing([from.x, from.y, from.z], facing, reach, half_width, band)
                })
                .ok_or_else(|| ZoneError::new("unit physics body is missing"))?
            else {
                continue;
            };
            if !body.in_swing(
                [from.x, from.y, from.z],
                facing,
                reach,
                half_width,
                band,
                &mut work,
            ) {
                continue;
            }
            if !over_cover
                && (band.is_none() || matches!(entity, EntityRef::Player(_)))
                && !self.line_of_sight(EntityRef::Player(player_id), entity)?
            {
                continue;
            }
            covered.push(entity);
        }
        self.count_hurt(work);
        covered.sort_unstable();
        Ok(covered)
    }

    /// Resolves a player strike through the shared hit table, scaled by the Warden's `stance`
    /// when it began (#155, #885). Creatures retain evasion/tap/threat; arena opponents use
    /// player shields and damage.
    pub(crate) fn attack_unit(
        &mut self,
        player_id: PlayerId,
        target: EntityRef,
        damage: [u16; 2],
        stance: Option<crate::MeleeStance>,
        now: u64,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Player(player_id);
        if !self.attackable_by_player(player_id, target) {
            return Ok(());
        }
        if let EntityRef::Creature(creature_id) = target
            && self.creature_evades(player_id, creature_id)
        {
            self.explain_evading(source, target, "it evades home, or a handoff corridor");
            self.notify(player_id, ZoneEvent::Evade { source, target });
            return Ok(());
        }
        self.notify_observers(
            &[source, target],
            &BTreeSet::new(),
            ZoneEvent::AttackPerformed {
                source,
                target: Some(target),
            },
        );
        let roll = roll_swing_detail(self.stream(target), damage);
        let swing = match roll.swing {
            Swing::Hit { amount, critical } => Swing::Hit {
                amount: u16::try_from(stance.map_or(u32::from(amount), |stance| {
                    crate::stance::scale(u32::from(amount), stance.damage_percent())
                }))
                .unwrap_or(u16::MAX),
                critical,
            },
            Swing::Miss => Swing::Miss,
        };
        let factors = stance.map(|stance| crate::explain::Factor {
            name: "stance",
            percent: stance.damage_percent(),
        });
        self.explain_hit_table(
            source,
            target,
            damage,
            roll,
            factors.into_iter().collect(),
            swing,
        );
        match swing {
            Swing::Miss => {
                let EntityRef::Creature(creature_id) = target else {
                    if let EntityRef::Player(victim) = target {
                        self.update_player(victim, |player| {
                            player.combat_timer = COMBAT_LINGER_TICKS
                        });
                    }
                    self.notify_units(
                        [Some(source), Some(target)],
                        ZoneEvent::Miss { source, target },
                    );
                    return Ok(());
                };
                let prop = self.is_prop(target);
                let Some(creature) = self.creatures.get_mut(&creature_id) else {
                    return Ok(());
                };
                creature.combat_timer = COMBAT_LINGER_TICKS;
                if !prop {
                    creature.add_threat(source, 0);
                }
                self.notify(player_id, ZoneEvent::Miss { source, target });
                self.engage(creature_id, source, true)
            }
            Swing::Hit { amount, critical } => {
                self.update_player(player_id, |player| {
                    if let Some(choice) = player.class
                        && choice.class.resource() == crate::ResourceKind::Rage
                    {
                        player.resource.gain(
                            crate::ResourceKind::Rage,
                            player.level,
                            crate::class::RAGE_PER_HIT_DEALT,
                        );
                    }
                });
                let before = (target
                    == EntityRef::Creature(crate::apprenticeship::SPARRING_PARTNER))
                .then(|| self.struck_health(target));
                self.player_melee_hits(player_id, target, u32::from(amount), critical, now)?;
                if before.is_some_and(|before| self.struck_health(target) < before) {
                    self.try_drill(player_id, crate::apprenticeship::Drill::BuildRage);
                }
                Ok(())
            }
        }
    }

    /// A Cleric's faith for dealing `amount` damage or restoring `amount` health (#303): half
    /// of it, at least 1 and at most [`crate::class::FAITH_PER_EVENT_MAX`]; nothing for 0, and
    /// nothing under the fresh rules (#1904), where the bar fills from hits dealt alone.
    pub(crate) fn gain_faith(&mut self, player_id: PlayerId, amount: u32) {
        if amount == 0 || self.content.fight_rules().is_some() {
            return;
        }
        let faith = u16::try_from(amount / 2)
            .unwrap_or(u16::MAX)
            .clamp(1, crate::class::FAITH_PER_EVENT_MAX);
        self.update_player(player_id, |player| {
            if let Some(choice) = player.class
                && choice.class.resource() == crate::ResourceKind::Faith
                && player.is_alive()
            {
                player
                    .resource
                    .gain(crate::ResourceKind::Faith, player.level, faith);
            }
        });
    }

    /// Damage from a player to a living creature, by a swing, an ability or
    /// an aura: evading creatures ignore it; otherwise it lands, the first
    /// damaging player taps the creature, threat rises by the damage, a
    /// breakable root breaks, and the creature dies or engages the player.
    pub(crate) fn player_damages_creature(
        &mut self,
        player_id: PlayerId,
        creature_id: CreatureId,
        amount: u32,
        critical: bool,
        now: u64,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Player(player_id);
        self.unit_damages_creature(player_id, source, creature_id, amount, critical, now)
    }

    /// One creature blow's roll: the shared hit table, or under the fresh rules (#1896, Atlas
    /// 5.2.i1896-12) its damage alone, since a blow that connects always lands. Draws from
    /// `stream`'s random stream.
    pub(crate) fn roll_blow(
        &mut self,
        stream: EntityRef,
        damage: [u16; 2],
    ) -> sim_combat::unit::SwingRoll {
        if self.content.fight_rules().is_some() {
            sim_combat::unit::roll_landed_detail(self.stream(stream), damage)
        } else {
            roll_swing_detail(self.stream(stream), damage)
        }
    }

    /// The damage of a blow that always lands (the fresh rules, Atlas 5.2.i1896-12): within
    /// `damage`, with no miss and no critical. The one place a fresh fighter's weapon blow gets
    /// its number; draws from `stream`'s random stream as [`Self::roll_blow`] does.
    pub(crate) fn landed_damage(&mut self, stream: EntityRef, damage: [u16; 2]) -> u32 {
        sim_combat::unit::roll_landed_detail(self.stream(stream), damage).base
    }

    /// [`Self::player_damages_creature`] dealt by `source`, the player itself or one of its
    /// minions (#295): the creature's threat goes to `source`, the tap and the credit to
    /// `player_id`.
    pub(crate) fn unit_damages_creature(
        &mut self,
        player_id: PlayerId,
        source: EntityRef,
        creature_id: CreatureId,
        amount: u32,
        critical: bool,
        now: u64,
    ) -> Result<(), ZoneError> {
        let target = EntityRef::Creature(creature_id);
        let Some(creature) = self.creatures.get(&creature_id) else {
            return Ok(());
        };
        // A boulder cannot be broken (#299).
        if !creature.is_alive()
            || self.is_boulder(creature_id)
            || self.combat_blocked(source, target)
        {
            return Ok(());
        }
        if self.creature_evades(player_id, creature_id) {
            self.explain_evading(source, target, "it evades home, or a handoff corridor");
            self.notify(player_id, ZoneEvent::Evade { source, target });
            return Ok(());
        }
        // A ward (#1019) turns the blow aside until its weak point is exposed; the guardian still
        // turns on whoever struck it.
        if self.warded(creature_id) {
            self.explain_evading(source, target, "a ward turns the blow aside");
            self.notify(
                player_id,
                ZoneEvent::Error {
                    code: ErrorCode::Warded,
                    target: Some(target),
                },
            );
            return self.engage(creature_id, source, true);
        }
        // Exposed (#1771) takes more from everyone.
        let incoming = amount;
        let amount = self.exposed(target, amount);
        if self.is_training_dummy(target) {
            // Damage still goes through the attack's hit, guard and absorption rules. A
            // dummy reports the result without losing health, entering combat or paying out.
            if self.practising(player_id) && self.in_training_yard(player_id) {
                let dealt = self.absorb(target, source, amount);
                self.gain_faith(player_id, dealt);
                self.notify(
                    player_id,
                    ZoneEvent::DamageDealt {
                        source,
                        target,
                        amount: u16::try_from(dealt).unwrap_or(u16::MAX),
                        critical,
                    },
                );
                self.observe_damage(source, target, dealt, critical);
            }
            return Ok(());
        }
        // A resting boss locks its attempt's profile before the first damage resolves (#276).
        if creature.ai != CreatureAi::Engaged && self.is_boss(creature_id)? {
            self.engage(creature_id, source, true)?;
        }
        // A beast standing winded after its missed charge or heavy attack (#1770) is the opening:
        // it takes the punish window's extra damage.
        let amount = if self
            .creatures
            .get(&creature_id)
            .is_some_and(|creature| creature.winded > 0)
        {
            crate::content::greyhaven_vale::combat_tuning::winded().punish(amount)
        } else {
            amount
        };
        let before_absorb = amount;
        let amount = self.absorb(target, source, amount);
        self.update_player(player_id, |player| {
            player.combat_timer = COMBAT_LINGER_TICKS;
        });
        // Props (#288) keep no threat or tap: they never fight back and drop nothing.
        let prop = self.is_prop(target);
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return Ok(());
        };
        creature.combat_timer = COMBAT_LINGER_TICKS;
        let dealt = amount.min(creature.health);
        creature.health -= dealt;
        if !prop {
            creature.add_threat(source, dealt);
            if creature.tapped_by.is_none() {
                creature.tapped_by = Some(player_id);
                creature.claimed_at = Some(now);
            }
        }
        // Damage is meaningful contribution to a boss attempt (#276, 5.1.74).
        if dealt > 0
            && let Some(encounter) = creature.encounter.as_mut()
        {
            encounter.contribute(player_id);
        }
        let dead = creature.health == 0;
        // A foe (#1916) flinches.
        if dealt > 0 && !dead {
            self.foe_hurt(creature_id);
        }
        // Under the fresh rules (#1904) a fighter hears of each unit a use of its move hurts.
        if dealt > 0 && source == EntityRef::Player(player_id) {
            self.fight_landed(player_id, target, dealt);
            // A companion follows the last real creature hit, never a prop or a pet's hit.
            // Follow already defends the summoner when the ordered enemy dies or escapes.
            if !prop && !self.minions.is_empty() && self.content.fight_rules().is_some() {
                let order = if dead {
                    crate::MinionOrder::Follow
                } else {
                    crate::MinionOrder::Attack(target)
                };
                self.command_minions(player_id, order)?;
            }
        }
        // Damage gives the thrower away: the creature sees through their smoke (#949).
        if !prop && !self.smoke.is_empty() && source == EntityRef::Player(player_id) {
            self.release_from_smoke(player_id, creature_id);
        }
        if creature_id == crate::apprenticeship::SPARRING_PARTNER
            && dealt > 0
            && self.resolving_ability == Some((source, crate::ability::ids::HEROIC_STRIKE))
            && source == EntityRef::Player(player_id)
        {
            self.try_drill(player_id, crate::apprenticeship::Drill::HeroicStrike);
        }
        self.explain_damage(
            source,
            target,
            incoming,
            before_absorb.saturating_sub(amount),
            0,
            dealt,
            "hit",
        );
        self.gain_faith(player_id, dealt);
        self.notify(
            player_id,
            ZoneEvent::DamageDealt {
                source,
                target,
                amount: u16::try_from(dealt).unwrap_or(u16::MAX),
                critical,
            },
        );
        self.observe_damage(source, target, dealt, critical);
        if dead {
            return self.creature_dies(creature_id, Some(source), now);
        }
        self.break_roots(target);
        // Being attacked engages an idle creature (and its family); an
        // engaged one already has the attacker on its threat table.
        self.engage(creature_id, source, true)
    }

    /// Damage from a creature to a living player, by a swing or an ability:
    /// shields absorb first, a Warden gains rage for the hit, a breakable
    /// root breaks, and the player may die.
    pub(crate) fn creature_damages_player(
        &mut self,
        creature_id: CreatureId,
        player_id: PlayerId,
        amount: u32,
        critical: bool,
    ) -> Result<(), ZoneError> {
        self.damage_player(
            EntityRef::Creature(creature_id),
            player_id,
            amount,
            critical,
        )
    }

    /// Applies direct environmental health loss on behalf of the authoritative host.
    ///
    /// A mode owns hazard eligibility and scheduling (and must replay those calls).
    /// This is not a player command. Damage bypasses armor, guard and absorption;
    /// it grants no attack credit, rage or rewards. Projections expose the updated
    /// health, and lethal damage uses normal death cleanup with an unknown killer.
    /// Unknown players fail before mutation; zero damage and dead players are no-ops.
    /// Returns health actually lost, clamped to remaining health.
    pub fn apply_environmental_damage(
        &mut self,
        player_id: PlayerId,
        amount: u32,
    ) -> Result<u32, ZoneError> {
        let player = self
            .players
            .get_mut(&player_id)
            .ok_or_else(|| ZoneError::new("unknown player"))?;
        let dealt = amount.min(player.health);
        if dealt == 0 {
            return Ok(0);
        }
        player.health -= dealt;
        player.sitting = crate::Sitting::No;
        player.combat_timer = COMBAT_LINGER_TICKS;
        player.environmental_damage_until =
            self.tick.saturating_add(u64::from(COMBAT_LINGER_TICKS));
        player.calm_ticks = 0;
        if player.health == 0 {
            self.player_dies(player_id, None)?;
        } else {
            self.break_roots(EntityRef::Player(player_id));
        }
        Ok(dealt)
    }

    /// Shared player damage resolution for eligible hostile sources.
    pub(crate) fn damage_player(
        &mut self,
        source: EntityRef,
        player_id: PlayerId,
        amount: u32,
        critical: bool,
    ) -> Result<(), ZoneError> {
        if let EntityRef::Player(attacker) = source
            && !self.players_are_hostile(attacker, player_id)
        {
            return Ok(());
        }
        let target = EntityRef::Player(player_id);
        // A dodge roll inside the feel's invulnerable window evades the blow (#1763), and both
        // sides hear it (#1784): the combat sandbox's timeline marks the dodge.
        let Some(rolled) = self.players.get(&player_id).and_then(|player| {
            player
                .is_alive()
                .then(|| player.roll.invulnerable(self.content.movement_feel()))
        }) else {
            return Ok(());
        };
        if self.combat_blocked(source, target) {
            return Ok(());
        }
        if rolled {
            self.explain_damage(source, target, amount, 0, 0, 0, "evaded: rolled through");
            self.notify_units(
                [Some(source), Some(target)],
                ZoneEvent::Evade { source, target },
            );
            return Ok(());
        }
        self.end_training(player_id);
        let incoming = amount;
        let amount = self.exposed(target, amount);
        let left = self.absorb(target, source, amount);
        // Under the fresh rules (#1896) the bar fills from hits dealt alone.
        let fresh = self.content.fight_rules().is_some();
        let Some(player) = self.players.get_mut(&player_id) else {
            return Ok(());
        };
        player.combat_timer = COMBAT_LINGER_TICKS;
        if let Some(choice) = player.class
            && choice.class.resource() == crate::ResourceKind::Rage
            && !fresh
        {
            player.resource.gain(
                crate::ResourceKind::Rage,
                player.level,
                crate::class::RAGE_PER_HIT_TAKEN,
            );
        }
        if left == 0 && amount > 0 {
            self.explain_damage(source, target, incoming, amount, 0, 0, "absorbed");
            return Ok(());
        }
        // The courtyard veteran pulls the blow that would fell a recruit.
        let floor =
            u32::from(source == EntityRef::Creature(crate::apprenticeship::SPARRING_PARTNER));
        let dealt = left.min(player.health.saturating_sub(floor));
        player.health -= dealt;
        player.sitting = crate::Sitting::No;
        // A fresh fighter (#1904) flinches and loses its charge.
        if fresh && dealt > 0 {
            player.fight.fighter.on_hurt();
        }
        let dead = player.health == 0;
        push_event(
            &mut player.events,
            ZoneEvent::DamageTaken {
                source,
                target,
                amount: u16::try_from(dealt).unwrap_or(u16::MAX),
                critical,
            },
        );
        let absorbed = amount.saturating_sub(left);
        self.explain_damage(source, target, incoming, absorbed, floor, dealt, "hit");
        if let EntityRef::Player(attacker) = source {
            self.notify(
                attacker,
                ZoneEvent::DamageDealt {
                    source,
                    target,
                    amount: u16::try_from(dealt).unwrap_or(u16::MAX),
                    critical,
                },
            );
            self.gain_faith(attacker, dealt);
            if dealt > 0 {
                self.fight_landed(attacker, target, dealt);
            }
        }
        if dealt > 0 && !dead && crate::apprenticeship::Drill::TakeBlow.target(source) {
            self.try_drill(player_id, crate::apprenticeship::Drill::TakeBlow);
        }
        // A creature's own hit feeds the Divine Reckoning pools it concerns (#936).
        if let EntityRef::Creature(creature_id) = source {
            self.remember_harm(creature_id, player_id, dealt)?;
        }
        self.observe_damage(source, target, dealt, critical);
        if dead {
            return self.player_dies(player_id, Some(source));
        }
        self.break_roots(target);
        Ok(())
    }

    fn creature_swing(&mut self, creature_id: CreatureId) -> Result<(), ZoneError> {
        let content = Arc::clone(&self.content);
        let (_, template) = Self::creature_content(&content, creature_id)?;
        // Read first: a quiet creature's swing changes nothing, so it keeps its stamp (#1086).
        if self.creatures.get(&creature_id).is_none_or(swing_quiet) {
            return Ok(());
        }
        // Under the fresh rules a creature that names a foe fights on its skeleton (#1916): the
        // earlier attack never runs for it.
        if let Some(rules) = self.foe_rules(creature_id) {
            return self.foe_swing(creature_id, rules);
        }
        // A stagger or a fall (#1627) holds the swing like a stun.
        let reacting = self.held(EntityRef::Creature(creature_id));
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return Ok(());
        };
        creature.swing_timer = creature.swing_timer.saturating_sub(1);
        creature.combat_timer = creature.combat_timer.saturating_sub(1);
        creature.winded = creature.winded.saturating_sub(1);
        // Casting and stunned creatures hold their ready swing, and drop a beast's bite
        // winding up (#889).
        let held = creature.ai != CreatureAi::Engaged
            || creature.cast.is_some()
            || crate::aura::has_kind(&creature.auras, crate::AuraKind::Stun)
            || reacting;
        if let Some(mut pending) = creature.attack.take() {
            if held {
                return Ok(());
            }
            // Chilled (#1771) holds the countdown on some ticks: the wind-up runs longer.
            if !crate::synergy::windup_held(&creature.auras, self.tick) {
                pending.contact = pending.contact.saturating_sub(1);
            }
            if pending.contact > 0 {
                creature.attack = Some(pending);
                return Ok(());
            }
            self.creature_bite(creature_id, template, pending)?;
            // A flurry (#998) runs straight on into its next blow at the same unit, landed
            // or missed; the flurry's one `CreatureAttackBegan` already showed it.
            if let Some((attack, contact)) = crate::follow_up(template.family, pending.attack)
                && let Some(creature) = self.creatures.get_mut(&creature_id)
                && creature.is_alive()
                && creature.ai == CreatureAi::Engaged
            {
                creature.attack = Some(crate::PendingAttack {
                    attack,
                    target: pending.target,
                    contact,
                });
            }
            return Ok(());
        }
        // A winded beast (#1770) begins nothing until it has its breath back.
        if held || creature.swing_timer > 0 || creature.winded > 0 {
            return Ok(());
        }
        let Some((target, victim)) = self.creature_victim(creature_id, None) else {
            return Ok(());
        };
        // A set-piece attacker (#989, #990) begins from its leap beyond its reach.
        let lunge = crate::lunge(template.family);
        let leap = lunge.map_or(0, |lunge| lunge.leap_units);
        if !self.creature_reaches(creature_id, target, leap)? {
            return Ok(());
        }
        let source = EntityRef::Creature(creature_id);
        // A beast winds up one of its two attacks first (#889): the heavy one in
        // HEAVY_ATTACK_ODDS, drawn from its own stream. A set-piece attacker has only its one attack.
        if crate::contact_ticks(template.family, crate::CreatureAttack::Quick).is_some() {
            let heavy = lunge.is_none() && self.stream(source).below(crate::HEAVY_ATTACK_ODDS) == 0;
            let attack = if heavy {
                crate::CreatureAttack::Heavy
            } else {
                crate::CreatureAttack::Quick
            };
            let contact = crate::contact_ticks(template.family, attack).unwrap_or(1);
            if let Some(creature) = self.creatures.get_mut(&creature_id) {
                creature.swing_timer = template.swing_ticks;
                creature.combat_timer = COMBAT_LINGER_TICKS;
                creature.attack = Some(crate::PendingAttack {
                    attack,
                    target,
                    contact,
                });
            }
            self.notify_observers(
                &[source, target],
                &BTreeSet::new(),
                ZoneEvent::CreatureAttackBegan {
                    source,
                    attack,
                    contact,
                },
            );
            self.explain_attack_begins(creature_id, target, Some(attack), leap, Some(contact));
            return Ok(());
        }
        self.notify_observers(
            &[source, target],
            &BTreeSet::new(),
            ZoneEvent::AttackPerformed {
                source,
                target: Some(target),
            },
        );
        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.swing_timer = template.swing_ticks;
        }
        self.explain_attack_begins(creature_id, target, None, leap, None);
        // A humanoid's blow is its sword's slash (#1539): it must pass by the target's body.
        let lands = self.blow_lands(source, target, false);
        self.explain_blow(source, target, crate::CreatureAttack::Quick, false, lands);
        if !lands {
            if let Some(creature) = self.creatures.get_mut(&creature_id) {
                creature.combat_timer = COMBAT_LINGER_TICKS;
            }
            self.creature_whiffs(source, (target, victim));
            return Ok(());
        }
        self.creature_blow(
            creature_id,
            template,
            (target, victim),
            crate::CreatureAttack::Quick,
        )
    }

    /// A creature that fights as a foe (#1916, ADR 0025). The adapter moves its attack on and
    /// answers what it lands (`advance_foe`); here, as for every creature, its AI decides when
    /// it begins the next: once its swing timer ran out and its target stands in sight within
    /// its foe's reach, the heavy attack by its foe's share and the next timer within its foe's
    /// cooldown, both drawn from its own stream.
    fn foe_swing(
        &mut self,
        creature_id: CreatureId,
        rules: crate::fight::FoeRules,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Creature(creature_id);
        let reacting = self.held(source);
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return Ok(());
        };
        creature.swing_timer = creature.swing_timer.saturating_sub(1);
        creature.combat_timer = creature.combat_timer.saturating_sub(1);
        let stunned = reacting || crate::aura::has_kind(&creature.auras, crate::AuraKind::Stun);
        let stopped = creature.ai != CreatureAi::Engaged || creature.cast.is_some();
        let ready = creature.swing_timer == 0;
        self.advance_foe(creature_id, stopped, stunned)?;
        if stopped || stunned || !ready || self.foe_busy(creature_id) {
            return Ok(());
        }
        let Some((target, _)) = self.creature_victim(creature_id, None) else {
            return Ok(());
        };
        let from = self
            .world
            .body(body_id(source))
            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?
            .position();
        let to = self.unit_position(target)?;
        let reach = i64::from(rules.reach);
        if xz_distance_squared([from.x, from.z], [to[0], to[2]]) > reach * reach
            || self.combat_blocked(source, target)
        {
            return Ok(());
        }
        let heavy = rules.heavy_percent > 0
            && self.stream(source).below(100) < u32::from(rules.heavy_percent);
        let [least, most] = rules.cooldown;
        let spread = self
            .stream(source)
            .below(u32::from(most.saturating_sub(least)) + 1);
        if self.foe_begin(creature_id, heavy)
            && let Some(creature) = self.creatures.get_mut(&creature_id)
        {
            creature.swing_timer = least.saturating_add(u16::try_from(spread).unwrap_or(0));
            creature.combat_timer = COMBAT_LINGER_TICKS;
        }
        Ok(())
    }

    /// The living player or minion (#295) a creature fights: the top threat it sees, or `only`
    /// when that is still on its table; smoke hides its thrower from both (#949).
    fn creature_victim(
        &self,
        creature_id: CreatureId,
        only: Option<EntityRef>,
    ) -> Option<(EntityRef, Result<PlayerId, crate::MinionId>)> {
        let creature = self.creatures.get(&creature_id)?;
        let target = match only {
            Some(only) => (creature.threat.iter().any(|entry| entry.entity == only)
                && !self.smoke_hides_now(creature_id, only))
            .then_some(only)?,
            None => self.smoke_view(creature_id)?,
        };
        match target {
            EntityRef::Player(player_id)
                if self
                    .players
                    .get(&player_id)
                    .is_some_and(|player| player.is_alive()) =>
            {
                Some((target, Ok(player_id)))
            }
            EntityRef::Minion(minion) if self.minions.contains_key(&minion) => {
                Some((target, Err(minion)))
            }
            _ => None,
        }
    }

    /// Whether a creature reaches `target`, `slack` units beyond its reach, and may fight it.
    fn creature_reaches(
        &self,
        creature_id: CreatureId,
        target: EntityRef,
        slack: i32,
    ) -> Result<bool, ZoneError> {
        let source = EntityRef::Creature(creature_id);
        let from = self
            .world
            .body(body_id(source))
            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?
            .position();
        let to = self.unit_position(target)?;
        let template = Self::creature_content(&self.content, creature_id)?.1;
        let reach = i64::from(creature_reach(template, target) + slack);
        Ok(
            xz_distance_squared([from.x, from.z], [to[0], to[2]]) <= reach * reach
                && !self.combat_blocked(source, target),
        )
    }

    /// A creature's blow that missed `target`'s body (#1539): the target, or a minion's
    /// summoner, hears of the miss.
    fn creature_whiffs(
        &mut self,
        source: EntityRef,
        (target, victim): (EntityRef, Result<PlayerId, crate::MinionId>),
    ) {
        match victim {
            Ok(player_id) => {
                self.update_player(player_id, |player| {
                    player.combat_timer = COMBAT_LINGER_TICKS;
                });
                self.notify(player_id, ZoneEvent::Miss { source, target });
            }
            Err(_) => {
                if let Some(summoner) = self.controller(target) {
                    self.notify(summoner, ZoneEvent::Miss { source, target });
                }
            }
        }
    }

    /// A beast's attack reaches its contact tick (#889): it bites the unit it began on if its
    /// striking part at the attack's contact pose meets that unit's body (#1539), and misses one
    /// that stepped, rolled or ducked out of it. A flier must come down to it (#995), and only
    /// a body in front of it is in reach of its head (#1313).
    fn creature_bite(
        &mut self,
        creature_id: CreatureId,
        template: &crate::CreatureTemplate,
        pending: crate::PendingAttack,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Creature(creature_id);
        let Some((target, victim)) = self.creature_victim(creature_id, Some(pending.target)) else {
            return Ok(());
        };
        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.combat_timer = COMBAT_LINGER_TICKS;
        }
        let heavy = pending.attack == crate::CreatureAttack::Heavy;
        // A roll timed into the contact passes through it on its invulnerable window (#1763):
        // the blow misses like one stepped out of, and the beast stands winded (#1770).
        let rolled_through = matches!(victim, Ok(player_id) if self
            .players
            .get(&player_id)
            .is_some_and(|player| player.roll.invulnerable(self.content.movement_feel())));
        let blocked = !rolled_through && self.combat_blocked(source, target);
        let lands = !rolled_through
            && !blocked
            && if self.content.fight_rules().is_some() {
                self.fight_creature_contact(creature_id, target, heavy)
            } else {
                self.blow_lands(source, target, heavy)
            };
        self.explain_blow(source, target, pending.attack, blocked, lands);
        if !lands {
            self.creature_whiffs(source, (target, victim));
            self.wind(creature_id, template.family, pending.attack);
            return Ok(());
        }
        self.creature_blow(creature_id, template, (target, victim), pending.attack)
    }

    /// A beast's `attack` missed (#1770): [`crate::winded_ticks`] leave it winded for the punish
    /// window.
    fn wind(
        &mut self,
        creature_id: CreatureId,
        family: crate::CreatureFamily,
        attack: crate::CreatureAttack,
    ) {
        if let Some(ticks) = crate::winded_ticks(family, attack)
            && let Some(creature) = self.creatures.get_mut(&creature_id)
        {
            creature.winded = ticks;
        }
    }

    /// A creature's blow lands on `target` through the hit table: a miss, a block, or its
    /// `attack`'s damage.
    fn creature_blow(
        &mut self,
        creature_id: CreatureId,
        template: &crate::CreatureTemplate,
        (target, victim): (EntityRef, Result<PlayerId, crate::MinionId>),
        attack: crate::CreatureAttack,
    ) -> Result<(), ZoneError> {
        let content = Arc::clone(&self.content);
        let source = EntityRef::Creature(creature_id);
        let level = self
            .creatures
            .get(&creature_id)
            .map_or(template.min_level, |creature| creature.level);
        let range = template.damage_at(level);
        let roll = self.roll_blow(source, range);
        let swing = match roll.swing {
            // A boss hits harder under a larger attempt's profile (#276).
            Swing::Hit { amount, critical } => Swing::Hit {
                amount: self.creatures.get(&creature_id).map_or(amount, |creature| {
                    let amount = attack.damage(u32::from(amount));
                    u16::try_from(creature.scale_damage(&content, template.id, amount))
                        .unwrap_or(u16::MAX)
                }),
                critical,
            },
            Swing::Miss => Swing::Miss,
        };
        self.explain_creature_swing(creature_id, (target, range), roll, attack, swing);
        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.combat_timer = COMBAT_LINGER_TICKS;
        }
        // A charge or heavy attack the hit table turns aside misses like a dodged one (#1770).
        if matches!(swing, Swing::Miss) {
            self.wind(creature_id, template.family, attack);
        }
        let player_id = match victim {
            Ok(player_id) => player_id,
            Err(minion) => {
                return match swing {
                    Swing::Miss => {
                        if let Some(summoner) = self.controller(target) {
                            self.notify(summoner, ZoneEvent::Miss { source, target });
                        }
                        Ok(())
                    }
                    Swing::Hit { amount, critical } => {
                        self.damage_minion(source, minion, u32::from(amount), critical)
                    }
                };
            }
        };
        match swing {
            Swing::Miss => {
                let Some(player) = self.players.get_mut(&player_id) else {
                    return Ok(());
                };
                player.combat_timer = COMBAT_LINGER_TICKS;
                push_event(&mut player.events, ZoneEvent::Miss { source, target });
                Ok(())
            }
            Swing::Hit { amount, critical } => {
                if self.block_player_melee(source, player_id, amount, None)? {
                    return Ok(());
                }
                // A Warden's stance exposes or braces it (#155).
                let amount = self.stance_exposure(player_id, u32::from(amount))?;
                self.creature_damages_player(creature_id, player_id, amount, critical)?;
                // A ram's butt (#999) shoves its target on along the rush, a forced move the
                // world resolves: a rock or wall stops it, and the usual immunity follows.
                if template.family.shoves_on_contact()
                    && let Some(creature) = self.creatures.get(&creature_id)
                {
                    let (x, z) = crate::trig::direction(creature.facing);
                    self.knock_back(
                        target,
                        [i64::from(x), i64::from(z)],
                        crate::RAM_SHOVE_UNITS,
                        None,
                        crate::HitReaction::Shove,
                    );
                }
                Ok(())
            }
        }
    }

    /// Shared shield impact and feedback for creature and player melee attacks.
    pub(crate) fn block_player_melee(
        &mut self,
        source: EntityRef,
        player_id: PlayerId,
        amount: u16,
        strike_lane: Option<crate::StrikeHeight>,
    ) -> Result<bool, ZoneError> {
        let target = EntityRef::Player(player_id);
        let (outcome, trace) = self.guard_outcome(source, player_id, amount, strike_lane)?;
        self.explain_guard(source, player_id, trace, outcome);
        match outcome {
            GuardOutcome::Unguarded => {}
            GuardOutcome::Blocked(lane) => {
                self.update_player(player_id, |player| {
                    player.combat_timer = COMBAT_LINGER_TICKS;
                });
                self.guard_feedback(
                    player_id,
                    ZoneEvent::Blocked {
                        source,
                        target,
                        lane,
                        amount,
                    },
                );
                return Ok(true);
            }
            GuardOutcome::Broken(lane) => {
                self.update_player(player_id, |player| {
                    player.guard.broken = crate::GUARD_BREAK_TICKS;
                });
                self.guard_feedback(
                    player_id,
                    ZoneEvent::GuardBroken {
                        source,
                        target,
                        lane,
                        ticks: crate::GUARD_BREAK_TICKS,
                    },
                );
            }
        }
        Ok(false)
    }

    /// A guard outcome for the defender and the players who see both units.
    pub(crate) fn guard_feedback(&mut self, player_id: PlayerId, event: ZoneEvent) {
        let (ZoneEvent::Blocked { source, target, .. }
        | ZoneEvent::GuardBroken { source, target, .. }) = event
        else {
            return;
        };
        self.notify(player_id, event);
        self.notify_observers(&[source, target], &BTreeSet::from([player_id]), event);
    }

    /// Test hook: [`Self::creature_dies`] now, so integration tests can settle a final blow from
    /// an exact spot (#1633). Not gameplay API.
    #[doc(hidden)]
    pub fn kill_creature(
        &mut self,
        creature_id: CreatureId,
        killer: Option<EntityRef>,
    ) -> Result<(), ZoneError> {
        let now = self.tick;
        self.creature_dies(creature_id, killer, now)
    }

    /// The creature leaves a corpse without a physics body; its tap stays.
    /// `killer` is `None` for a world trap (#300), the credit still follows the tap.
    pub(crate) fn creature_dies(
        &mut self,
        creature_id: CreatureId,
        killer: Option<EntityRef>,
        now: u64,
    ) -> Result<(), ZoneError> {
        let entity = EntityRef::Creature(creature_id);
        // A foe (#1916) drops its attack and falls.
        self.foe_died(creature_id);
        let (_, template) = Self::creature_content(&self.content, creature_id)?;
        if let Some(kind) = template.prop() {
            return self.prop_breaks(creature_id, kind, killer.unwrap_or(entity), now);
        }
        // Whether the final blow landed outside its front arc (#1019): its striker stood off its
        // authoritative facing, measured from its centre, as a flank is.
        let flanked = self.final_blow_flanks(creature_id, killer)?;
        let body = self
            .world
            .remove_body(body_id(entity))
            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?;
        let mut position = body.position();
        // A flier (#995) falls: its corpse lies on the ground under it.
        if template.family.flies() {
            position.y = self.stand_y(position.x, position.z, template.half_extents);
        }
        let (spawn, _) = Self::creature_content(&self.content, creature_id)?;
        let template = spawn.template;
        // The depths boss pays through its committed outcome; his adds pay nothing (#404).
        let pays_rewards = !crate::apprenticeship::reserved(&self.content, creature_id)
            && !self.pays_no_kill_rewards(creature_id);
        // The rolls belong to this life alone (#861): no other death or fight moves them.
        let generation = self
            .creatures
            .get(&creature_id)
            .map_or(0, |creature| creature.generation);
        let mut rolls = self.creature_loot_stream(creature_id, generation);
        let mut loot = self
            .content
            .loot_table(template)
            .filter(|_| pays_rewards)
            .map(|table| {
                table.roll(crate::LootRolls {
                    money: (rolls.next_u64() >> 32) as u32,
                    outcome: (rolls.next_u64() >> 32) as u32,
                    quantity: (rolls.next_u64() >> 32) as u32,
                })
            });
        // A quest item drops for the tapper only while a quest needs it; it
        // draws nothing from the loot stream.
        let tapper = self
            .creatures
            .get(&creature_id)
            .and_then(|creature| creature.tapped_by);
        // The tapper's party shares kill XP, kill-objective credit and loot eligibility
        // (Atlas 5.3.6, 5.4.5); each member stands alone on life and range.
        let spot = [position.x, position.y, position.z];
        let mut party_shares = Vec::new();
        if let Some(player_id) = tapper {
            for mate in self.party_mates(player_id) {
                if self.kill_credit_eligible(mate, spot)? {
                    party_shares.push(mate);
                }
            }
        }
        let quest_item = tapper
            .and_then(|player_id| self.players.get(&player_id))
            .and_then(|player| {
                crate::quest::quest_drop(&self.content, &player.quests, &player.inventory, template)
            });
        if let Some(item) = quest_item {
            let stack = crate::ItemStack::new(item, 1)
                .map_err(|_| ZoneError::new("quest item is not in the catalog"))?;
            let rewards = loot.get_or_insert(crate::LootRewards {
                money: 0,
                item: None,
                quest_item: None,
            });
            rewards.quest_item = Some(stack);
        }
        // Its corruptors may spend the corpse (#935); its death clears the Corruption below.
        let corruptors = self.corruptors(creature_id);
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return Ok(());
        };
        creature.life = Life::Corpse {
            died_at: now,
            position: [position.x, position.y, position.z],
        };
        creature.ai = CreatureAi::Idle {
            timer: 0,
            destination: None,
        };
        creature.calm();
        // A fallen raider (#530) stays gone: its slot stands again only for a later incident.
        creature.raid = None;
        creature.loot = creature.tapped_by.and(loot);
        creature.loot_party.clone_from(&party_shares);
        let contributors = creature
            .encounter
            .take()
            .map(|encounter| encounter.contributors)
            .unwrap_or_default();
        let tapper = creature.tapped_by;
        let level = creature.level;
        let generation = creature.generation;
        let died = ZoneEvent::Died { entity, killer };
        let mut recipients = BTreeSet::new();
        // A minion's kill is its summoner's (#295).
        recipients.extend(killer.and_then(|killer| self.controller(killer)));
        recipients.extend(tapper);
        recipients.extend(party_shares.iter().copied());
        for player_id in recipients {
            self.notify(player_id, died);
        }
        self.mark_corpse(creature_id, corruptors);
        if pays_rewards {
            let life = (creature_id, generation, flanked);
            if let Some(player_id) = tapper
                && self.kill_credit_eligible(player_id, spot)?
            {
                self.kill_credit(player_id, level, template, life)?;
            }
            for &mate in &party_shares {
                self.kill_credit(mate, level, template, life)?;
            }
            // Every meaningful boss contributor earns the kill objective, across parties
            // (#276, 5.1.74); `credit_kill` records each life once per quest log.
            for player_id in contributors {
                if Some(player_id) != tapper
                    && !party_shares.contains(&player_id)
                    && self.kill_credit_eligible(player_id, spot)?
                {
                    self.credit_kill(player_id, template, creature_id, generation, flanked)?;
                }
            }
        }
        if let Some(rules) = self.content.boss(template).copied() {
            self.boss_falls(&rules, [position.x, position.z])?;
        }
        // A supply patrol's carrier falling on the march stops it (#1019).
        self.supply_member_fell(creature_id, [position.x, position.z], now)?;
        self.boss_defeated(creature_id, now)
    }

    /// Whether `killer`'s final blow on creature `creature_id` landed outside its front arc
    /// (#1019): the killer (a minion's summoner counts through the minion's own position) stands
    /// more than [`crate::FLANK_FRONT_HALF_ARC`] off the creature's facing.
    fn final_blow_flanks(
        &self,
        creature_id: CreatureId,
        killer: Option<EntityRef>,
    ) -> Result<bool, ZoneError> {
        let (Some(killer), Some(creature)) = (killer, self.creatures.get(&creature_id)) else {
            return Ok(false);
        };
        if killer == EntityRef::Creature(creature_id) {
            return Ok(false);
        }
        let facing = creature.facing;
        let here = self.unit_position(EntityRef::Creature(creature_id))?;
        let Ok(at) = self.unit_position(killer) else {
            return Ok(false);
        };
        Ok(
            crate::trig::yaw_from_vector(at[0] - here[0], at[2] - here[2])
                .is_some_and(|bearing| crate::flanks(facing, bearing)),
        )
    }

    /// One player's kill XP and kill-objective credit, each at most once per creature life:
    /// `life` is the creature, its generation and whether the final blow flanked it.
    fn kill_credit(
        &mut self,
        player_id: PlayerId,
        level: u8,
        template: crate::CreatureTemplateId,
        life: (CreatureId, u64, bool),
    ) -> Result<(), ZoneError> {
        let (creature_id, generation, flanked) = life;
        let key = crate::RewardKey::KillExperience {
            creature: creature_id,
            life: generation,
        };
        if crate::rewards::allowed(&self.rewards, player_id, key)
            && let Some(player) = self.players.get(&player_id)
        {
            let experience = crate::progression::kill_experience(player.level, level)
                .ok_or_else(|| ZoneError::new("invalid progression level"))?;
            let payout = crate::rewards::RewardPayout {
                experience,
                copper: 0,
            };
            self.pay_zone_reward(player_id, key, payout)?;
        }
        // A rare's kill-experience earners record it in their journals (#1388).
        self.record_rare(player_id, creature_id)?;
        self.credit_kill(player_id, template, creature_id, generation, flanked)
    }

    /// The camp reacts to its boss's actual death (#276, 5.1.79): idle creatures of its family
    /// within the reaction radius run most of the way to the rally point and hold it.
    fn boss_falls(&mut self, rules: &crate::BossRules, at: [i32; 2]) -> Result<(), ZoneError> {
        let content = Arc::clone(&self.content);
        let family = content
            .creature_template(rules.template)
            .map(|template| template.family);
        for entity in self.interest.near(at[0], at[1], rules.reaction_radius) {
            let EntityRef::Creature(other) = entity else {
                continue;
            };
            let (spawn, template) = Self::creature_content(&content, other)?;
            if Some(template.family) != family || template.id == rules.template {
                continue;
            }
            let Some(creature) = self.creatures.get_mut(&other) else {
                continue;
            };
            if !creature.is_alive() || !matches!(creature.ai, CreatureAi::Idle { .. }) {
                continue;
            }
            // Raid survivors (#530) rally from their camp spot once they reinforce the camp; on
            // a march they keep marching.
            let home = match creature.raid {
                None => spawn.position,
                Some(member) if member.leg == crate::RaidLeg::Camp => member.anchor,
                Some(_) => continue,
            };
            let point = [
                home[0] + (rules.rally_point[0] - home[0]) * 2 / 3,
                home[1] + (rules.rally_point[1] - home[1]) * 2 / 3,
            ];
            creature.ai = CreatureAi::Rallying {
                ticks: rules.reaction_ticks,
                point,
            };
        }
        Ok(())
    }

    /// Whether the creature's template is a boss (#276).
    pub(crate) fn is_boss(&self, creature_id: CreatureId) -> Result<bool, ZoneError> {
        let (spawn, _) = Self::creature_content(&self.content, creature_id)?;
        Ok(self.content.boss(spawn.template).is_some())
    }

    /// A dead player keeps its body where it fell, stops attacking, lets go
    /// of its held movement and pending jump, and leaves every threat table.
    fn player_dies(
        &mut self,
        player_id: PlayerId,
        killer: Option<EntityRef>,
    ) -> Result<(), ZoneError> {
        let entity = EntityRef::Player(player_id);
        let body = body_id(entity);
        let vertical = self
            .world
            .body(body)
            .ok_or_else(|| ZoneError::new("player physics body is missing"))?
            .velocity()
            .y;
        self.world
            .set_velocity(body, Vec3i::new(0, vertical, 0))
            .map_err(physics_error)?;
        // Only the creatures it concerns change (#1086).
        self.creatures.update_where(
            |creature| creature.concerns(entity),
            // A cast at the fallen player fizzles; a released spirit is safe.
            |creature| {
                crate::creature::forget_departed(&mut creature.threat, &mut creature.cast, entity);
            },
        );
        self.forget_caster(entity);
        self.update_player(player_id, |player| {
            player.health = 0;
            player.swing_queued = false;
            player.swing_timer = 0;
            player.reckoning.clear();
            player.melee = crate::MeleeState::default();
            player.calm_ticks = 0;
            // Death clears every aura and cast; rage and faith drain.
            player.cast = None;
            player.auras.clear();
            if let Some(choice) = player.class
                && choice.class.resource().is_built()
            {
                player.resource.value = 0;
                player.resource.ticks = 0;
            }
            player.forward = Axis::Zero;
            player.strafe = Axis::Zero;
            player.jump_pending = false;
            player.roll = crate::Roll::Ready;
            player.tail = None;
            player.footing = sim_movement::Footing::STILL;
            player.guard = crate::GuardState::default();
        });
        self.notify(player_id, ZoneEvent::Died { entity, killer });
        // Its minions crumble with it (#295); a companion fights on (#296).
        self.release_minions(player_id, false)
    }

    /// Step 7: player regeneration, minions' time (#295), then corpse despawns and respawns in
    /// creature-ID order.
    pub(crate) fn update_timers(&mut self, now: u64) -> Result<(), ZoneError> {
        self.age_minions()?;
        self.expire_harm();
        let threatened = self.threatened_players();
        // Under the fresh rules (#1896) the class bar is built by hits and spent by abilities: it
        // neither refills nor decays by itself.
        let fresh = self.content.fight_rules().is_some();
        for (player_id, player) in &mut self.players {
            if !player.is_alive() {
                continue;
            }
            let in_combat = crate::threat_cache::in_combat(player, *player_id, &threatened);
            if let Some(choice) = player.class
                && !fresh
            {
                player
                    .resource
                    .advance(choice.class.resource(), player.level, in_combat);
            }
            let max_health = player.max_health();
            // Calm time only counts while there is health to regain, so a
            // resting, healthy player's state does not change.
            if in_combat || player.health >= max_health {
                player.calm_ticks = 0;
                continue;
            }
            player.calm_ticks = player.calm_ticks.saturating_add(1);
            if player.calm_ticks >= REGEN_DELAY_TICKS {
                // Regenerate now and again every interval while calm.
                player.calm_ticks = REGEN_DELAY_TICKS - REGEN_INTERVAL_TICKS;
                player.health = player
                    .health
                    .saturating_add(percent_of(max_health, REGEN_PERCENT))
                    .min(max_health);
            }
        }

        let content = Arc::clone(&self.content);
        // Only creatures whose timer bit is set (#1086): a living creature, or one that never
        // respawns on its own, waits for nothing here.
        let mut after = None;
        while let Some(creature_id) = self.creatures.next_active(Activity::Timers, after) {
            after = Some(creature_id);
            self.tick_work.creatures_visited += 1;
            let Some((life, looted)) = self
                .creatures
                .get(&creature_id)
                .map(|creature| (creature.life, creature.loot.is_some()))
            else {
                continue;
            };
            let entity = EntityRef::Creature(creature_id);
            // A boss's corpse stays at its camp until it returns (#276, 5.1.75); its loot still
            // expires with the ordinary corpse window.
            let (spawn, template) = Self::creature_content(&content, creature_id)?;
            let lingers = |died_at: u64| {
                content.boss(spawn.template).is_some()
                    && now < died_at.saturating_add(u64::from(template.respawn_ticks))
            };
            if let Life::Corpse { died_at, .. } = life
                && now >= died_at.saturating_add(u64::from(CORPSE_TICKS))
                && lingers(died_at)
            {
                if looted && let Some(creature) = self.creatures.get_mut(&creature_id) {
                    creature.loot = None;
                }
            } else if let Life::Corpse { died_at, .. } = life
                && now >= died_at.saturating_add(u64::from(CORPSE_TICKS))
                && let Some(creature) = self.creatures.get_mut(&creature_id)
            {
                creature.life = Life::Despawned { died_at };
                creature.loot = None;
                self.withdraw(entity);
            }
            let Some(creature) = self.creatures.get(&creature_id) else {
                continue;
            };
            // A prop (#288) stands again only once no unit stands on its spot; night raiders
            // (#530) only when an incident commits them.
            let waits_for_incident = crate::apprenticeship::reserved(&content, creature_id)
                || content.is_raider(creature_id)
                || content.is_depths_creature(creature_id)
                || content.is_hunt_beast(creature_id)
                || content.is_cart_bandit(creature_id)
                || content.is_confrontation_foe(creature_id)
                || content.is_prowler(creature_id)
                || content.supply_patrol_of(creature_id).is_some()
                || content.crossing_of(creature_id).is_some()
                || content.is_lure_risen(creature_id);
            if let Life::Despawned { died_at } = creature.life
                && !waits_for_incident
                && now >= died_at.saturating_add(u64::from(template.respawn_ticks))
                && (template.prop().is_none() || !self.prop_spot_taken(creature_id)?)
            {
                self.spawn_creature(creature_id)?;
            }
            if self.creatures.get(&creature_id).is_none_or(|creature| {
                creature.is_alive()
                    || (matches!(creature.life, Life::Despawned { .. }) && waits_for_incident)
            }) {
                self.creatures.settle(Activity::Timers, creature_id);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod contact_tests {
    use super::*;
    use sim_combat::trace::{StrikeTrace, TraceScale};

    #[test]
    fn contact_uses_the_first_intersecting_frame_not_a_grazing_miss() {
        let trace = BasicTrace {
            trace: StrikeTrace::new(
                [0, 0],
                [0, 0],
                1,
                &[[11, 1, 0, 11, 1, 0], [10, 0, 0, 10, 0, 0]],
            ),
            scale: TraceScale::ONE,
        };
        let body = PlacedHurt::from_box([0, 0, 0], [10, 10, 10]);
        let mut work = HurtWork::default();
        assert!(
            trace
                .contact(Vec3i::ZERO, 0, Some(0), &body, 0..1, &mut work)
                .is_none()
        );
        let (contact, _) = trace
            .contact(Vec3i::ZERO, 0, Some(0), &body, 0..2, &mut work)
            .unwrap();
        assert_eq!(contact.point, [10, 0, 0]);
    }

    #[test]
    fn a_contact_uses_the_yaw_and_radius_that_admitted_it() {
        let trace = BasicTrace {
            trace: StrikeTrace::new([0, 0], [0, 100], 1, &[[0, 0, 100, 0, 0, 100]]),
            scale: TraceScale::ONE,
        };
        let body = PlacedHurt::from_box([100, 0, 7], [5, 5, 5]);
        let mut work = HurtWork::default();
        let hit = |trace: &BasicTrace, facing, work: &mut HurtWork| {
            trace.contact(Vec3i::ZERO, facing, Some(0), &body, 0..1, work)
        };
        assert!(hit(&trace, 16_384, &mut work).is_none());
        let trace = trace.with_tolerance(2);
        assert!(hit(&trace, 0, &mut work).is_none());
        let (contact, _) = hit(&trace, 16_384, &mut work).unwrap();
        assert_eq!(contact.point, [100, 0, 2]);
    }
}
