//! Class choice, ability use, casts and channels, creature abilities and
//! aura pulses.
//!
//! - **Use** (tick step 1): validation runs in a fixed order (class,
//!   learned, alive, stunned, casting, form, global cooldown, cooldown, resource,
//!   target, range) and every refusal is an `Error` event. Instants pay and
//!   resolve at once, casts pay when they complete, channels pay at the start.
//! - **Casts** (step 6): global cooldowns, cooldowns and casts advance for
//!   players, then creatures; channels pulse; completed casts resolve.
//! - **Auras** (step 6): damage and heal over time pulse, and every aura
//!   counts down, in `(EntityRef, aura slot)` order.
//! - **Creature abilities** (step 2): an engaged creature uses its
//!   content-bound ability once its timer reaches zero; the timer restarts at
//!   the cooldown plus a zone-RNG jitter of up to `CREATURE_ABILITY_JITTER_TICKS` (1 s).
//!
//! Damage adds equal threat; healing adds half the effective amount to every
//! creature engaged with the healed player.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::ability::{
    Ability, AbilityEffect, AbilityId, AbilityRange, AuraKind, CREATURE_ABILITY_JITTER_TICKS,
    CastTime, ability_by_id, ids, learned, scaled,
};
use crate::aura::{apply_aura, has_kind, pulse_amount};
use crate::creature_store::Activity;
use crate::reach::xz_distance_squared;
use crate::snapshot::CreatureAi;
use crate::unit::{COMBAT_LINGER_TICKS, percent_of};
use crate::{
    Aura, CastState, ClassChoice, Cooldown, CreatureId, EntityRef, ErrorCode, PlayerClass,
    PlayerId, Sex, ZoneError, ZoneEvent, ZoneSimulation,
};

/// A Shield Bash on a casting creature locks the interrupted ability this long.
pub(crate) const SHIELD_BASH_LOCKOUT_TICKS: u16 = crate::ticks_from_ms(4_000);

/// The abilities a wolf form (#957) may use: Wolf Form itself, to return, and its bite.
fn form_ability(id: AbilityId) -> bool {
    id == ids::WOLF_FORM || id == ids::SAVAGE_BITE
}

/// A refusal: the error code and the unit it concerned.
pub(crate) type Refusal = Option<(ErrorCode, Option<EntityRef>)>;

/// One explosion: Fire Blast (#287) or a breaking explosive barrel (#288).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Detonation {
    /// The player credited with the damage to creatures and props.
    pub(crate) attacker: PlayerId,
    /// The exploding barrel, which also hurts players; `None` for a spell.
    pub(crate) source: Option<CreatureId>,
    pub(crate) centre: [i32; 3],
    pub(crate) radius: i32,
    pub(crate) damage: [u16; 2],
    pub(crate) bonus: u32,
    pub(crate) knockback: i32,
    /// The push direction for a unit standing on the centre.
    pub(crate) fallback: [i64; 2],
}

/// A large creature's stomp (#297).
#[derive(Clone, Copy, Debug)]
struct Stomp {
    damage: [u16; 2],
    bonus: u32,
    radius: i32,
    knockback: i32,
}

/// A blast's share at `distance` units from its centre, in per mille: linear falloff to half
/// at the edge of `radius` (#1263, the one rule explosions and stomps use).
fn blast_share(distance: i64, radius: i32) -> i64 {
    1_000 - 500 * distance / i64::from(radius.max(1))
}

/// `roll` scaled by a blast `share`; a unit the blast reaches always takes at least 1.
fn shared_amount(roll: u32, share: i64) -> u32 {
    u32::try_from(i64::from(roll) * share / 1_000)
        .unwrap_or(0)
        .max(1)
}

/// A blast's `knockback` scaled by its `share`.
fn shared_push(knockback: i32, share: i64) -> i32 {
    i32::try_from(i64::from(knockback) * share / 1_000).unwrap_or(0)
}

/// Whether a creature's cast step would change nothing (#1086): dead, or neither casting nor
/// waiting for its ability.
fn cast_quiet(creature: &crate::creature::CreatureState) -> bool {
    !creature.is_alive() || (creature.cast.is_none() && creature.ability_timer == 0)
}

/// Scales one weapon roll by the authored technique's damage terms.
pub(crate) fn weapon_strike_damage(weapon: u32, effect: AbilityEffect) -> u32 {
    if let AbilityEffect::WeaponStrike {
        numerator,
        denominator,
        bonus,
    } = effect
    {
        weapon * u32::from(numerator) / u32::from(denominator.max(1)) + u32::from(bonus)
    } else {
        0
    }
}

/// Equips `class`'s starter kit (#1884, [`crate::class_starter_items`]) into the player's empty
/// slots as it makes its class choice: an empty main hand fights unarmed, and under the fresh
/// rules not at all (#1908), so a new character takes its class weapon in hand. An item the bag
/// already holds moves from the bag; any other is handed out. A slot already filled keeps its
/// item.
fn take_starter_kit(player: &mut crate::zone::PlayerState, class: PlayerClass) {
    let mut equipment = *player.equipment;
    let mut bag = (*player.inventory).clone();
    for item in crate::class_starter_items(class) {
        let Some(slot) = crate::item_template(item).and_then(|template| template.slot) else {
            continue;
        };
        if equipment.item(slot).is_some() {
            continue;
        }
        let in_bag = bag
            .slots()
            .iter()
            .position(|stack| stack.is_some_and(|stack| stack.item() == item));
        if let Some(bag_slot) = in_bag
            && equipment.equip(&mut bag, bag_slot, Some(class)).is_ok()
        {
            continue;
        }
        let mut slots = *equipment.slots();
        slots[usize::from(slot.index())] = Some(item);
        if let Ok(next) = crate::Equipment::from_slots(slots) {
            equipment = next;
        }
    }
    // A fresh bag's revision has room; a refused commit leaves the player as it was.
    let _ = player.commit_bag(bag.into(), Some(equipment));
}

impl ZoneSimulation {
    /// A one-time class choice; the resource starts at the class's start value and the class's
    /// starter kit goes into the empty equipment slots (#1884).
    /// Content that never bound the ability catalog keeps it out of its
    /// fingerprint, so its zones refuse classes (and with them abilities).
    pub(crate) fn choose_class(&mut self, player_id: PlayerId, class: u8, sex: u8) -> Refusal {
        let catalog_bound = self.content.binds_abilities();
        let player = self.players.get_mut(&player_id)?;
        if !catalog_bound {
            return Some((ErrorCode::InvalidClass, None));
        }
        match (
            player.class,
            PlayerClass::from_code(class),
            Sex::from_code(sex),
        ) {
            (None, Some(class), Some(sex)) => {
                player.class = Some(ClassChoice { class, sex });
                player.resource.value = class.resource().start(player.level);
                take_starter_kit(player, class);
                None
            }
            _ => Some((ErrorCode::InvalidClass, None)),
        }
    }

