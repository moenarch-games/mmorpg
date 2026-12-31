//! Creature state: life cycle, threat table and spawning. Decisions live in
//! `ai`, combat in `combat`.

use std::sync::Arc;

use crate::physics::{RigidBody, Vec3i};

use crate::entity::body_id;
use crate::rng::ZoneRng;
use crate::snapshot::{CreatureAi, ThreatEntry};
use crate::zone::{LOOT_STREAM_SALT, physics_error, vector};
use crate::{
    CreatureId, CreatureSpawn, CreatureTemplate, CreatureTemplateId, EntityRef, ZoneError,
    ZoneSimulation,
};

/// Creatures chase at 5.7 m/s, slower than a running player.
pub const CREATURE_RUN_SPEED_UNITS_PER_SECOND: i32 = 570;
pub const CREATURE_RUN_SPEED_SUBUNITS_PER_TICK: i32 =
    crate::subunits_per_tick(CREATURE_RUN_SPEED_UNITS_PER_SECOND);
/// Wandering creatures walk at 40 % of their run speed, rounded.
pub const CREATURE_WALK_SPEED_UNITS_PER_SECOND: i32 = 240;
pub const CREATURE_WALK_SPEED_SUBUNITS_PER_TICK: i32 =
    crate::subunits_per_tick(CREATURE_WALK_SPEED_UNITS_PER_SECOND);
/// Evading creatures run home at 1.25 × their run speed, rounded up.
pub const CREATURE_EVADE_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(720);
/// Idle creatures wait 5–15 s between wander walks.
pub const WANDER_WAIT_TICKS: [u16; 2] = [crate::ticks_from_ms(5_000), crate::ticks_from_ms(15_000)];
/// A wander walk that has not arrived after 10 s gives up.
pub const WANDER_WALK_TIMEOUT_TICKS: u16 = crate::ticks_from_ms(10_000);
/// Aggro radius against a player of the same level (10 m) …
pub const AGGRO_RADIUS_UNITS: i32 = 1_000;
/// … changed by 1 m per level the creature is above (or below) the player …
pub const AGGRO_PER_LEVEL_UNITS: i32 = 100;
/// … and clamped to 5–20 m.
pub const AGGRO_MIN_RADIUS_UNITS: i32 = 500;
pub const AGGRO_MAX_RADIUS_UNITS: i32 = 2_000;
/// An ambusher (#889) starts a fight only with a player this close (4 m), whatever their levels.
pub const AMBUSH_RADIUS_UNITS: i32 = 400;
/// A territorial neutral (#997) takes a player this close (7 m) for a threat, whatever their
/// levels: far enough out for its charge to have room, near enough to watch it from.
pub const TERRITORY_RADIUS_UNITS: i32 = 700;
/// A badger (#998) takes a player this close (3 m) for a threat to its sett: only crowding the
/// burrow starts a fight, while a player passing a few metres off is left alone.
pub const SETT_RADIUS_UNITS: i32 = 300;
/// Idle creatures of the same family this close to an engaging one assist.
pub const ASSIST_RADIUS_UNITS: i32 = 800;
/// Beyond this XZ distance from its spawn point a creature evades.
pub const LEASH_RADIUS_UNITS: i32 = 4_000;
/// An evading creature still away from home after 10 s is moved home.
pub const EVADE_TIMEOUT_TICKS: u16 = crate::ticks_from_ms(10_000);
/// A creature within this XZ distance of its destination has arrived.
pub const ARRIVAL_RADIUS_UNITS: i32 = 20;
/// Threat table capacity; later attackers are not added when it is full.
pub const MAX_THREAT_ENTRIES: usize = 64;

/// Where a creature is in its life cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Life {
    /// Present with a physics body.
    Alive,
    /// A visible corpse without a body until `CORPSE_TICKS` after death.
    Corpse { died_at: u64, position: [i32; 3] },
    /// Gone until its template's respawn time after death.
    Despawned { died_at: u64 },
}