    /// Validates and starts or resolves a class ability.
    pub(crate) fn use_ability(
        &mut self,
        player_id: PlayerId,
        ability: u32,
        target: Option<EntityRef>,
        now: u64,
    ) -> Result<Refusal, ZoneError> {
        // A Shield Bash in an open combo window follows up on the struck
        // creature and may ignore the slash's global cooldown (#157); any
        // other ability use ends a pending combo. The edge's typed effects,
        // and its precision benefits when precise, apply (#380).
        // Edges out of a landing answer Warden melee and other abilities too
        // (#413).
        let follow_up = crate::action::input_of(&crate::PlayerIntent::UseAbility {
            ability,
            target,
            facing: None,
        })
        .and_then(|input| self.follow_up_of(player_id, input));
        let keep_opening = follow_up
            .as_ref()
            .is_some_and(|follow_up| follow_up.has(crate::action::Effect::KeepOpening));
        if !keep_opening {
            self.update_player(player_id, |player| player.combo = None);
        }
        let followed = follow_up.as_ref().and_then(|follow_up| follow_up.target);
        let target = followed.or(target);
        let ignore_global_cooldown = follow_up
            .as_ref()
            .is_some_and(|follow_up| follow_up.has(crate::action::Effect::IgnoreGlobalCooldown));
        let ability = match self.ready_ability(player_id, ability, false, ignore_global_cooldown) {
            None => return Ok(None),
            Some(Err(code)) => return Ok(Some((code, None))),
            Some(Ok(ability)) => ability,
        };
        let Some(player) = self.players.get(&player_id) else {
            return Ok(None);
        };
        if player.training.is_some() && !crate::training::exercise(ability.effect) {
            return Ok(Some((ErrorCode::InvalidTarget, None)));
        }
        // The explicit target, else the selection: a hostile ability aims at it when it lies in
        // the ability's aim cone (#884).
        let selection = target.or(player.target);
        let target = if ability.needs_target() {
            // Free aim (#517): a hostile ability fires where the player faces. A shot flies along
            // the facing toward the unit it aims at; any other lands on that unit (see
            // `aimed_unit`: the selection inside the aim cone, else the nearest in front). Only a
            // combo follow-up keeps its struck unit.
            if ability.projectile.is_some() && followed.is_none() {
                None
            } else {
                // Grappling Hook (#294) reaches for the selected unit; every other hostile
                // ability lands where the player aims.
                let selected = match ability.effect {
                    AbilityEffect::Hook { .. } => target.or(player.target),
                    _ => None,
                };
                let entity = match followed.or(selected) {
                    Some(entity) => entity,
                    None => match self.aimed_unit(player_id, ability, player.facing, selection)? {
                        Some(entity) => entity,
                        None => return Ok(Some((ErrorCode::NoTarget, None))),
                    },
                };
                let target = Some(entity);
                let alive = match entity {
                    EntityRef::Creature(id) => {
                        self.creatures.get(&id).is_some_and(|unit| unit.is_alive())
                    }
                    EntityRef::Player(id) => {
                        self.players_are_hostile(player_id, id)
                            && self.players.get(&id).is_some_and(|unit| unit.is_alive())
                    }
                    EntityRef::Npc(_) | EntityRef::Minion(_) => false,
                };
                if !alive
                    || !self.technique_access(player_id, ability.id).permits(entity)
                    || self.training_blocks(EntityRef::Player(player_id), entity)
                    || !self.visible_to(player_id, entity)?
                {
                    return Ok(Some((ErrorCode::InvalidTarget, target)));
                }
                let reach = ability.range.reach().unwrap_or(0);
                if self.unit_distance_squared(EntityRef::Player(player_id), entity)?
                    > i64::from(reach).pow(2)
                {
                    return Ok(Some((ErrorCode::OutOfRange, target)));
                }
                if (matches!(ability.range, AbilityRange::Units(_))
                    || matches!(entity, EntityRef::Player(_)))
                    && !self.line_of_sight(EntityRef::Player(player_id), entity)?
                {
                    return Ok(Some((ErrorCode::LineOfSight, target)));
                }
                // A charge needs a path as wide as the charger's body (#57).
                if matches!(ability.effect, AbilityEffect::Charge { .. })
                    && !self.charge_path_clear(EntityRef::Player(player_id), entity)?
                {
                    return Ok(Some((ErrorCode::LineOfSight, target)));
                }
                // A hook honours the forced-move immunity: a unit already being moved or just
                // moved cannot be pulled, and nothing is paid (#294).
                if matches!(ability.effect, AbilityEffect::Hook { .. })
                    && !self.can_be_force_moved(entity)
                {
                    return Ok(Some((ErrorCode::MovementImmune, target)));
                }
                Some(entity)
            }
        } else if ability.is_friendly() {
            // A heal or shield lands on the selected friendly player, otherwise on the caster
            // (#303). Hostile and non-player selections fall back to the caster too.
            match target.or(player.target) {
                Some(EntityRef::Player(id))
                    if id != player_id && !self.players_are_hostile(player_id, id) =>
                {
                    let entity = EntityRef::Player(id);
                    if let Some(code) =
                        self.ally_refusal(player_id, id, ability.range.reach().unwrap_or(0))?
                    {
                        return Ok(Some((code, Some(entity))));
                    }
                    Some(entity)
                }
                _ => None,
            }
        } else {
            None
        };
        // Blink and Heroic Leap (#294) are refused before anything is paid when they cannot go.
        match ability.effect {
            AbilityEffect::Blink { distance } => {
                if self.blink_destination(player_id, distance)?.is_none() {
                    return Ok(Some((ErrorCode::NoLanding, None)));
                }
            }
            AbilityEffect::Leap { .. } => {
                if !self.can_be_force_moved(EntityRef::Player(player_id)) {
                    return Ok(Some((ErrorCode::MovementImmune, None)));
                }
                if !self.leap_can_start(player_id)? {
                    return Ok(Some((ErrorCode::NoLanding, None)));
                }
            }
            // A minion (#1723) needs a spot near its summoner to rise on; nothing is paid.
            AbilityEffect::Summon { .. }
            | AbilityEffect::Companion { .. }
            | AbilityEffect::RaiseDead { .. } => {
                if self.raise_spot(player_id, ability.id)?.is_none() {
                    return Ok(Some((ErrorCode::NoRoom, None)));
                }
            }
            // Divine Reckoning (#936) needs harm stored against its target; nothing is paid.
            AbilityEffect::Reckoning { .. } if self.harm_against(player_id, target) == 0 => {
                return Ok(Some((ErrorCode::InvalidTarget, target)));
            }
            _ => {}
        }
        // Summoned terrain (#293) is refused before anything is paid when it cannot rise.
        if let AbilityEffect::SummonTerrain { kind } = ability.effect
            && let Some(code) = self.check_summon_terrain(player_id, kind)?
        {
            return Ok(Some((code, None)));
        }
        // A corpse payoff (#935) lands on the caster's fresh corpse, or is refused unpaid.
        let target = match ability.effect {
            AbilityEffect::RaiseDead { .. } | AbilityEffect::CorpseBurst { .. } => {
                match self.corpse_to_spend(player_id, ability)? {
                    Ok(corpse) => Some(corpse),
                    Err(code) => return Ok(Some((code, None))),
                }
            }
            _ => target,
        };
        let source = EntityRef::Player(player_id);
        let recovery = follow_up
            .as_ref()
            .and_then(crate::action::FollowUp::recovery_ticks);
        let refund = follow_up
            .as_ref()
            .map_or(0, crate::action::FollowUp::refund);
        let global_cooldown = recovery.unwrap_or_else(|| {
            let ticks = self.recovery_of(
                player_id,
                crate::action::ActionId::GlobalCooldown,
                ability.id,
            );
            // Haste speeds shots (Rapid Fire, Atlas 5.2.i884-2): a shot's global cooldown
            // shrinks like a swing interval.
            match self.players.get(&player_id) {
                Some(player) if ability.projectile.is_some() => {
                    crate::aura::hasted_swing(ticks, &player.auras)
                }
                _ => ticks,
            }
        });
        self.update_player(player_id, |player| {
            player.global_cooldown = global_cooldown;
            player.global_cooldown_total = global_cooldown;
        });
        if let Some(follow_up) = &follow_up {
            self.spend_follow_up(player_id, follow_up);
        }
        match ability.cast {
            CastTime::Instant => {
                self.pay_and_cool_down(player_id, ability);
                self.refund(player_id, refund.min(ability.cost));
                self.resolve_player_ability(player_id, ability, target, selection, now)?;
            }
            CastTime::Cast(ticks) | CastTime::Channel(ticks) => {
                let point = if ability.cast.is_channel() {
                    self.pay_and_cool_down(player_id, ability);
                    // A beam's point is where it ends now; a ground channel's is its target's feet.
                    if let AbilityEffect::Beam { length, .. } = ability.effect {
                        Some(self.trace_beam(player_id, length)?.end)
                    } else {
                        let entity =
                            target.ok_or_else(|| ZoneError::new("a channel needs a target"))?;
                        let position = self.unit_position(entity)?;
                        Some([position[0], position[2]])
                    }
                } else {
                    None
                };
                self.update_player(player_id, |player| {
                    player.cast = Some(CastState {
                        ability: ability.id,
                        elapsed: 0,
                        target,
                        point,
                    });
                });
                self.notify_units(
                    [Some(source), target],
                    ZoneEvent::CastStarted {
                        source,
                        target,
                        ability: ability.id,
                        ticks,
                    },
                );
            }
        }
        Ok(None)
    }

    /// The unit a facing-aimed hostile ability lands on, or a shot flies at (#517), among the
    /// attackable units in line of sight (a throw's also behind cover) within its reach:
    /// `selection` when it is one of them (#884), else for a melee ability the nearest inside the swing arc, for a ranged one the
    /// nearest to the aim line inside the narrower aim cone (then the nearest); ties go in
    /// `EntityRef` order.
    pub(crate) fn aimed_unit(
        &self,
        player_id: PlayerId,
        ability: &Ability,
        facing: u16,
        selection: Option<EntityRef>,
    ) -> Result<Option<EntityRef>, ZoneError> {
        let reach = ability.range.reach().unwrap_or(0);
        let half_width = match ability.range {
            AbilityRange::Melee => crate::unit::SWING_ARC_HALF_WIDTH,
            _ => crate::unit::AIM_CONE_HALF_WIDTH,
        };
        let melee = matches!(ability.range, AbilityRange::Melee);
        let origin = self.unit_position(EntityRef::Player(player_id))?;
        let (dir_x, dir_z) = crate::trig::direction(facing);
        // (along the facing, XZ length, squared distance, unit) of the best so far.
        let mut best: Option<(i64, i64, i64, EntityRef)> = None;
        // Ranged abilities need a sight line to every unit, melee ones to players (as before); a
        // throw is lobbed over cover.
        let over_cover = ability
            .projectile
            .is_some_and(crate::ProjectileKind::is_thrown);
        let covered =
            self.facing_coverage(player_id, facing, reach, half_width, melee, over_cover)?;
        if let Some(selected) = selection.filter(|selected| covered.contains(selected)) {
            return Ok(Some(selected));
        }
        for entity in covered {
            let at = self.unit_position(entity)?;
            let (dx, dz) = (i64::from(at[0] - origin[0]), i64::from(at[2] - origin[2]));
            let along = dx * i64::from(dir_x) + dz * i64::from(dir_z);
            let length =
                i64::try_from(crate::trig::xz_length(at[0] - origin[0], at[2] - origin[2]))
                    .map_err(|_| ZoneError::new("aim distance overflow"))?
                    .max(1);
            let distance = dx * dx + dz * dz;
            let better = best.is_none_or(|(best_along, best_length, best_distance, _)| {
                // along / length is the cosine of the angle off the aim line.
                let (mine, theirs) = (along * best_length, best_along * length);
                if melee || mine == theirs {
                    distance < best_distance
                } else {
                    mine > theirs
                }
            });
            if better {
                best = Some((along, length, distance, entity));
            }
        }
        Ok(best.map(|(_, _, _, entity)| entity))
    }

    /// Returns `amount` of the class resource a follow-up refunds.
    pub(crate) fn refund(&mut self, player_id: PlayerId, amount: u16) {
        if amount == 0 {
            return;
        }
        self.update_player(player_id, |player| {
            if let Some(choice) = player.class {
                let level = player.level;
                player.resource.gain(choice.class.resource(), level, amount);
            }
        });
    }

    /// The shared ability checks in their fixed order (class, learned, the
    /// directed mode when `directed`, alive, stunned or held by a hit reaction, casting, global
    /// cooldown and cooldown, resource); `None` for an absent player.
    pub(crate) fn ready_ability(
        &self,
        player_id: PlayerId,
        ability: u32,
        directed: bool,
        waive_global_cooldown: bool,
    ) -> Option<Result<&'static Ability, ErrorCode>> {
        let player = self.players.get(&player_id)?;
        let Some(choice) = player.class else {
            return Some(Err(ErrorCode::NoClass));
        };
        let Some(ability) = learned(choice.class, player.level, AbilityId::new(ability)) else {
            return Some(Err(ErrorCode::NotLearned));
        };
        if self.technique_access(player_id, ability.id) == crate::apprenticeship::Access::Locked {
            return Some(Err(ErrorCode::NotLearned));
        }
        if directed && !crate::strike::has_directed_mode(ability.id) {
            return Some(Err(ErrorCode::NotLearned));
        }
        if !player.is_alive() {
            return Some(Err(ErrorCode::YouAreDead));
        }
        // A stagger or a fall holds the player's actions as a stun does (#1627).
        if has_kind(&player.auras, AuraKind::Stun) || self.held(EntityRef::Player(player_id)) {
            return Some(Err(ErrorCode::Stunned));
        }
        if player.cast.is_some() {
            return Some(Err(ErrorCode::AlreadyCasting));
        }
        // A wolf form (#957) uses only its own abilities, and its bite needs the shape.
        let shifted = has_kind(&player.auras, AuraKind::Shapeshift);
        if (shifted && !form_ability(ability.id)) || (!shifted && ability.id == ids::SAVAGE_BITE) {
            return Some(Err(ErrorCode::WrongForm));
        }
        if (player.global_cooldown > 0 && !waive_global_cooldown)
            || player
                .cooldowns
                .iter()
                .any(|cooldown| cooldown.ability == ability.id)
        {
            return Some(Err(ErrorCode::NotReady));
        }
        if player.resource.value < ability.cost {
            return Some(Err(ErrorCode::NotEnoughResource));
        }
        Some(Ok(ability))
    }

    /// Stops the player's own cast or channel; nothing happens without one.
    pub(crate) fn cancel_cast(&mut self, player_id: PlayerId) {
        self.interrupt_cast(EntityRef::Player(player_id), None, None);
    }

    /// Ends `unit`'s cast or channel early and reports it. A creature's
    /// interrupted ability waits at least `lockout` ticks.
    pub(crate) fn interrupt_cast(
        &mut self,
        unit: EntityRef,
        by: Option<EntityRef>,
        lockout: Option<u16>,
    ) -> bool {
        let cast = match unit {
            EntityRef::Player(player_id) => self
                .players
                .get_mut(&player_id)
                .and_then(|player| player.cast.take()),
            EntityRef::Creature(creature_id) => {
                self.creatures.get_mut(&creature_id).and_then(|creature| {
                    let cast = creature.cast.take();
                    // A broken horn call (#952) waits its whole cooldown, so no help comes.
                    let lockout = match cast.and_then(|cast| ability_by_id(cast.ability)) {
                        Some(ability) if ability.effect == AbilityEffect::SignalCall => {
                            Some(ability.cooldown)
                        }
                        _ => lockout,
                    };
                    if cast.is_some()
                        && let Some(lockout) = lockout
                    {
                        creature.ability_timer = creature.ability_timer.max(lockout);
                    }
                    cast
                })
            }
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        };
        let Some(cast) = cast else {
            return false;
        };
        self.notify_units(
            [by, Some(unit)],
            ZoneEvent::Interrupted {
                source: by,
                target: unit,
                ability: cast.ability,
            },
        );
        true
    }

    pub(crate) fn pay_and_cool_down(&mut self, player_id: PlayerId, ability: &Ability) {
        self.update_player(player_id, |player| {
            if let Some(choice) = player.class {
                player.resource.spend(choice.class.resource(), ability.cost);
            }
            if ability.cooldown > 0 {
                let cooldown = Cooldown {
                    ability: ability.id,
                    remaining: ability.cooldown,
                };
                match player
                    .cooldowns
                    .binary_search_by_key(&ability.id, |cooldown| cooldown.ability)
                {
                    Ok(index) => player.cooldowns[index] = cooldown,
                    Err(index) => player.cooldowns.insert(index, cooldown),
                }
            }
        });
    }

    /// The effect of a player's instant or completed cast; a free shot aims at `selection`, or
    /// else the player's selection, when it lies in the aim cone (#884).
    fn resolve_player_ability(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        target: Option<EntityRef>,
        selection: Option<EntityRef>,
        now: u64,
    ) -> Result<(), ZoneError> {
        let Some((facing, selected)) = self
            .players
            .get(&player_id)
            .map(|player| (player.facing, player.target))
        else {
            return Ok(());
        };
        let source = EntityRef::Player(player_id);
        self.notify_units(
            [Some(source), target],
            ZoneEvent::AbilityUsed {
                source,
                target,
                ability: ability.id,
            },
        );
        // A shot carries the effect: it lands when the projectile does (#286).
        if let Some(kind) = ability.projectile {
            return match target {
                Some(target) => self.shoot_at(source, target, kind, ability.id),
                None => {
                    let aim =
                        self.aimed_unit(player_id, ability, facing, selection.or(selected))?;
                    self.shoot_free(source, facing, kind, ability.id, aim)
                }
            };
        }
        self.apply_player_effect(player_id, ability, target, now)
    }

    /// What a player's ability does to `target` (or around the caster) when it lands.
    pub(crate) fn apply_player_effect(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        target: Option<EntityRef>,
        now: u64,
    ) -> Result<(), ZoneError> {
        self.apply_player_effect_scaled(player_id, ability, target, 100, now)
    }

    /// [`Self::apply_player_effect`] with a weapon strike dealing `percent` of its damage (a
    /// piercing shot's later hits, #291).
    pub(crate) fn apply_player_effect_scaled(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        target: Option<EntityRef>,
        percent: u32,
        now: u64,
    ) -> Result<(), ZoneError> {
        self.with_ability_attribution(EntityRef::Player(player_id), ability.id, |zone| {
            zone.resolve_apply_player_effect_scaled(player_id, ability, target, percent, now)
        })
    }

    fn resolve_apply_player_effect_scaled(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        target: Option<EntityRef>,
        percent: u32,
        now: u64,
    ) -> Result<(), ZoneError> {
        let Some(player) = self.players.get(&player_id) else {
            return Ok(());
        };
        let (level, max_health) = (player.level, player.max_health());
        let facing = player.facing;
        let (x, z) = crate::trig::direction(facing);
        // A unit standing exactly on a knockback's centre is pushed along the caster's facing.
        let fallback = [i64::from(x), i64::from(z)];
        let (melee, bonus) = (player.melee_damage(), u32::from(player.damage_bonus()));
        let source = EntityRef::Player(player_id);
        let aura = |amount: u16| {
            ability.aura().map(|spec| Aura {
                ability: ability.id,
                caster: source,
                remaining: spec.duration,
                amount,
            })
        };
        match ability.effect {
            AbilityEffect::WeaponStrike { .. } => {
                if let Some(victim) = target {
                    // A Sinister Strike from a creature's flank (#949).
                    let flank = if ability.id == crate::ability::ids::SINISTER_STRIKE {
                        self.flank_bearing(player_id, victim)?
                    } else {
                        None
                    };
                    let percent = if flank.is_some() {
                        percent * crate::FLANK_DAMAGE_PERCENT / 100
                    } else {
                        percent
                    };
                    // Its combos (#1771) answer the unit it lands on.
                    let payoff = self.combo_hit(player_id, ability, victim, now)?;
                    let amount = self.weapon_strike_amount(player_id, victim, ability.effect)
                        * percent
                        / 100;
                    let amount = self.stance_damage(player_id, target, payoff.scale(amount))?;
                    let before = self.struck_health(victim);
                    self.player_melee_hits(player_id, victim, amount, false, now)?;
                    let taken = before.saturating_sub(self.struck_health(victim));
                    self.combo_leech(player_id, ability, payoff, taken);
                    if let Some(bearing) = flank
                        && taken > 0
                    {
                        self.flank_landed(player_id, victim, bearing);
                    }
                }
            }
            AbilityEffect::Bash {
                lockout_ticks,
                knockback,
                ..
            } => {
                if let Some(victim) = target {
                    // The stun's interruption of a player's cast follows the
                    // action graph.
                    if !matches!(victim, EntityRef::Player(_)) || self.stun_cancels_cast() {
                        let horn = victim == EntityRef::Creature(crate::apprenticeship::SCOUT)
                            && self
                                .creatures
                                .get(&crate::apprenticeship::SCOUT)
                                .and_then(|c| c.cast)
                                .is_some_and(|cast| cast.ability == ids::SIGNAL_HORN);
                        let interrupted =
                            self.interrupt_cast(victim, Some(source), Some(lockout_ticks));
                        if horn && interrupted && ability.id == ids::SHIELD_BASH {
                            self.try_drill(player_id, crate::apprenticeship::Drill::SilenceHorn);
                        }
                    }
                    if let Some(stun) = aura(0) {
                        self.hostile_aura(player_id, victim, stun)?;
                    }
                    // Shield Bash and Gouge leave the target Exposed (#1771).
                    self.combo_hit(player_id, ability, victim, now)?;
                    let from = self.player_position(player_id)?;
                    self.knock_away(
                        victim,
                        [from.x, from.z],
                        fallback,
                        knockback,
                        Some(player_id),
                        crate::HitReaction::Knockback,
                    )?;
                }
            }
            AbilityEffect::HealOverTime { percent, .. } => {
                // A friendly heal (#303) lands on its target, scaled by the target's health.
                let (recipient, max_health) = match target {
                    Some(EntityRef::Player(id)) if ability.is_friendly() => (
                        EntityRef::Player(id),
                        self.players.get(&id).map_or(0, |unit| unit.max_health()),
                    ),
                    _ => (source, max_health),
                };
                let total = percent_of(max_health, u32::from(percent));
                if let Some(aura) = aura(u16::try_from(total).unwrap_or(u16::MAX)) {
                    self.put_aura(recipient, aura);
                }
            }
            AbilityEffect::Cleave { extra, radius } => {
                if let Some(victim) = target {
                    let centre = self.unit_position(victim)?;
                    let access = self.technique_access(player_id, ability.id);
                    let mut victims = vec![victim];
                    victims.extend(
                        self.living_hostiles_near(player_id, [centre[0], centre[2]], radius)?
                            .into_iter()
                            .filter(|&other| other != victim && access.permits(other))
                            .take(usize::from(extra)),
                    );
                    let mut landed = 0;
                    for victim in victims {
                        let before = crate::apprenticeship::Drill::Cleave
                            .target(victim)
                            .then(|| self.struck_health(victim));
                        // Each victim's own stance answers the blow (#884).
                        let amount = self.weapon_roll(victim, melee);
                        let amount = self.stance_damage(player_id, Some(victim), amount)?;
                        self.player_melee_hits(player_id, victim, amount, false, now)?;
                        if before.is_some_and(|before| self.struck_health(victim) < before) {
                            landed += 1;
                        }
                    }
                    if landed >= 2 {
                        self.try_drill(player_id, crate::apprenticeship::Drill::Cleave);
                    }
                }
            }
            AbilityEffect::DamageOverTime {
                base,
                per_level,
                duration,
                period,
            } => {
                let total = scaled(base, per_level, level);
                if let (Some(victim), Some(aura)) = (target, aura(total)) {
                    self.hostile_aura(player_id, victim, aura)?;
                    // The opener lands at once (#884): one pulse's worth plus the stat bonus,
                    // on top of the damage over time.
                    let pulses = duration.checked_div(period).unwrap_or(1);
                    let opener = u32::from(total / pulses.max(1)) + bonus;
                    self.combo_damage(player_id, ability, victim, opener, now)?;
                }
            }
            AbilityEffect::Snare { percent, .. } => {
                if let (Some(victim), Some(aura)) = (target, aura(percent)) {
                    self.hostile_aura(player_id, victim, aura)?;
                    self.combo_hit(player_id, ability, victim, now)?;
                }
            }
            AbilityEffect::Root { .. } => {
                if let (Some(victim), Some(root)) = (target, aura(0)) {
                    self.hostile_aura(player_id, victim, root)?;
                    self.combo_hit(player_id, ability, victim, now)?;
                }
            }
            AbilityEffect::Haste { percent, .. } => {
                if let Some(aura) = aura(percent) {
                    self.put_aura(source, aura);
                }
            }
            // Wolf Form (#957) takes the shape, or in the shape returns to caster form.
            AbilityEffect::Shapeshift { speed, .. } => {
                let shape = self.players.get_mut(&player_id).and_then(|player| {
                    let slot = player
                        .auras
                        .iter()
                        .position(|aura| aura.kind() == Some(AuraKind::Shapeshift))?;
                    Some(player.auras.remove(slot))
                });
                if let Some(shape) = shape {
                    self.notify_units(
                        [Some(source), None],
                        ZoneEvent::AuraRemoved {
                            source,
                            target: source,
                            ability: shape.ability,
                        },
                    );
                } else if let Some(aura) = aura(speed) {
                    self.put_aura(source, aura);
                }
            }
            AbilityEffect::Bolt { damage, per_level } => {
                if let Some(victim) = target {
                    let amount = self
                        .stream(victim)
                        .inclusive(u32::from(damage[0]), u32::from(damage[1]))
                        + u32::from(scaled(0, per_level, level))
                        + bonus;
                    self.combo_damage(player_id, ability, victim, amount, now)?;
                }
            }
            AbilityEffect::Nova {
                damage,
                per_level,
                radius,
                ..
            } => {
                let centre = self.player_position(player_id)?;
                for victim in self.living_hostiles_near(player_id, [centre.x, centre.z], radius)? {
                    let amount = self
                        .stream(victim)
                        .inclusive(u32::from(damage[0]), u32::from(damage[1]))
                        + u32::from(scaled(0, per_level, level))
                        + bonus;
                    self.combo_damage(player_id, ability, victim, amount, now)?;
                    if let Some(root) = aura(0) {
                        self.hostile_aura(player_id, victim, root)?;
                    }
                }
            }
            AbilityEffect::Absorb {
                base, per_level, ..
            } => {
                if let Some(aura) = aura(scaled(base, per_level, level)) {
                    let recipient = match target {
                        Some(friend @ EntityRef::Player(_)) if ability.is_friendly() => friend,
                        _ => source,
                    };
                    self.put_aura(recipient, aura);
                }
            }
            AbilityEffect::Blast {
                damage,
                per_level,
                radius,
                knockback,
            } => {
                if let Some(target) = target {
                    let centre = self.unit_position(target)?;
                    // A combo on the unit it is aimed at (Shatter, #1771) scales the whole blast.
                    let payoff = self.combo_hit(player_id, ability, target, now)?;
                    self.detonate(
                        Detonation {
                            attacker: player_id,
                            source: None,
                            centre,
                            radius,
                            damage: damage.map(|amount| {
                                u16::try_from(payoff.scale(amount.into())).unwrap_or(u16::MAX)
                            }),
                            bonus: payoff.scale(u32::from(scaled(0, per_level, level)) + bonus),
                            knockback,
                            fallback,
                        },
                        now,
                    )?;
                }
            }
            AbilityEffect::Charge { knockback } => {
                if let Some(target) = target {
                    self.charge(source, target, knockback);
                }
            }
            AbilityEffect::Cone {
                damage,
                per_level,
                range,
                half_angle,
                percent,
                ..
            } => {
                for victim in self.cone_victims(player_id, range, half_angle)? {
                    let amount = self
                        .stream(victim)
                        .inclusive(u32::from(damage[0]), u32::from(damage[1]))
                        + u32::from(scaled(0, per_level, level))
                        + bonus;
                    self.combo_damage(player_id, ability, victim, amount, now)?;
                    if let Some(snare) = aura(percent) {
                        self.hostile_aura(player_id, victim, snare)?;
                    }
                }
            }
            AbilityEffect::Chain {
                damage,
                per_level,
                jumps,
                radius,
            } => {
                if let Some(first) = target {
                    // Its combos read the first unit (#1771): a rooted one conducts a jump more.
                    let payoff = self.combo_hit(player_id, ability, first, now)?;
                    let jumps = jumps.saturating_add(payoff.extra_jumps);
                    for victim in self.chain_victims(player_id, first, jumps, radius)? {
                        let amount = self
                            .stream(victim)
                            .inclusive(u32::from(damage[0]), u32::from(damage[1]))
                            + u32::from(scaled(0, per_level, level))
                            + bonus;
                        let amount = if victim == first {
                            payoff.scale(amount)
                        } else {
                            amount
                        };
                        self.player_damages_unit(player_id, victim, amount, false, now)?;
                    }
                }
            }
            AbilityEffect::Summon { .. } | AbilityEffect::Companion { .. } => {
                self.raise_minion(player_id, ability.id)?;
            }
            AbilityEffect::RaiseDead { .. } => {
                if let Some(EntityRef::Creature(corpse)) = target
                    && self.spend_corpse(corpse).is_some()
                {
                    self.raise_minion(player_id, ability.id)?;
                }
            }
            AbilityEffect::CorpseBurst {
                damage,
                per_level,
                radius,
            } => {
                if let Some(EntityRef::Creature(corpse)) = target
                    && let Some(centre) = self.spend_corpse(corpse)
                {
                    self.detonate(
                        Detonation {
                            attacker: player_id,
                            source: None,
                            centre,
                            radius,
                            damage,
                            bonus: u32::from(scaled(0, per_level, level)) + bonus,
                            knockback: 0,
                            fallback,
                        },
                        now,
                    )?;
                }
            }
            AbilityEffect::SummonTerrain { kind } => {
                self.raise_summoned_terrain(player_id, kind, now)?;
            }
            AbilityEffect::Leap { distance, .. } => {
                self.leap(source, facing, distance, ability.id)?;
            }
            AbilityEffect::Hook { damage, per_level } => {
                if let Some(victim) = target {
                    let amount = self
                        .stream(victim)
                        .inclusive(u32::from(damage[0]), u32::from(damage[1]))
                        + u32::from(scaled(0, per_level, level))
                        + bonus;
                    self.player_damages_unit(player_id, victim, amount, false, now)?;
                    let from = self.player_position(player_id)?;
                    self.pull(victim, [from.x, from.z])?;
                }
            }
            AbilityEffect::Blink { distance } => {
                self.blink(player_id, distance)?;
            }
            // Divine Reckoning (#936) converts and consumes only its target's stored harm.
            AbilityEffect::Reckoning { .. } => {
                if let Some(victim) = target {
                    let amount = self.consume_harm(player_id, victim);
                    self.player_damages_unit(player_id, victim, amount, false, now)?;
                }
            }
            // Blizzard, Lightning Beam and Drain Life pulse while they channel; bandages and
            // stomps and horn calls are creature-only; a flask's splash lands where it shatters.
            AbilityEffect::Blizzard { .. }
            | AbilityEffect::Beam { .. }
            | AbilityEffect::Drain { .. }
            | AbilityEffect::Bandage { .. }
            | AbilityEffect::Stomp { .. }
            | AbilityEffect::Smash { .. }
            | AbilityEffect::Splash { .. }
            | AbilityEffect::Smoke { .. }
            | AbilityEffect::SignalCall
            | AbilityEffect::Status { .. } => {}
        }
        Ok(())
    }

    /// A player's thrown flask or bomb burst at `centre` (#290): a blast detonates there like
    /// Fire Blast; a splash puts its damage over time on every hostile unit within reach that
    /// the centre can see. Walls between centre and unit shield it.
    pub(crate) fn player_burst(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        centre: [i32; 3],
        now: u64,
    ) -> Result<(), ZoneError> {
        self.with_ability_attribution(EntityRef::Player(player_id), ability.id, |zone| {
            zone.resolve_player_burst(player_id, ability, centre, now)
        })
    }

    fn resolve_player_burst(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        centre: [i32; 3],
        now: u64,
    ) -> Result<(), ZoneError> {
        let Some(player) = self.players.get(&player_id) else {
            return Ok(());
        };
        let level = player.level;
        let bonus = u32::from(player.damage_bonus());
        let (x, z) = crate::trig::direction(player.facing);
        match ability.effect {
            AbilityEffect::Blast {
                damage,
                per_level,
                radius,
                knockback,
            } => self.detonate(
                Detonation {
                    attacker: player_id,
                    source: None,
                    centre,
                    radius,
                    damage,
                    bonus: u32::from(scaled(0, per_level, level)) + bonus,
                    knockback,
                    fallback: [i64::from(x), i64::from(z)],
                },
                now,
            ),
            AbilityEffect::Splash {
                base,
                per_level,
                radius,
                ..
            } => {
                let Some(spec) = ability.aura() else {
                    return Ok(());
                };
                let players =
                    self.content.player_combat_policy() == crate::PlayerCombatPolicy::FreeForAll;
                for (victim, _) in self.blast_victims(centre, radius, players)? {
                    if matches!(victim, EntityRef::Player(id) if !self.players_are_hostile(player_id, id))
                    {
                        continue;
                    }
                    // Venom Flask detonates the thrower's own Poisoned Blade (#1771).
                    self.combo_hit(player_id, ability, victim, now)?;
                    let aura = Aura {
                        ability: ability.id,
                        caster: EntityRef::Player(player_id),
                        remaining: spec.duration,
                        amount: scaled(base, per_level, level),
                    };
                    self.hostile_aura(player_id, victim, aura)?;
                }
                Ok(())
            }
            // A smoke bomb (#949) leaves its cloud where it shattered.
            AbilityEffect::Smoke { radius, duration } => {
                self.raise_smoke(player_id, centre, radius, duration, now);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A weapon strike's damage against `victim`: weapon damage × numerator / denominator +
    /// bonus; zero for any other effect.
    pub(crate) fn weapon_strike_amount(
        &mut self,
        player_id: PlayerId,
        victim: EntityRef,
        effect: AbilityEffect,
    ) -> u32 {
        if !matches!(effect, AbilityEffect::WeaponStrike { .. }) {
            return 0;
        }
        let Some(melee) = self
            .players
            .get(&player_id)
            .map(super::zone::PlayerState::melee_damage)
        else {
            return 0;
        };
        let weapon = self.weapon_roll(victim, melee);
        weapon_strike_damage(weapon, effect)
    }

    /// Weapon damage against `victim`: one uniform draw in the player's melee range.
    fn weapon_roll(&mut self, victim: EntityRef, [low, high]: [u16; 2]) -> u32 {
        self.stream(victim)
            .inclusive(u32::from(low), u32::from(high))
    }

    /// Living creatures whose bodies lie within `radius` of `centre`, in
    /// `EntityRef` order.
    fn living_creatures_near(
        &self,
        centre: [i32; 2],
        radius: i32,
    ) -> Result<Vec<CreatureId>, ZoneError> {
        let mut found = Vec::new();
        for entity in self.interest.near(
            centre[0],
            centre[1],
            radius + crate::hurt_volume::HURT_BROAD_UNITS,
        ) {
            let EntityRef::Creature(creature_id) = entity else {
                continue;
            };
            if !self
                .creatures
                .get(&creature_id)
                .is_some_and(|creature| creature.is_alive())
            {
                continue;
            }
            // An area catches a body any of whose volumes it reaches (#1539).
            if self.hurt_within_xz(entity, centre, radius) {
                found.push(creature_id);
            }
        }
        Ok(found)
    }

    /// Eligible opponents and creatures, in stable entity order. Safe-world creature order is unchanged.
    fn living_hostiles_near(
        &self,
        attacker: PlayerId,
        centre: [i32; 2],
        radius: i32,
    ) -> Result<Vec<EntityRef>, ZoneError> {
        let mut found = Vec::new();
        for (&victim, player) in &self.players {
            if self.players_are_hostile(attacker, victim) && player.is_alive() {
                let unit = EntityRef::Player(victim);
                // Any of its volumes within the area (#1539).
                if self.hurt_within_xz(unit, centre, radius)
                    && self.line_of_sight(EntityRef::Player(attacker), unit)?
                {
                    found.push(unit);
                }
            }
        }
        found.extend(
            self.living_creatures_near(centre, radius)?
                .into_iter()
                .map(EntityRef::Creature),
        );
        found.retain(|unit| !self.training_blocks(EntityRef::Player(attacker), *unit));
        Ok(found)
    }

    /// One explosion (#287, #288): every victim the centre can see within `radius` takes
    /// `damage` (inclusive) + `bonus` and is knocked `knockback` units away, both falling off
    /// linearly to half at the edge; walls between centre and victim shield it. Creatures and
    /// props take the damage from `attacker`. With an exploding `source` (an explosive barrel)
    /// living players within reach are hurt by that source too.
    pub(crate) fn detonate(&mut self, blast: Detonation, now: u64) -> Result<(), ZoneError> {
        self.resolve_detonation(blast, now, None)
    }

    pub(crate) fn resolve_detonation(
        &mut self,
        blast: Detonation,
        now: u64,
        leap: Option<AbilityId>,
    ) -> Result<(), ZoneError> {
        let Detonation {
            attacker,
            source,
            centre,
            radius,
            damage,
            bonus,
            knockback,
            fallback,
        } = blast;
        let access = leap.map_or(crate::apprenticeship::Access::Known, |id| {
            self.technique_access(attacker, id)
        });
        if access == crate::apprenticeship::Access::Locked {
            return Ok(());
        }
        let mut landed = 0;
        for (victim, distance) in self.blast_victims(
            centre,
            radius,
            source.is_some()
                || self.content.player_combat_policy() == crate::PlayerCombatPolicy::FreeForAll,
        )? {
            if !access.permits(victim) || self.training_blocks(EntityRef::Player(attacker), victim)
            {
                continue;
            }
            if source.is_none()
                && matches!(victim, EntityRef::Player(id) if !self.players_are_hostile(attacker, id))
            {
                continue;
            }
            let share = blast_share(distance, radius);
            let roll = self
                .stream(victim)
                .inclusive(u32::from(damage[0]), u32::from(damage[1]))
                + bonus;
            let amount = shared_amount(roll, share);
            let before = (leap == Some(ids::HEROIC_LEAP)
                && crate::apprenticeship::Drill::Leap.target(victim))
            .then(|| self.struck_health(victim));
            match (victim, source) {
                (EntityRef::Creature(creature_id), _) => {
                    self.player_damages_creature(attacker, creature_id, amount, false, now)?;
                }
                (EntityRef::Player(player_id), Some(barrel)) => {
                    self.creature_damages_player(barrel, player_id, amount, false)?;
                }
                (EntityRef::Player(victim), None) => {
                    self.player_damages_unit(
                        attacker,
                        EntityRef::Player(victim),
                        amount,
                        false,
                        now,
                    )?;
                }
                _ => continue,
            }
            if before.is_some_and(|before| self.struck_health(victim) < before) {
                landed += 1;
            }
            if self.is_training_dummy(victim) {
                continue;
            }
            let push = shared_push(knockback, share);
            self.knock_away(
                victim,
                [centre[0], centre[2]],
                fallback,
                push,
                Some(attacker),
                crate::HitReaction::Knockback,
            )?;
        }
        if landed >= 2 {
            self.try_drill(attacker, crate::apprenticeship::Drill::Leap);
        }
        if self.practising(attacker) || matches!(access, crate::apprenticeship::Access::Exercise(_))
        {
            return Ok(());
        }
        // Destructible pieces (#305) take the blast's top roll, after the units it reached.
        self.blast_pieces(centre, radius, u32::from(damage[1]) + bonus, now, attacker)?;
        // Summoned terrain (#293) takes the same blast.
        self.blast_summoned(centre, radius, u32::from(damage[1]) + bonus)
    }

    /// A large creature's stomp (#297): falloff damage and knockback, as a blast centred on the
    /// creature, to every living player within reach that it can see.
    fn stomp(&mut self, creature_id: CreatureId, stomp: Stomp) -> Result<(), ZoneError> {
        let source = EntityRef::Creature(creature_id);
        let centre = self.unit_position(source)?;
        let facing = self
            .creatures
            .get(&creature_id)
            .map_or(0, |creature| creature.facing);
        let (x, z) = crate::trig::direction(facing);
        let radius = stomp.radius.max(1);
        for (victim, distance) in self.blast_victims(centre, radius, true)? {
            let EntityRef::Player(player_id) = victim else {
                continue;
            };
            let share = blast_share(distance, radius);
            let roll = self.creature_roll(creature_id, stomp.damage, stomp.bonus);
            let amount = self.creature_scaled(creature_id, shared_amount(roll, share))?;
            self.creature_damages_player(creature_id, player_id, amount, false)?;
            let push = shared_push(stomp.knockback, share);
            self.knock_away(
                victim,
                [centre[0], centre[2]],
                [i64::from(x), i64::from(z)],
                push,
                None,
                crate::HitReaction::Shove,
            )?;
        }
        Ok(())
    }

    /// Living units within `radius` of the blast `centre` that it can see (#287): living
    /// players first when `players`, then living creatures, with their XZ distance. A static
    /// collider between centre and body shields a unit.
    fn blast_victims(
        &self,
        centre: [i32; 3],
        radius: i32,
        players: bool,
    ) -> Result<Vec<(EntityRef, i64)>, ZoneError> {
        let mut units = Vec::new();
        if players {
            let mut near: Vec<_> = self
                .interest
                .near(
                    centre[0],
                    centre[2],
                    radius + crate::hurt_volume::HURT_BROAD_UNITS,
                )
                .into_iter()
                .filter(|unit| match unit {
                    EntityRef::Player(id) => self.players.get(id).is_some_and(|p| p.is_alive()),
                    _ => false,
                })
                .collect();
            near.sort_unstable();
            units.extend(near);
        }
        units.extend(
            self.living_creatures_near([centre[0], centre[2]], radius)?
                .into_iter()
                .map(EntityRef::Creature),
        );
        let mut victims = Vec::new();
        for unit in units {
            let at = self.unit_position(unit)?;
            if !self.hurt_near(unit, [centre[0], centre[2]], radius) {
                continue;
            }
            // Measured to the nearest of its volumes (#1539), so a body half in the blast is caught.
            let Some(distance) =
                self.hurt_area_distance_squared(unit, [centre[0], centre[2]], radius)
            else {
                continue;
            };
            if self.sight_between(centre, at) {
                victims.push((unit, distance.isqrt()));
            }
        }
        Ok(victims)
    }

    /// Puts a player's aura on a creature: evading creatures ignore it,
    /// others engage the caster.
    pub(crate) fn hostile_aura(
        &mut self,
        player_id: PlayerId,
        target: EntityRef,
        aura: Aura,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Player(player_id);
        if !self.attackable_by_player(player_id, target) {
            return Ok(());
        }
        if let EntityRef::Creature(creature_id) = target
            && self.creature_evades(player_id, creature_id)
        {
            self.notify(player_id, ZoneEvent::Evade { source, target });
            return Ok(());
        }
        // A player's cast follows the action graph's stun interruption.
        if self
            .ability_kind(aura.ability)
            .is_some_and(|kind| kind == AuraKind::Stun)
            && (!matches!(target, EntityRef::Player(_)) || self.stun_cancels_cast())
        {
            self.interrupt_cast(target, Some(source), None);
        }
        self.put_aura(target, aura);
        if self.is_training_dummy(target) {
            return Ok(());
        }
        if let EntityRef::Creature(creature_id) = target
            && let Some(creature) = self.creatures.get_mut(&creature_id)
        {
            creature.combat_timer = COMBAT_LINGER_TICKS;
        }
        if let EntityRef::Player(victim) = target {
            self.update_player(victim, |player| player.combat_timer = COMBAT_LINGER_TICKS);
        }
        self.update_player(player_id, |player| {
            player.combat_timer = COMBAT_LINGER_TICKS;
        });
        if let EntityRef::Creature(creature_id) = target {
            self.engage(creature_id, source, true)?;
        }
        Ok(())
    }

    fn ability_kind(&self, ability: AbilityId) -> Option<AuraKind> {
        ability_by_id(ability)?.aura().map(|spec| spec.kind)
    }

    /// Adds or refreshes an aura on a unit and reports it; an aura it
    /// evicted from a full unit is reported removed.
    pub(crate) fn put_aura(&mut self, unit: EntityRef, aura: Aura) {
        let evicted = match unit {
            EntityRef::Player(player_id) => self
                .players
                .get_mut(&player_id)
                .and_then(|player| apply_aura(&mut player.auras, aura)),
            EntityRef::Creature(creature_id) => self
                .creatures
                .get_mut(&creature_id)
                .and_then(|creature| apply_aura(&mut creature.auras, aura)),
            EntityRef::Npc(_) | EntityRef::Minion(_) => return,
        };
        if let Some(evicted) = evicted {
            self.notify_units(
                [Some(evicted.caster), Some(unit)],
                ZoneEvent::AuraRemoved {
                    source: evicted.caster,
                    target: unit,
                    ability: evicted.ability,
                },
            );
        }
        self.notify_units(
            [Some(aura.caster), Some(unit)],
            ZoneEvent::AuraApplied {
                source: aura.caster,
                target: unit,
                ability: aura.ability,
                ticks: aura.remaining,
            },
        );
    }

    /// Removes every aura `caster` put on any unit, without events: its
    /// caster died or left.
    pub(crate) fn forget_caster(&mut self, caster: EntityRef) {
        for player in self.players.values_mut() {
            player.auras.retain(|aura| aura.caster != caster);
        }
        // A creature with any aura holds its aura bit (#1086), so only those are read.
        self.creatures.update_active_where(
            Activity::Auras,
            |creature| creature.auras.iter().any(|aura| aura.caster == caster),
            |creature| creature.auras.retain(|aura| aura.caster != caster),
        );
    }

    /// Reports `event` to the players among `units`; when there are none,
    /// to the players engaged with the creatures among them.
    pub(crate) fn notify_units(&mut self, units: [Option<EntityRef>; 2], event: ZoneEvent) {
        let mut recipients: BTreeSet<PlayerId> = units
            .iter()
            .flatten()
            .filter_map(|unit| match unit {
                EntityRef::Player(player_id) => Some(*player_id),
                _ => None,
            })
            .collect();
        if recipients.is_empty() {
            for unit in units.iter().flatten() {
                if let EntityRef::Creature(creature_id) = unit
                    && let Some(creature) = self.creatures.get(creature_id)
                {
                    recipients.extend(creature.threat.iter().filter_map(
                        |entry| match entry.entity {
                            EntityRef::Player(player_id) => Some(player_id),
                            _ => None,
                        },
                    ));
                }
            }
        }
        if matches!(
            event,
            ZoneEvent::CastStarted { .. }
                | ZoneEvent::AbilityUsed { .. }
                | ZoneEvent::StrikeSwept { .. }
                | ZoneEvent::SwingBegan { .. }
                | ZoneEvent::Clashed { .. }
                | ZoneEvent::Interrupted { .. }
        ) {
            let refs: Vec<_> = units.iter().flatten().copied().collect();
            self.notify_observers(&refs, &recipients, event);
        }
        for player_id in recipients {
            self.notify(player_id, event);
        }
    }

    /// The body (or corpse) centre of a unit.
    pub(crate) fn unit_position(&self, unit: EntityRef) -> Result<[i32; 3], ZoneError> {
        match unit {
            EntityRef::Player(player_id) => {
                let position = self.player_position(player_id)?;
                Ok([position.x, position.y, position.z])
            }
            EntityRef::Creature(creature_id) => {
                let creature = self
                    .creatures
                    .get(&creature_id)
                    .ok_or_else(|| ZoneError::new("unknown creature"))?;
                self.creature_position(creature_id, creature)?
                    .ok_or_else(|| ZoneError::new("creature is despawned"))
            }
            EntityRef::Npc(npc_id) => self
                .npc_feet(npc_id)
                .map(|feet| [feet[0], 0, feet[1]])
                .ok_or_else(|| ZoneError::new("unknown npc")),
            EntityRef::Minion(_) => {
                let position = self
                    .world
                    .body(crate::entity::body_id(unit))
                    .ok_or_else(|| ZoneError::new("minion physics body is missing"))?
                    .position();
                Ok([position.x, position.y, position.z])
            }
        }
    }

    /// Whether no static content collider lies on the straight segment between the two units'
    /// body centres. Physics owns the deterministic ray query; units never block each other.
    pub(crate) fn line_of_sight(&self, from: EntityRef, to: EntityRef) -> Result<bool, ZoneError> {
        Ok(self.sight_between(self.unit_position(from)?, self.unit_position(to)?))
    }

    /// Whether no static content collider lies on the straight segment from `from` to `to`
    /// (units): line of sight, blast cover and rewound-swing cover share it (#1263).
    pub(crate) fn sight_between(&self, from: [i32; 3], to: [i32; 3]) -> bool {
        !self.world.segment_blocked(
            crate::physics::Vec3i::new(from[0], from[1], from[2]),
            crate::physics::Vec3i::new(to[0] - from[0], to[1] - from[1], to[2] - from[2]),
            |body| body.0 < crate::entity::PLAYER_BODY_BASE,
        )
    }

    /// A creature special's damage before falloff (#1263): a roll in `damage` from the
    /// creature's own stream, plus `bonus`.
    fn creature_roll(&mut self, creature_id: CreatureId, damage: [u16; 2], bonus: u32) -> u32 {
        self.stream(EntityRef::Creature(creature_id))
            .inclusive(u32::from(damage[0]), u32::from(damage[1]))
            + bonus
    }

    /// `amount` of a creature's special as it lands: a boss hits harder under a larger
    /// attempt's locked profile (#276); any other creature's is unchanged.
    fn creature_scaled(&self, creature_id: CreatureId, amount: u32) -> Result<u32, ZoneError> {
        let Some(creature) = self.creatures.get(&creature_id) else {
            return Ok(amount);
        };
        let (spawn, _) = Self::creature_content(&self.content, creature_id)?;
        Ok(creature.scale_damage(&self.content, spawn.template, amount))
    }

    /// The same eligibility check applies to a selected ally and a reticle candidate.
    pub(crate) fn ally_refusal(
        &self,
        caster: PlayerId,
        ally: PlayerId,
        reach: i32,
    ) -> Result<Option<ErrorCode>, ZoneError> {
        let source = EntityRef::Player(caster);
        let target = EntityRef::Player(ally);
        if caster == ally
            || self.players_are_hostile(caster, ally)
            || !self.players.get(&ally).is_some_and(|unit| unit.is_alive())
            || self.combat_blocked(source, target)
            || !self.visible_to(caster, target)?
        {
            return Ok(Some(ErrorCode::InvalidTarget));
        }
        if self.unit_distance_squared(source, target)? > i64::from(reach).pow(2) {
            return Ok(Some(ErrorCode::OutOfRange));
        }
        Ok((!self.line_of_sight(source, target)?).then_some(ErrorCode::LineOfSight))
    }

    fn unit_distance_squared(&self, from: EntityRef, to: EntityRef) -> Result<i64, ZoneError> {
        let from = self.unit_position(from)?;
        let to = self.unit_position(to)?;
        Ok(xz_distance_squared([from[0], from[2]], [to[0], to[2]]))
    }

    /// Step 6, first part: global cooldowns, cooldowns and casts of players,
    /// then creature ability timers and casts, in ID order.
    pub(crate) fn advance_casts(&mut self, now: u64) -> Result<(), ZoneError> {
        let players: Vec<_> = self.players.keys().copied().collect();
        for player_id in players {
            self.check_training_exit(player_id);
            let Some(player) = self.players.get_mut(&player_id) else {
                continue;
            };
            player.global_cooldown = player.global_cooldown.saturating_sub(1);
            for cooldown in &mut player.cooldowns {
                cooldown.remaining = cooldown.remaining.saturating_sub(1);
            }
            player.cooldowns.retain(|cooldown| cooldown.remaining > 0);
            player.reset_cooldown = player.reset_cooldown.saturating_sub(1);
            let Some(mut cast) = player.cast else {
                continue;
            };
            self.tick_work.player_casts_advanced += 1;
            let ability = ability_by_id(cast.ability)
                .ok_or_else(|| ZoneError::new("cast names an unknown ability"))?;
            cast.elapsed += 1;
            let done = cast.elapsed >= ability.cast.ticks();
            player.cast = (!done).then_some(cast);
            let level = player.level;
            // Channels scale with the caster's primary stat like every other spell (#884).
            let bonus = u32::from(player.damage_bonus());
            self.with_ability_attribution(EntityRef::Player(player_id), ability.id, |zone| {
                match (ability.effect, cast.point) {
                    (
                        AbilityEffect::Blizzard {
                            damage,
                            per_level,
                            radius,
                            period,
                        },
                        Some(point),
                    ) => {
                        if period > 0 && cast.elapsed % period == 0 {
                            for victim in zone.living_hostiles_near(player_id, point, radius)? {
                                let amount = zone
                                    .stream(victim)
                                    .inclusive(u32::from(damage[0]), u32::from(damage[1]))
                                    + u32::from(scaled(0, per_level, level))
                                    + bonus;
                                zone.combo_damage(player_id, ability, victim, amount, now)?;
                            }
                        }
                    }
                    (AbilityEffect::Beam { length, period, .. }, Some(_)) => {
                        // The beam follows the caster's facing every tick; its point is where it ends.
                        let trace = zone.trace_beam(player_id, length)?;
                        if !done {
                            zone.update_player(player_id, |player| {
                                if let Some(cast) = &mut player.cast {
                                    cast.point = Some(trace.end);
                                }
                            });
                        }
                        if period > 0 && cast.elapsed % period == 0 {
                            zone.beam_pulse(player_id, ability, &trace, level, now)?;
                        }
                    }
                    (
                        AbilityEffect::Drain {
                            damage,
                            per_level,
                            period,
                        },
                        Some(_),
                    ) => {
                        if period > 0 && cast.elapsed % period == 0 {
                            let roll = [damage[0], damage[1]].map(|d| scaled(d, per_level, level));
                            zone.drain_pulse(player_id, ability, cast.target, roll, bonus, now)?;
                        }
                    }
                    _ if done => zone.complete_player_cast(player_id, ability, cast, now)?,
                    _ => {}
                }
                Ok::<_, ZoneError>(())
            })?;
        }
        // Only creatures whose cast bit is set (#1086): one neither casting nor waiting on its
        // ability would change nothing.
        let mut after = None;
        while let Some(creature_id) = self.creatures.next_active(Activity::Cast, after) {
            after = Some(creature_id);
            self.tick_work.creatures_visited += 1;
            self.advance_creature_cast(creature_id)?;
            if self.creatures.get(&creature_id).is_none_or(cast_quiet) {
                self.creatures.settle(Activity::Cast, creature_id);
            }
        }
        Ok(())
    }

    /// One Drain Life pulse (#301): `damage` plus the stat `bonus` to the channel's target, and
    /// the caster heals by the health it lost. A target that died, left sight or range breaks the
    /// channel instead.
    fn drain_pulse(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        target: Option<EntityRef>,
        damage: [u16; 2],
        bonus: u32,
        now: u64,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Player(player_id);
        let reach = i64::from(ability.range.reach().unwrap_or(0));
        let holds = match target {
            Some(target) if self.attackable_by_player(player_id, target) => {
                self.unit_distance_squared(source, target)? <= reach.pow(2)
                    && self.line_of_sight(source, target)?
            }
            _ => false,
        };
        let Some(target) = target.filter(|_| holds) else {
            self.update_player(player_id, |player| player.cast = None);
            self.notify_units(
                [Some(source), None],
                ZoneEvent::Interrupted {
                    source: None,
                    target: source,
                    ability: ability.id,
                },
            );
            return Ok(());
        };
        let before = self.unit_health(target);
        let amount = self
            .stream(target)
            .inclusive(u32::from(damage[0]), u32::from(damage[1]))
            + bonus;
        // A combo's leech (Drain Life on its own Corruption, #1771) heals on top of the drain.
        let payoff = self.combo_hit(player_id, ability, target, now)?;
        self.player_damages_unit(player_id, target, payoff.scale(amount), false, now)?;
        let drained = before.saturating_sub(self.unit_health(target));
        let healed = drained + drained * payoff.leech_percent / 100;
        if healed > 0 {
            self.heal_player(player_id, source, ability.id, healed);
        }
        Ok(())
    }

    fn unit_health(&self, unit: EntityRef) -> u32 {
        match unit {
            EntityRef::Player(id) => self.players.get(&id).map_or(0, |player| player.health),
            EntityRef::Creature(id) => self.creatures.get(&id).map_or(0, |unit| unit.health),
            EntityRef::Minion(id) => self.minions.get(&id).map_or(0, |minion| minion.health),
            EntityRef::Npc(_) => 0,
        }
    }

    fn complete_player_cast(
        &mut self,
        player_id: PlayerId,
        ability: &Ability,
        cast: CastState,
        now: u64,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Player(player_id);
        let target_alive = cast
            .target
            .is_none_or(|target| self.attackable_by_player(player_id, target));
        if !target_alive {
            self.notify_units(
                [Some(source), None],
                ZoneEvent::Interrupted {
                    source: None,
                    target: source,
                    ability: ability.id,
                },
            );
            return Ok(());
        }
        if let Some(target) = cast.target
            && matches!(ability.range, AbilityRange::Units(_))
            && !self.line_of_sight(source, target)?
        {
            self.notify(
                player_id,
                ZoneEvent::Error {
                    code: ErrorCode::LineOfSight,
                    target: Some(target),
                },
            );
            return Ok(());
        }
        let affordable = self
            .players
            .get(&player_id)
            .is_some_and(|player| player.resource.value >= ability.cost);
        if !affordable {
            self.notify(
                player_id,
                ZoneEvent::Error {
                    code: ErrorCode::NotEnoughResource,
                    target: cast.target,
                },
            );
            return Ok(());
        }
        // A minion whose spot was taken or left behind while it was cast (#1723) does not rise,
        // and nothing is paid.
        if matches!(
            ability.effect,
            AbilityEffect::Summon { .. } | AbilityEffect::Companion { .. }
        ) && self.raise_spot(player_id, ability.id)?.is_none()
        {
            self.notify(
                player_id,
                ZoneEvent::Error {
                    code: ErrorCode::NoRoom,
                    target: None,
                },
            );
            return Ok(());
        }
        self.pay_and_cool_down(player_id, ability);
        self.resolve_player_ability(player_id, ability, cast.target, None, now)
    }

    fn advance_creature_cast(&mut self, creature_id: CreatureId) -> Result<(), ZoneError> {
        // Read first: a quiet creature keeps its stamp (#1086).
        if self.creatures.get(&creature_id).is_none_or(cast_quiet) {
            return Ok(());
        }
        let Some(creature) = self.creatures.get_mut(&creature_id) else {
            return Ok(());
        };
        let Some(mut cast) = creature.cast else {
            creature.ability_timer = creature.ability_timer.saturating_sub(1);
            return Ok(());
        };
        let ability = ability_by_id(cast.ability)
            .ok_or_else(|| ZoneError::new("cast names an unknown ability"))?;
        cast.elapsed += 1;
        if cast.elapsed < ability.cast.ticks() {
            creature.cast = Some(cast);
            return Ok(());
        }
        creature.cast = None;
        let source = EntityRef::Creature(creature_id);
        let level = creature.level;
        match ability.effect {
            AbilityEffect::Bolt { damage, per_level } => {
                let Some(target @ EntityRef::Player(player_id)) = cast.target else {
                    return Ok(());
                };
                if !self
                    .players
                    .get(&player_id)
                    .is_some_and(|player| player.is_alive())
                {
                    return Ok(());
                }
                self.restart_creature_ability(creature_id, ability);
                if !self.line_of_sight(source, target)? {
                    // The target stepped behind cover: the bolt fizzles.
                    self.notify_units(
                        [Some(source), Some(target)],
                        ZoneEvent::Interrupted {
                            source: None,
                            target: source,
                            ability: ability.id,
                        },
                    );
                    return Ok(());
                }
                self.notify_units(
                    [Some(source), Some(target)],
                    ZoneEvent::AbilityUsed {
                        source,
                        target: Some(target),
                        ability: ability.id,
                    },
                );
                // A shot carries the bolt: it lands when the projectile does (#286).
                if let Some(kind) = ability.projectile {
                    return self.shoot_at(source, target, kind, ability.id);
                }
                let roll =
                    self.creature_roll(creature_id, damage, u32::from(scaled(0, per_level, level)));
                let amount = self.creature_scaled(creature_id, roll)?;
                self.creature_damages_player(creature_id, player_id, amount, false)?;
            }
            AbilityEffect::Bandage { percent, .. } => {
                self.restart_creature_ability(creature_id, ability);
                self.notify_units(
                    [Some(source), None],
                    ZoneEvent::AbilityUsed {
                        source,
                        target: None,
                        ability: ability.id,
                    },
                );
                let content = Arc::clone(&self.content);
                let (_, template) = Self::creature_content(&content, creature_id)?;
                let Some(creature) = self.creatures.get_mut(&creature_id) else {
                    return Ok(());
                };
                let max_health = creature.max_health(&content, template);
                let healed = percent_of(max_health, u32::from(percent))
                    .min(max_health.saturating_sub(creature.health));
                creature.health += healed;
                self.notify_units(
                    [Some(source), None],
                    ZoneEvent::Healed {
                        source,
                        target: source,
                        ability: ability.id,
                        amount: u16::try_from(healed).unwrap_or(u16::MAX),
                    },
                );
            }
            AbilityEffect::Stomp {
                damage,
                per_level,
                radius,
                knockback,
            } => {
                self.restart_creature_ability(creature_id, ability);
                self.notify_units(
                    [Some(source), None],
                    ZoneEvent::AbilityUsed {
                        source,
                        target: None,
                        ability: ability.id,
                    },
                );
                self.stomp(
                    creature_id,
                    Stomp {
                        damage,
                        bonus: u32::from(scaled(0, per_level, level)),
                        radius,
                        knockback,
                    },
                )?;
            }
            // A signaler's completed horn call (#952) brings its partner.
            AbilityEffect::SignalCall => {
                self.restart_creature_ability(creature_id, ability);
                self.complete_signal_call(creature_id)?;
            }
            // The Redbrand Brute's Overhead Smash (#160): whoever still stands in the arc ahead
            // of it when the wind-up ends takes the blow and is knocked back.
            AbilityEffect::Smash {
                damage,
                per_level,
                range,
                half_angle,
                knockback,
            } => {
                self.restart_creature_ability(creature_id, ability);
                self.notify_units(
                    [Some(source), None],
                    ZoneEvent::AbilityUsed {
                        source,
                        target: None,
                        ability: ability.id,
                    },
                );
                let centre = self.unit_position(source)?;
                let facing = self
                    .creatures
                    .get(&creature_id)
                    .map_or(0, |creature| creature.facing);
                let (x, z) = crate::trig::direction(facing);
                let fallback = [i64::from(x), i64::from(z)];
                for victim in self.creature_cone_victims(creature_id, range, half_angle)? {
                    let EntityRef::Player(player_id) = victim else {
                        continue;
                    };
                    let roll = self.creature_roll(
                        creature_id,
                        damage,
                        u32::from(scaled(0, per_level, level)),
                    );
                    let amount = self.creature_scaled(creature_id, roll)?;
                    self.creature_damages_player(creature_id, player_id, amount, false)?;
                    self.knock_away(
                        victim,
                        [centre[0], centre[2]],
                        fallback,
                        knockback,
                        None,
                        crate::HitReaction::Shove,
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// A creature's shot of `ability` reached `victim` (#286), a player or a minion standing in
    /// its way (#295): its bolt damage lands.
    pub(crate) fn creature_effect_lands(
        &mut self,
        creature_id: CreatureId,
        victim: EntityRef,
        ability: &Ability,
    ) -> Result<(), ZoneError> {
        let AbilityEffect::Bolt { damage, per_level } = ability.effect else {
            return Ok(());
        };
        let level = self
            .creatures
            .get(&creature_id)
            .map_or(1, |creature| creature.level);
        let roll = self.creature_roll(creature_id, damage, u32::from(scaled(0, per_level, level)));
        let amount = self.creature_scaled(creature_id, roll)?;
        match victim {
            EntityRef::Player(player_id) => {
                self.creature_damages_player(creature_id, player_id, amount, false)
            }
            EntityRef::Minion(minion) => {
                self.damage_minion(EntityRef::Creature(creature_id), minion, amount, false)
            }
            EntityRef::Creature(_) | EntityRef::Npc(_) => Ok(()),
        }
    }

    /// The creature's ability waits its cooldown plus a 0–30 tick jitter.
    fn restart_creature_ability(&mut self, creature_id: CreatureId, ability: &Ability) {
        let jitter = self
            .stream(EntityRef::Creature(creature_id))
            .inclusive(0, u32::from(CREATURE_ABILITY_JITTER_TICKS));
        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.ability_timer = ability
                .cooldown
                .saturating_add(u16::try_from(jitter).unwrap_or(0));
        }
    }

    /// A creature engaging from idle waits a 0–30 tick jitter before its
    /// first ability use.
    pub(crate) fn arm_creature_ability(
        &mut self,
        creature_id: CreatureId,
    ) -> Result<(), ZoneError> {
        let content = Arc::clone(&self.content);
        let (spawn, _) = Self::creature_content(&content, creature_id)?;
        if content
            .creature_ability_of(creature_id, spawn.template)
            .is_none()
        {
            return Ok(());
        }
        let jitter = self
            .stream(EntityRef::Creature(creature_id))
            .inclusive(0, u32::from(CREATURE_ABILITY_JITTER_TICKS));
        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.ability_timer = u16::try_from(jitter).unwrap_or(0);
        }
        Ok(())
    }

    /// Step 2 for an engaged creature with a ready ability: starts its cast
    /// when the threat leader is in range (Muck Bolt) or its own health is
    /// low enough (Crude Bandage). Returns whether it is casting.
    pub(crate) fn try_creature_ability(
        &mut self,
        creature_id: CreatureId,
        leader: EntityRef,
        here: [i32; 2],
        leader_at: [i32; 2],
    ) -> Result<bool, ZoneError> {
        let content = Arc::clone(&self.content);
        let (spawn, template) = Self::creature_content(&content, creature_id)?;
        let Some(ability) = self
            .depths_boss_ability(creature_id)
            .or_else(|| content.creature_ability_of(creature_id, spawn.template))
            .and_then(ability_by_id)
        else {
            return Ok(false);
        };
        let Some(creature) = self.creatures.get(&creature_id) else {
            return Ok(false);
        };
        if creature.cast.is_some() {
            return Ok(true);
        }
        // A creature committed to a wound-up attack (#889) sees it through first: a cast would
        // drop it unlanded (#1000, a toad's hop cut off by its own spit). A beast winded after
        // its missed charge or heavy attack begins nothing, a cast neither (#1770, #1792): the
        // punish window stays open. A foe (#1916) fights by its foe's attacks alone.
        if creature.ability_timer > 0
            || creature.attack.is_some()
            || self.foe_rules(creature_id).is_some()
            || creature.winded > 0
            || has_kind(&creature.auras, AuraKind::Stun)
            || self.held(EntityRef::Creature(creature_id))
        {
            return Ok(false);
        }
        let target = match ability.effect {
            // A stomp (#297) lands around the creature once its leader stands within reach.
            AbilityEffect::Stomp { radius, .. } => {
                if !crate::reach::within_xz(here, leader_at, radius) {
                    return Ok(false);
                }
                None
            }
            // A signaler (#952) calls only while its partner idles, so one call brings one.
            AbilityEffect::SignalCall => {
                if !self.signal_partner_waits(creature_id) {
                    return Ok(false);
                }
                None
            }
            AbilityEffect::Bandage { below_percent, .. } => {
                let max_health = u64::from(creature.max_health(&content, template));
                if u64::from(creature.health) * 100 >= max_health * u64::from(below_percent) {
                    return Ok(false);
                }
                None
            }
            _ => {
                let reach = ability.range.reach().unwrap_or(0);
                if !crate::reach::within_xz(here, leader_at, reach)
                    || !self.line_of_sight(EntityRef::Creature(creature_id), leader)?
                {
                    return Ok(false);
                }
                Some(leader)
            }
        };
        if let Some(creature) = self.creatures.get_mut(&creature_id) {
            creature.cast = Some(CastState {
                ability: ability.id,
                elapsed: 0,
                target,
                point: None,
            });
        }
        self.boss_cast_started(creature_id);
        let source = EntityRef::Creature(creature_id);
        self.notify_units(
            [Some(source), target],
            ZoneEvent::CastStarted {
                source,
                target,
                ability: ability.id,
                ticks: ability.cast.ticks(),
            },
        );
        Ok(true)
    }

    /// Step 6, second part: every aura counts down in `(EntityRef, slot)`
    /// order; damage and heal over time pulse every period, and expired auras
    /// are removed.
    pub(crate) fn advance_auras(&mut self, now: u64) -> Result<(), ZoneError> {
        let mut units: Vec<EntityRef> = self
            .players
            .iter()
            .filter(|(_, player)| !player.auras.is_empty())
            .map(|(&id, _)| EntityRef::Player(id))
            .collect();
        // Only creatures whose aura bit is set (#1086); one without auras settles.
        let mut after = None;
        while let Some(id) = self.creatures.next_active(Activity::Auras, after) {
            after = Some(id);
            self.tick_work.creatures_visited += 1;
            if self
                .creatures
                .get(&id)
                .is_some_and(|creature| !creature.auras.is_empty())
            {
                units.push(EntityRef::Creature(id));
            } else {
                self.creatures.settle(Activity::Auras, id);
            }
        }
        for unit in units {
            // Each aura present at the start of the pass counts down once, in
            // slot order, even when a pulse removes others (a broken root, an
            // emptied shield, death): the pass follows identities, not indices.
            let keys: Vec<_> = self
                .unit_auras(unit)
                .map(|auras| {
                    auras
                        .iter()
                        .map(|aura| (aura.ability, aura.caster))
                        .collect()
                })
                .unwrap_or_default();
            for key in keys {
                let Some(auras) = self.unit_auras(unit) else {
                    break;
                };
                let Some(slot) = auras
                    .iter()
                    .position(|aura| (aura.ability, aura.caster) == key)
                else {
                    continue;
                };
                let current = &mut auras[slot];
                current.remaining = current.remaining.saturating_sub(1);
                let aura = *current;
                let spec = aura
                    .spec()
                    .ok_or_else(|| ZoneError::new("aura names an ability without an aura"))?;
                if aura.remaining == 0 {
                    auras.remove(slot);
                }
                let elapsed = spec.duration - aura.remaining;
                if spec.period > 0 && elapsed % spec.period == 0 {
                    let amount = pulse_amount(
                        aura.amount,
                        elapsed / spec.period,
                        spec.duration / spec.period,
                    );
                    self.pulse(unit, aura, spec.kind, amount, now)?;
                }
                if aura.remaining == 0 {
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
        Ok(())
    }

    fn unit_auras(&mut self, unit: EntityRef) -> Option<&mut Vec<Aura>> {
        match unit {
            EntityRef::Player(player_id) => self
                .players
                .get_mut(&player_id)
                .map(|player| &mut player.auras),
            EntityRef::Creature(creature_id) => self
                .creatures
                .get_mut(&creature_id)
                .map(|creature| &mut creature.auras),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        }
    }

    fn pulse(
        &mut self,
        unit: EntityRef,
        aura: Aura,
        kind: AuraKind,
        amount: u16,
        now: u64,
    ) -> Result<(), ZoneError> {
        self.with_ability_attribution(aura.caster, aura.ability, |zone| {
            zone.resolve_pulse(unit, aura, kind, amount, now)
        })
    }

    fn resolve_pulse(
        &mut self,
        unit: EntityRef,
        aura: Aura,
        kind: AuraKind,
        amount: u16,
        now: u64,
    ) -> Result<(), ZoneError> {
        match (kind, unit, aura.caster) {
            (AuraKind::DamageOverTime, EntityRef::Player(victim), EntityRef::Player(attacker)) => {
                self.player_damages_unit(
                    attacker,
                    EntityRef::Player(victim),
                    u32::from(amount),
                    false,
                    now,
                )
            }
            (
                AuraKind::DamageOverTime,
                EntityRef::Creature(creature_id),
                EntityRef::Player(player_id),
            ) => {
                self.player_damages_creature(player_id, creature_id, u32::from(amount), false, now)
            }
            (AuraKind::HealOverTime, EntityRef::Player(player_id), _) => {
                self.heal_player(player_id, aura.caster, aura.ability, u32::from(amount));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Heals a living player; half the effective amount becomes the healer's
    /// threat on every creature engaged with the healed player.
    pub(crate) fn heal_player(
        &mut self,
        player_id: PlayerId,
        healer: EntityRef,
        ability: AbilityId,
        amount: u32,
    ) {
        if ability == ids::RALLYING_CRY
            && healer == EntityRef::Player(player_id)
            && !self.rally_can_heal(player_id)
        {
            return;
        }
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if !player.is_alive() {
            return;
        }
        let healed = amount.min(player.max_health().saturating_sub(player.health));
        if healed == 0 {
            return;
        }
        player.health += healed;
        if ability == ids::RALLYING_CRY && healer == EntityRef::Player(player_id) {
            self.try_drill(player_id, crate::apprenticeship::Drill::Rally);
        }
        let healed_unit = EntityRef::Player(player_id);
        // An engaged creature always holds its swing bit (#1086), so only those are read.
        self.creatures.update_active_where(
            Activity::Swing,
            |creature| {
                creature.is_alive()
                    && creature.ai == CreatureAi::Engaged
                    && creature
                        .threat
                        .iter()
                        .any(|entry| entry.entity == healed_unit)
            },
            |creature| {
                creature.add_threat(healer, healed / 2);
                // Healing a player a boss fights is meaningful contribution (#276, 5.1.74).
                if let (EntityRef::Player(healer), Some(encounter)) =
                    (healer, creature.encounter.as_mut())
                {
                    encounter.contribute(healer);
                }
            },
        );
        if let EntityRef::Player(healer) = healer {
            self.gain_faith(healer, healed);
        }
        self.notify_units(
            [Some(healer), Some(healed_unit)],
            ZoneEvent::Healed {
                source: healer,
                target: healed_unit,
                ability,
                amount: u16::try_from(healed).unwrap_or(u16::MAX),
            },
        );
    }

    /// Damage breaks a root once its unbreakable start has passed.
    pub(crate) fn break_roots(&mut self, unit: EntityRef) {
        let breakable = |aura: &Aura| {
            matches!(
                ability_by_id(aura.ability).map(|ability| ability.effect),
                Some(
                    AbilityEffect::Nova {
                        unbreakable_ticks,
                        ..
                    } | AbilityEffect::Root {
                        unbreakable_ticks,
                        ..
                    }
                ) if aura.elapsed() >= unbreakable_ticks
            )
        };
        let auras = match unit {
            EntityRef::Player(player_id) => self
                .players
                .get_mut(&player_id)
                .map(|player| &mut player.auras),
            EntityRef::Creature(creature_id) => self
                .creatures
                .get_mut(&creature_id)
                .map(|creature| &mut creature.auras),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        };
        let Some(auras) = auras else {
            return;
        };
        let broken: Vec<Aura> = auras.iter().copied().filter(breakable).collect();
        auras.retain(|aura| !breakable(aura));
        for aura in broken {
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

    /// Absorb shields on a unit soak `amount` in slot order; an emptied
    /// shield is removed. Returns the damage left over.
    pub(crate) fn absorb(&mut self, unit: EntityRef, source: EntityRef, amount: u32) -> u32 {
        let auras = match unit {
            EntityRef::Player(player_id) => self
                .players
                .get_mut(&player_id)
                .map(|player| &mut player.auras),
            EntityRef::Creature(creature_id) => self
                .creatures
                .get_mut(&creature_id)
                .map(|creature| &mut creature.auras),
            EntityRef::Npc(_) | EntityRef::Minion(_) => None,
        };
        let Some(auras) = auras else {
            return amount;
        };
        let mut left = amount;
        let mut absorbed = 0_u32;
        let mut emptied = Vec::new();
        for aura in auras.iter_mut() {
            if left == 0 {
                break;
            }
            if aura.kind() != Some(AuraKind::Absorb) {
                continue;
            }
            let soaked = left.min(u32::from(aura.amount));
            aura.amount -= u16::try_from(soaked).unwrap_or(aura.amount);
            left -= soaked;
            absorbed += soaked;
            if aura.amount == 0 {
                emptied.push(*aura);
            }
        }
        auras.retain(|aura| aura.kind() != Some(AuraKind::Absorb) || aura.amount > 0);
        if absorbed > 0 {
            self.notify_units(
                [Some(source), Some(unit)],
                ZoneEvent::Absorbed {
                    source,
                    target: unit,
                    amount: u16::try_from(absorbed).unwrap_or(u16::MAX),
                },
            );
        }
        for aura in emptied {
            self.notify_units(
                [Some(aura.caster), Some(unit)],
                ZoneEvent::AuraRemoved {
                    source: aura.caster,
                    target: unit,
                    ability: aura.ability,
                },
            );
        }
        left
    }
}