/// Authoritative state of one creature; template and spawn come from content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CreatureState {
    pub(crate) generation: u64,
    /// This life's own random stream (#861): its level, wander, swings, abilities and the
    /// rolls against it, so another spawn never shifts them.
    pub(crate) rng: ZoneRng,
    pub(crate) level: u8,
    pub(crate) health: u32,
    pub(crate) facing: u16,
    pub(crate) life: Life,
    pub(crate) ai: CreatureAi,
    /// Ordered by entity; at most [`MAX_THREAT_ENTRIES`].
    pub(crate) threat: Vec<ThreatEntry>,
    pub(crate) swing_timer: u16,
    /// A beast's attack winding up toward its bite (#889).
    pub(crate) attack: Option<crate::PendingAttack>,
    /// Its foe's state, when it fights on a skeleton under the fresh rules (#1916).
    pub(crate) foe: crate::FoeState,
    pub(crate) combat_timer: u16,
    /// Ticks it still guards its flank after one was struck (#949): it turns fast while standing.
    pub(crate) wary_ticks: u16,
    /// Ticks it still stands winded after a charge or heavy attack missed (#1770): it holds still,
    /// begins no attack and takes the punish window's extra damage.
    pub(crate) winded: u16,
    /// How its chase is going and the spots it gave up on (#1882).
    pub(crate) pursuit: crate::Pursuit,
    /// The first player who damaged it since it last reset.
    pub(crate) tapped_by: Option<crate::PlayerId>,
    /// Tick of the authoritative tap, for the current creature encounter only.
    pub(crate) claimed_at: Option<u64>,
    pub(crate) environmental_damage_until: u64,
    pub(crate) loot: Option<crate::LootRewards>,
    /// The tapper's party members who shared this corpse's loot eligibility at its death, in
    /// ascending ID order; empty while alive (#404, Atlas 5.3.6).
    pub(crate) loot_party: Vec<crate::PlayerId>,
    /// Ticks until its content-bound ability may be used again.
    pub(crate) ability_timer: u16,
    pub(crate) cast: Option<crate::CastState>,
    /// Auras in slot order.
    pub(crate) auras: Vec<crate::Aura>,
    /// A boss's current attempt (#276): locked scaling and contributors.
    pub(crate) encounter: Option<crate::BossEncounter>,
    /// A night raider's incident and march (#530); `None` for every other creature.
    pub(crate) raid: Option<crate::RaidMember>,
}

impl CreatureState {
    /// A bolt wind-up braces the stock between the hands until release or interruption.
    pub(crate) fn bracing_crossbow(&self) -> bool {
        self.cast
            .and_then(|cast| crate::ability_by_id(cast.ability))
            .is_some_and(|ability| ability.projectile == Some(crate::ProjectileKind::Bolt))
    }

    /// Public wind-up clock for a creature special. The target and outcome stay in the zone.
    pub(crate) fn special_progress(&self) -> Option<(u16, u16)> {
        let special = self.cast?;
        Some((
            special.elapsed,
            crate::ability_by_id(special.ability)?.cast.ticks(),
        ))
    }

    pub(crate) const fn is_alive(&self) -> bool {
        matches!(self.life, Life::Alive)
    }

    /// Maximum health under a boss attempt's locked profile (#276), else the template's.
    pub(crate) fn max_health(
        &self,
        content: &crate::ZoneContent,
        template: &crate::CreatureTemplate,
    ) -> u32 {
        let base = template.max_health(self.level);
        match (content.boss(template.id), &self.encounter) {
            (Some(rules), Some(encounter)) => encounter.scale_health(rules, base),
            _ => base,
        }
    }

    /// `amount` of its damage under a boss attempt's locked profile (#276).
    pub(crate) fn scale_damage(
        &self,
        content: &crate::ZoneContent,
        template: CreatureTemplateId,
        amount: u32,
    ) -> u32 {
        match (content.boss(template), &self.encounter) {
            (Some(rules), Some(encounter)) => encounter.scale_damage(rules, amount),
            _ => amount,
        }
    }

    /// The unit that currently leads the threat table: highest threat, ties
    /// to the lowest `EntityRef`.
    pub(crate) fn top_threat(&self) -> Option<EntityRef> {
        top_threat_of(self.threat.iter())
    }

    /// Adds `amount` threat for `entity`, inserting it when there is room.
    pub(crate) fn add_threat(&mut self, entity: EntityRef, amount: u32) {
        match self
            .threat
            .binary_search_by_key(&entity, |entry| entry.entity)
        {
            Ok(index) => {
                self.threat[index].threat = self.threat[index].threat.saturating_add(amount);
            }
            Err(index) if self.threat.len() < MAX_THREAT_ENTRIES => {
                self.threat.insert(
                    index,
                    ThreatEntry {
                        entity,
                        threat: amount,
                    },
                );
            }
            Err(_) => {}
        }
    }

    /// Back to rest: no cast, pending attack (#889), auras or pending ability timer. Death,
    /// the start of an evade and its end all reset this way.
    pub(crate) fn reset_abilities(&mut self) {
        self.attack = None;
        self.foe.rest();
        self.cast = None;
        self.auras.clear();
        self.ability_timer = 0;
    }

    /// A creature at rest for a new life or a reserved slot (#1261): nothing on its threat
    /// table, no timers, tap, loot, abilities, boss attempt or raid.
    pub(crate) const fn new(
        generation: u64,
        rng: ZoneRng,
        (level, health, facing): (u8, u32, u16),
        life: Life,
        ai: CreatureAi,
    ) -> Self {
        Self {
            generation,
            rng,
            level,
            health,
            facing,
            life,
            ai,
            threat: Vec::new(),
            swing_timer: 0,
            attack: None,
            foe: crate::FoeState::REST,
            combat_timer: 0,
            wary_ticks: 0,
            winded: 0,
            pursuit: crate::Pursuit::REST,
            tapped_by: None,
            claimed_at: None,
            environmental_damage_until: 0,
            loot: None,
            loot_party: Vec::new(),
            ability_timer: 0,
            cast: None,
            auras: Vec::new(),
            encounter: None,
            raid: None,
        }
    }

    /// Out of the fight (#1261): an empty threat table, no swing, combat or wariness timer, and
    /// no cast, pending attack, auras or ability timer. Its tapper stays; death keeps it for the
    /// corpse's loot.
    pub(crate) fn calm(&mut self) {
        self.threat.clear();
        self.swing_timer = 0;
        self.combat_timer = 0;
        self.wary_ticks = 0;
        self.winded = 0;
        self.pursuit.rest();
        self.reset_abilities();
    }

    /// [`Self::calm`], and the tap is gone too: evading, being sent home and leaving the world
    /// start over this way.
    pub(crate) fn reset(&mut self) {
        self.calm();
        self.tapped_by = None;
        self.claimed_at = None;
        self.environmental_damage_until = 0;
    }

    /// Leaves the world without a corpse at tick `died_at` until a respawn or an incident
    /// stands it up again (#1261): no health, loot, boss attempt or raid.
    pub(crate) fn retire(&mut self, died_at: u64) {
        self.reset();
        self.life = Life::Despawned { died_at };
        self.health = 0;
        self.ai = CreatureAi::Idle {
            timer: 0,
            destination: None,
        };
        self.loot = None;
        self.loot_party.clear();
        self.encounter = None;
        self.raid = None;
    }

    /// Resting and out of combat (#1261): a raider, beast or foe whose fight is over may leave.
    pub(crate) const fn out_of_fight(&self) -> bool {
        matches!(self.ai, CreatureAi::Idle { .. }) && self.combat_timer == 0
    }

    /// The tick it died if that falls inside `window` (#1273): a cart's hold or a hunt's stalk
    /// is decided by whether its foes fell in it.
    pub(crate) fn died_within(&self, window: &std::ops::Range<u64>) -> Option<u64> {
        match self.life {
            Life::Corpse { died_at, .. } | Life::Despawned { died_at } => {
                window.contains(&died_at).then_some(died_at)
            }
            Life::Alive => None,
        }
    }

    /// Whether its corpse is open to `player_id` (#404, Atlas 5.3.6): the tapper, or a party
    /// member who shared the tap when it died. Looting and skinning ask the same (#1269).
    pub(crate) fn corpse_open_to(&self, player_id: crate::PlayerId) -> bool {
        self.tapped_by == Some(player_id) || self.loot_party.contains(&player_id)
    }

    /// Whether a departing `entity` concerns it: on its threat table or the target of its cast.
    pub(crate) fn concerns(&self, entity: EntityRef) -> bool {
        self.threat.iter().any(|entry| entry.entity == entity)
            || self.cast.is_some_and(|cast| cast.target == Some(entity))
    }
}

/// The unit that leads `entries`: highest threat, ties to the lowest `EntityRef`.
pub(crate) fn top_threat_of<'a>(
    entries: impl Iterator<Item = &'a ThreatEntry>,
) -> Option<EntityRef> {
    entries
        .max_by(|left, right| {
            left.threat
                .cmp(&right.threat)
                .then(right.entity.cmp(&left.entity))
        })
        .map(|entry| entry.entity)
}

/// A creature's physics body at an exact position and velocity: a moving capsule, or for a
/// prop (#288) a fixed box turned with its facing.
pub(crate) fn creature_body(
    id: CreatureId,
    template: &CreatureTemplate,
    facing: u16,
    position: [f32; 3],
    velocity: [f32; 3],
) -> RigidBody {
    let body = body_id(EntityRef::Creature(id));
    if template.prop().is_some_and(crate::PropKind::rolls) {
        // A boulder (#299) is a real sphere where it stands.
        let [x, y, z] = crate::physics::to_units(position);
        RigidBody::sphere(body, Vec3i::new(x, y, z), template.half_extents[0])
    } else if template.prop().is_some() {
        let [x, y, z] = crate::physics::to_units(position);
        RigidBody::fixed(
            body,
            Vec3i::new(x, y, z),
            vector(template.body_half_extents(facing)),
        )
    } else {
        RigidBody::moving(body, position, velocity, vector(template.half_extents))
    }
}

/// Aggro radius of a creature against a player: 10 m ± 1 m per level of
/// difference, clamped to 5–20 m.
#[must_use]
pub(crate) fn aggro_radius(creature_level: u8, player_level: u8) -> i32 {
    let difference = i32::from(creature_level) - i32::from(player_level);
    (AGGRO_RADIUS_UNITS + AGGRO_PER_LEVEL_UNITS * difference)
        .clamp(AGGRO_MIN_RADIUS_UNITS, AGGRO_MAX_RADIUS_UNITS)
}

impl ZoneSimulation {
    /// The content spawn and template of a creature.
    pub(crate) fn creature_content(
        content: &Arc<crate::ZoneContent>,
        id: CreatureId,
    ) -> Result<(&CreatureSpawn, &CreatureTemplate), ZoneError> {
        content
            .creature_entry(id)
            .ok_or_else(|| ZoneError::new("creature has no spawn in content"))
    }

    /// The initial random stream of creature `id`'s life `generation` (#861).
    pub(crate) fn creature_stream(&self, id: CreatureId, generation: u64) -> ZoneRng {
        ZoneRng::seeded_for(
            self.rng_seed(),
            self.zone_id,
            u64::from(id.get()),
            generation,
        )
    }

    /// The loot rolls of creature `id`'s life `generation` (#861): a pure function of that
    /// life, apart from its fight and from every other creature.
    pub(crate) fn creature_loot_stream(&self, id: CreatureId, generation: u64) -> ZoneRng {
        ZoneRng::seeded_for(
            self.rng_seed() ^ LOOT_STREAM_SALT,
            self.zone_id,
            u64::from(id.get()),
            generation,
        )
    }

    /// The stream a roll about `unit` draws from (#861): a creature's own, so a fight with it
    /// is independent of every other creature, else the zone's shared stream.
    pub(crate) fn stream(&mut self, unit: EntityRef) -> &mut ZoneRng {
        match unit {
            EntityRef::Creature(id) => match self.creatures.get_mut(&id) {
                Some(creature) => &mut creature.rng,
                None => &mut self.rng,
            },
            EntityRef::Player(_) | EntityRef::Npc(_) | EntityRef::Minion(_) => &mut self.rng,
        }
    }

    /// The body centre height at which creature `id` stands at its spawn point `at`: on its
    /// authored perch (#1195), such as a boulder on a cliff's rim, or else [`Self::rest_y`].
    pub(crate) fn home_y(&self, id: CreatureId, at: [i32; 2], template: &CreatureTemplate) -> i32 {
        self.content.perch(id).map_or_else(
            || self.rest_y(at, template),
            |feet| feet + template.half_extents[1],
        )
    }

    /// The body centre height (units) at which a creature with `template` rests at `at`: on
    /// the ground ([`Self::stand_y`]), or a flier (#995) at its roost,
    /// [`crate::flight::ROOST_RISE_UNITS`] above it.
    pub(crate) fn rest_y(&self, at: [i32; 2], template: &CreatureTemplate) -> i32 {
        let stand = self.stand_y(at[0], at[1], template.half_extents);
        if template.family.flies() {
            stand - template.half_extents[1] + crate::flight::ROOST_RISE_UNITS
        } else {
            stand
        }
    }

    /// (Re)spawns a creature at its spawn point: a new level roll and first
    /// wander delay from its own life's stream, full health, no threat or tap.
    pub(crate) fn spawn_creature(&mut self, id: CreatureId) -> Result<(), ZoneError> {
        let generation = self
            .creatures
            .get(&id)
            .map_or(Some(1), |previous| previous.generation.checked_add(1))
            .ok_or_else(|| ZoneError::new("creature life identities exhausted"))?;
        let content = Arc::clone(&self.content);
        let (spawn, template) = Self::creature_content(&content, id)?;
        let mut rng = self.creature_stream(id, generation);
        // A prop (#288) or a large creature (#297), which holds its ground while idle, stands
        // at its lowest level and draws nothing.
        let (level, wait) = if template.prop().is_some() || template.is_large() {
            (template.min_level, 0)
        } else {
            let [low, high] = spawn.level_range(template);
            let level = rng.inclusive(u32::from(low), u32::from(high));
            let wait = rng.inclusive(
                u32::from(WANDER_WAIT_TICKS[0]),
                u32::from(WANDER_WAIT_TICKS[1]),
            );
            (u8::try_from(level).unwrap_or(template.max_level), wait)
        };
        let entity = EntityRef::Creature(id);
        let position = Vec3i::new(
            spawn.position[0],
            self.home_y(id, spawn.position, template),
            spawn.position[1],
        );
        self.world
            .add_body(creature_body(
                id,
                template,
                spawn.facing,
                crate::physics::from_units([position.x, position.y, position.z]),
                [0.0; 3],
            ))
            .map_err(physics_error)?;
        // A flier (#995) hangs weightless at its roost from its first step.
        if template.family.flies() {
            self.world
                .set_weightless(body_id(entity), true)
                .map_err(physics_error)?;
        }
        self.place_in_interest(entity, position.x, position.z);
        if template.prop().is_some_and(crate::PropKind::movable) {
            self.place_movable_prop(
                id,
                crate::physics::from_units([position.x, position.y, position.z]),
            );
        }
        if let Some(rewards) = &mut self.rewards {
            rewards.spawned(id, generation);
        }
        self.gathering.skinned.remove(&id);
        self.creatures.insert(
            id,
            CreatureState::new(
                generation,
                rng,
                (level, template.max_health(level), spawn.facing),
                Life::Alive,
                CreatureAi::Idle {
                    timer: u16::try_from(wait).unwrap_or(WANDER_WAIT_TICKS[1]),
                    destination: None,
                },
            ),
        );
        Ok(())
    }

    /// A night raider (#530) before any incident committed it: no body and no life yet, and it
    /// never respawns on its own.
    pub(crate) fn reserve_raider(&mut self, id: CreatureId) -> Result<(), ZoneError> {
        let content = Arc::clone(&self.content);
        let (_, template) = Self::creature_content(&content, id)?;
        let rng = self.creature_stream(id, 1);
        self.creatures.insert(
            id,
            CreatureState::new(
                1,
                rng,
                (template.min_level, 0, 0),
                Life::Despawned { died_at: 0 },
                CreatureAi::Idle {
                    timer: 0,
                    destination: None,
                },
            ),
        );
        Ok(())
    }

    /// Where a creature is visible: its body while alive, its corpse, or
    /// nowhere once despawned.
    pub(crate) fn creature_position(
        &self,
        id: CreatureId,
        creature: &CreatureState,
    ) -> Result<Option<[i32; 3]>, ZoneError> {
        Ok(match creature.life {
            Life::Alive => {
                let position = self
                    .world
                    .body(body_id(EntityRef::Creature(id)))
                    .ok_or_else(|| ZoneError::new("creature physics body is missing"))?
                    .position();
                Some([position.x, position.y, position.z])
            }
            Life::Corpse { position, .. } => Some(position),
            Life::Despawned { .. } => None,
        })
    }
}

/// A departing player's claim on a creature's corpse (Atlas 5.3.6): it leaves the sharing
/// party, and a departed tapper hands the corpse to the party's first mate, or to nobody, with
/// its quest item, which is nobody else's to claim. The encounter stamp belongs to the
/// departed tapper. Both the live simulation and playerless checkpoints apply this rule.
pub(crate) fn release_departed_loot(
    tapped_by: &mut Option<crate::PlayerId>,
    claimed_at: &mut Option<u64>,
    loot_party: &mut Vec<crate::PlayerId>,
    loot: &mut Option<crate::LootRewards>,
    departed: crate::PlayerId,
) {
    loot_party.retain(|mate| *mate != departed);
    if *tapped_by == Some(departed) {
        *claimed_at = None;
        if loot_party.is_empty() {
            *tapped_by = None;
            *loot = None;
        } else {
            *tapped_by = Some(loot_party.remove(0));
            *loot = loot
                .map(|rewards| crate::LootRewards {
                    quest_item: None,
                    ..rewards
                })
                .filter(|rewards| crate::corpse_loot::has_rewards(*rewards));
        }
    }
}

/// A departed unit leaves a creature: off its threat table, and a cast at it resolves
/// against nobody.
pub(crate) fn forget_departed(
    threat: &mut Vec<ThreatEntry>,
    cast: &mut Option<crate::CastState>,
    departed: EntityRef,
) {
    threat.retain(|entry| entry.entity != departed);
    if cast.is_some_and(|cast| cast.target == Some(departed)) {
        *cast = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlayerId;

    fn entry(player: PlayerId, threat: u32) -> ThreatEntry {
        ThreatEntry {
            entity: EntityRef::Player(player),
            threat,
        }
    }

    #[test]
    fn highest_threat_leads_and_ties_go_to_the_lowest_entity() {
        assert_eq!(top_threat_of([].iter()), None);
        assert_eq!(
            top_threat_of([entry(1, 5), entry(2, 9), entry(3, 9)].iter()),
            Some(EntityRef::Player(2))
        );
        assert_eq!(
            top_threat_of([entry(1, 0), entry(2, 0)].iter()),
            Some(EntityRef::Player(1))
        );
    }

    #[test]
    fn aggro_radius_scales_with_level_difference_and_clamps() {
        assert_eq!(aggro_radius(1, 1), 1_000);
        assert_eq!(aggro_radius(3, 1), 1_200);
        assert_eq!(aggro_radius(1, 4), 700);
        assert_eq!(aggro_radius(1, 60), 500);
        assert_eq!(aggro_radius(60, 1), 2_000);
    }
}
