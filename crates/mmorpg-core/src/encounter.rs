//! Read-only eligibility for an ordinary, currently claimed PvE fight (#1513).
//! The tap and combat edges come from the authoritative simulation, which owns all effects and rewards.

use crate::creature::CreatureState;
use crate::creature_store::Activity;
use crate::snapshot::CreatureAi;
use crate::{CreatureId, EntityRef, PlayerCombatPolicy, PlayerId, ZoneId, ZoneSimulation};
use std::{collections::BTreeMap, sync::Mutex};

/// The largest pack this classification will report as isolated.
pub const MAX_CLAIMED_ENCOUNTER_CREATURES: usize = 8;
/// Bound the active creature tables inspected by one request, even in a crowded zone.
const MAX_INSPECTED_CREATURES: usize = 256;

/// The authoritative claim that started a connected group, stable while that claim remains.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClaimedEncounterId {
    pub zone: ZoneId,
    pub anchor: CreatureId,
    pub generation: u64,
    pub claimed_at: u64,
}

/// An agreed party directory view. Clients cannot issue or change it in a combat command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EncounterParty {
    pub id: u64,
    pub version: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClaimedEncounter {
    pub id: ClaimedEncounterId,
    pub party: Option<EncounterParty>,
    /// Interacting players in ID order, rather than everyone in the party roster.
    pub players: Vec<PlayerId>,
    /// Living creatures connected to those players, in ID order.
    pub creatures: Vec<CreatureId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncounterBlocker {
    /// No authoritative claim currently ties the selected creature to a player.
    Unclaimed,
    /// A PvP zone, boss, public incident, training target or unsupported actor/state.
    Unsupported,
    /// A player outside the claim's party, or a disagreeing party directory view.
    Contested,
    /// A participant is missing, dead, or outside this local encounter.
    ParticipantUnavailable,
    /// An environmental or other world effect overlaps the fight.
    WorldInterference,
    /// The connected component or the query's discovery work is over its limit.
    Capacity,
}

struct ClaimScope {
    tapper: PlayerId,
    party: Option<EncounterParty>,
}

impl ClaimScope {
    fn new(zone: &ZoneSimulation, tapper: PlayerId) -> Self {
        let party = zone.party_state(tapper).and_then(|state| {
            let roster = state.roster.as_ref()?;
            Some(EncounterParty {
                id: roster.party,
                version: roster.version,
            })
        });
        Self { tapper, party }
    }

    fn includes(&self, zone: &ZoneSimulation, player: PlayerId) -> bool {
        if player == self.tapper {
            return true;
        }
        let Some(party) = self.party else {
            return false;
        };
        [self.tapper, player].into_iter().all(|member| {
            zone.party_state(member)
                .and_then(|state| state.roster.as_ref())
                .is_some_and(|roster| {
                    roster.party == party.id
                        && roster.version == party.version
                        && roster
                            .members
                            .iter()
                            .any(|entry| entry.player == Some(player) && entry.online)
                        && roster
                            .members
                            .iter()
                            .any(|entry| entry.player == Some(self.tapper) && entry.online)
                })
        })
    }
}

/// Cumulative work of the claim index and recipient queries since zone creation or recovery.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EncounterWork {
    pub index_builds: usize,
    pub indexed_creatures: usize,
    pub indexed_sources: usize,
    pub component_edges_read: usize,
}

/// Creature-to-player edges are read once per unchanged state, shared across recipient
/// projections. Like the threat cache, the index is derived and is empty after recovery.
pub(crate) type EncounterIndex = Mutex<CreatureEdges>;

#[derive(Default)]
pub(crate) struct CreatureEdges {
    revision: Option<(u64, u64)>,
    by_player: BTreeMap<PlayerId, Vec<CreatureId>>,
    saturated: bool,
    work: EncounterWork,
}

impl CreatureEdges {
    fn update(&mut self, zone: &ZoneSimulation) {
        let revision = (zone.creatures.revision(), zone.minions.revision());
        if self.revision == Some(revision) {
            return;
        }
        self.revision = Some(revision);
        self.work.index_builds += 1;
        self.by_player.clear();
        self.saturated = false;
        let mut inspected = 0;
        for id in zone.creatures.active(Activity::Swing) {
            let Some(creature) = zone.creatures.get(&id) else {
                continue;
            };
            if !creature.is_alive() || creature.ai != CreatureAi::Engaged {
                continue;
            }
            inspected += 1;
            self.work.indexed_creatures += 1;
            if inspected > MAX_INSPECTED_CREATURES {
                self.saturated = true;
                break;
            }
            for unit in creature
                .threat
                .iter()
                .map(|entry| entry.entity)
                .chain(creature.tapped_by.map(EntityRef::Player))
                .chain(creature.auras.iter().map(|aura| aura.caster))
            {
                self.work.indexed_sources += 1;
                if let Some(player) = zone.controller(unit) {
                    let edges = self.by_player.entry(player).or_default();
                    // Retain one overflow edge to make an oversized component fail closed.
                    if edges.len() <= MAX_CLAIMED_ENCOUNTER_CREATURES && edges.last() != Some(&id) {
                        edges.push(id);
                    }
                }
            }
        }
    }
}

impl ZoneSimulation {
    #[must_use]
    pub fn encounter_work(&self) -> EncounterWork {
        self.encounter_index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .work
    }

    /// The claim a participating viewer can observe while everyone in its component is
    /// connected. The game-server supplies connection state, which the zone cannot infer
    /// from a character still present during reconnect grace.
    pub fn observable_claim(
        &self,
        viewer: PlayerId,
        target: CreatureId,
        connected: impl Fn(PlayerId) -> bool,
    ) -> Option<ClaimedEncounterId> {
        let tapper = self.creatures.get(&target)?.tapped_by?;
        if !connected(viewer) || !ClaimScope::new(self, tapper).includes(self, viewer) {
            return None;
        }
        let encounter = self.claimed_encounter(target).ok()?;
        (encounter.players.contains(&viewer) && encounter.players.into_iter().all(connected))
            .then_some(encounter.id)
    }

    /// Classifies `target` from the state at the time of the request. Its tapper, current
    /// party and combat edges constrain inclusion. A refusal leaves the simulation unchanged.
    ///
    /// # Errors
    ///
    /// The encounter is unclaimed, contested, unsupported, or beyond a classification bound.
    pub fn claimed_encounter(
        &self,
        target: CreatureId,
    ) -> Result<ClaimedEncounter, EncounterBlocker> {
        use EncounterBlocker::{Capacity, ParticipantUnavailable, Unclaimed, Unsupported};
        if self.content.player_combat_policy() != PlayerCombatPolicy::Safe || self.practice_only {
            return Err(Unsupported);
        }
        let target_state = self.creatures.get(&target).ok_or(Unclaimed)?;
        self.ordinary_encounter_creature(target, target_state)?;
        let tapper = target_state.tapped_by.ok_or(Unclaimed)?;
        let scope = ClaimScope::new(self, tapper);
        let mut players = Vec::with_capacity(crate::MAX_PARTY_MEMBERS);
        players.push(tapper);
        let mut creatures = Vec::with_capacity(MAX_CLAIMED_ENCOUNTER_CREATURES);
        creatures.push(target);
        self.encounter_creature_players(&scope, target_state, &mut players)?;

        let mut index = self
            .encounter_index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        index.update(self);
        if index.saturated {
            return Err(Capacity);
        }
        // Walk from involved players to the creatures that are fighting them, and back
        // to the other players in each of those fights. Merely sharing a roster is not an edge.
        let mut visited_players = 0;
        while let Some(&player) = players.get(visited_players) {
            visited_players += 1;
            let state = self.players.get(&player).ok_or(ParticipantUnavailable)?;
            for aura in &state.auras {
                if let EntityRef::Player(caster) = aura.caster {
                    self.add_encounter_player(&scope, caster, &mut players)?;
                }
            }
            let index = &mut *index;
            for &id in index.by_player.get(&player).into_iter().flatten() {
                index.work.component_edges_read += 1;
                if creatures.contains(&id) {
                    continue;
                }
                if creatures.len() == MAX_CLAIMED_ENCOUNTER_CREATURES {
                    return Err(Capacity);
                }
                let creature = self.creatures.get(&id).ok_or(Unsupported)?;
                self.ordinary_encounter_creature(id, creature)?;
                self.encounter_creature_players(&scope, creature, &mut players)?;
                creatures.push(id);
            }
        }
        drop(index);

        let mut origin = None;
        for id in &creatures {
            let creature = self.creatures.get(id).ok_or(Unsupported)?;
            if creature.tapped_by.is_some() {
                let key = (
                    creature.claimed_at.ok_or(Unclaimed)?,
                    *id,
                    creature.generation,
                );
                origin = Some(origin.map_or(key, |previous| key.min(previous)));
            }
        }
        let (claimed_at, anchor, generation) = origin.ok_or(Unclaimed)?;
        let anchor_state = self.creatures.get(&anchor).ok_or(Unsupported)?;
        let centre = self
            .creature_position(anchor, anchor_state)
            .ok()
            .flatten()
            .ok_or(ParticipantUnavailable)?;
        for id in &creatures {
            let creature = self.creatures.get(id).ok_or(Unsupported)?;
            let position = self
                .creature_position(*id, creature)
                .ok()
                .flatten()
                .ok_or(ParticipantUnavailable)?;
            if !crate::reach::within_xz(
                [centre[0], centre[2]],
                [position[0], position[2]],
                crate::INTEREST_RADIUS_UNITS,
            ) {
                return Err(ParticipantUnavailable);
            }
        }
        for player in &players {
            self.check_encounter_player(*player, centre, &players, &creatures)?;
        }
        players.sort_unstable();
        creatures.sort_unstable();
        Ok(ClaimedEncounter {
            id: ClaimedEncounterId {
                zone: self.zone_id(),
                anchor,
                generation,
                claimed_at,
            },
            party: scope.party,
            players,
            creatures,
        })
    }

    fn ordinary_encounter_creature(
        &self,
        id: CreatureId,
        state: &CreatureState,
    ) -> Result<(), EncounterBlocker> {
        let (_, template) =
            Self::creature_content(&self.content, id).map_err(|_| EncounterBlocker::Unsupported)?;
        if template.elite
            || template.prop().is_some()
            || self.content.boss(template.id).is_some()
            || self.content.rare_of(id).is_some()
            || self.content.is_cart_bandit(id)
            || self.content.is_depths_creature(id)
            || self.content.is_raider(id)
            || self.content.is_hunt_beast(id)
            || self.content.is_confrontation_foe(id)
            || self.content.is_prowler(id)
            || self.content.is_lure_risen(id)
            || self.is_training_dummy(EntityRef::Creature(id))
        {
            return Err(EncounterBlocker::Unsupported);
        }
        if !state.is_alive() || state.ai != CreatureAi::Engaged {
            return Err(EncounterBlocker::Unclaimed);
        }
        if state.environmental_damage_until > self.tick
            || self.forced.contains_key(&EntityRef::Creature(id))
            || self.warded(id)
        {
            return Err(EncounterBlocker::WorldInterference);
        }
        Ok(())
    }

    fn encounter_creature_players(
        &self,
        scope: &ClaimScope,
        state: &CreatureState,
        players: &mut Vec<PlayerId>,
    ) -> Result<(), EncounterBlocker> {
        if state.threat.len() >= crate::MAX_THREAT_ENTRIES {
            return Err(EncounterBlocker::Capacity);
        }
        for source in state
            .threat
            .iter()
            .map(|entry| entry.entity)
            .chain(state.tapped_by.map(EntityRef::Player))
            .chain(state.auras.iter().map(|aura| aura.caster))
        {
            let EntityRef::Player(player) = source else {
                return Err(EncounterBlocker::Unsupported);
            };
            self.add_encounter_player(scope, player, players)?;
        }
        Ok(())
    }

    fn add_encounter_player(
        &self,
        scope: &ClaimScope,
        player: PlayerId,
        players: &mut Vec<PlayerId>,
    ) -> Result<(), EncounterBlocker> {
        if !scope.includes(self, player) {
            return Err(EncounterBlocker::Contested);
        }
        if !players.contains(&player) {
            if players.len() == crate::MAX_PARTY_MEMBERS {
                return Err(EncounterBlocker::Capacity);
            }
            players.push(player);
        }
        Ok(())
    }

    fn check_encounter_player(
        &self,
        player: PlayerId,
        centre: [i32; 3],
        players: &[PlayerId],
        creatures: &[CreatureId],
    ) -> Result<(), EncounterBlocker> {
        let state = self
            .players
            .get(&player)
            .ok_or(EncounterBlocker::ParticipantUnavailable)?;
        let position = self
            .player_position(player)
            .map_err(|_| EncounterBlocker::ParticipantUnavailable)?;
        if !state.is_alive()
            || !crate::reach::within_xz(
                [centre[0], centre[2]],
                [position.x, position.z],
                crate::INTEREST_RADIUS_UNITS,
            )
        {
            return Err(EncounterBlocker::ParticipantUnavailable);
        }
        if state.environmental_damage_until > self.tick
            || state.training.is_some()
            || self.forced.contains_key(&EntityRef::Player(player))
            || self.handoff_corridor_at(position.x, position.z).is_some()
            || self.player_water_mode(position) == crate::WaterMode::Submerged
        {
            return Err(EncounterBlocker::WorldInterference);
        }
        let outside = |source| match source {
            EntityRef::Player(source) => !players.contains(&source),
            EntityRef::Creature(source) => !creatures.contains(&source),
            EntityRef::Minion(_) | EntityRef::Npc(_) => true,
        };
        if state.auras.iter().any(|aura| outside(aura.caster))
            || state.events.iter().any(|event| {
                matches!(event,
                crate::ZoneEvent::DamageTaken { source, target, .. }
                if *target == EntityRef::Player(player) && outside(*source))
            })
        {
            return Err(EncounterBlocker::Contested);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CreatureBehaviour, CreatureFamily, CreatureSpawn, CreatureTemplate, CreatureTemplateId,
        PartyMember, PartyRoster, PartyState, ZoneAreas, ZoneContent, ZoneDefinition,
    };
    use std::sync::Arc;

    const WOLF: CreatureId = CreatureId::new(1);
    const PACK: CreatureId = CreatureId::new(2);
    const SECOND: CreatureId = CreatureId::new(3);

    fn zone() -> ZoneSimulation {
        let wolf = CreatureTemplateId::new(1);
        let other = CreatureTemplateId::new(2);
        let template = CreatureTemplate {
            id: wolf,
            name: "Wolf".into(),
            family: CreatureFamily::Wolf,
            behaviour: CreatureBehaviour::Aggressive,
            min_level: 1,
            max_level: 1,
            elite: false,
            health: 100,
            health_per_level: 0,
            damage: [1, 1],
            damage_per_level: 0,
            swing_ticks: 60,
            respawn_ticks: crate::unit::CORPSE_TICKS + 60,
            half_extents: [32, 45, 32],
        };
        let spawns = [
            (WOLF, wolf, [-180, 0]),
            (PACK, wolf, [-900, 0]),
            (SECOND, other, [-180, 400]),
        ];
        let content = Arc::new(
            ZoneContent::new(
                ZoneDefinition::default(),
                ZoneAreas::default(),
                vec![
                    template.clone(),
                    CreatureTemplate {
                        id: other,
                        family: CreatureFamily::Marauder,
                        ..template
                    },
                ],
                spawns
                    .into_iter()
                    .map(|(id, template, position)| CreatureSpawn {
                        id,
                        template,
                        position,
                        facing: 0,
                        wander_radius: 0,
                        levels: None,
                    })
                    .collect(),
                Vec::new(),
                [0, -3000],
            )
            .unwrap(),
        );
        let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content).unwrap();
        for player in 1..=4 {
            zone.add_player(player).unwrap();
        }
        zone
    }

    fn party(zone: &mut ZoneSimulation, players: [PlayerId; 2], party: u64) {
        for player in players {
            zone.apply_party_state(
                player,
                PartyState {
                    revision: 1,
                    roster: Some(PartyRoster {
                        party,
                        version: 1,
                        members: players
                            .into_iter()
                            .map(|member| PartyMember {
                                name: format!("Player {member}"),
                                player: Some(member),
                                online: true,
                            })
                            .collect(),
                    }),
                    invite: None,
                },
            )
            .unwrap();
        }
    }

    fn hit(zone: &mut ZoneSimulation, player: PlayerId, creature: CreatureId) {
        zone.player_damages_creature(player, creature, 1, false, zone.tick)
            .unwrap();
    }

    #[test]
    fn solo_pack_and_other_party_remain_distinct_until_they_share_a_combat_edge() {
        let mut zone = zone();
        assert_eq!(
            zone.claimed_encounter(WOLF),
            Err(EncounterBlocker::Unclaimed)
        );
        hit(&mut zone, 1, WOLF);
        let solo = zone.claimed_encounter(WOLF).unwrap();
        assert_eq!(solo.players, [1]);
        assert_eq!(solo.party, None);
        assert_eq!(solo.creatures, [WOLF, PACK]);

        party(&mut zone, [1, 2], 11);
        party(&mut zone, [3, 4], 22);
        hit(&mut zone, 2, PACK);
        hit(&mut zone, 3, SECOND);
        let allied = zone.claimed_encounter(WOLF).unwrap();
        assert_eq!(allied.id, solo.id);
        assert_eq!(allied, zone.claimed_encounter(PACK).unwrap());
        assert_eq!(allied.players, [1, 2]);
        assert_eq!(allied.creatures, [WOLF, PACK]);
        assert_eq!(zone.claimed_encounter(SECOND).unwrap().players, [3]);

        hit(&mut zone, 2, SECOND);
        assert_eq!(
            zone.claimed_encounter(WOLF),
            Err(EncounterBlocker::Contested)
        );
        assert_eq!(
            zone.claimed_encounter(SECOND),
            Err(EncounterBlocker::Contested)
        );
        assert_eq!(zone.creatures.get(&WOLF).unwrap().tapped_by, Some(1));
        assert_eq!(zone.creatures.get(&SECOND).unwrap().tapped_by, Some(3));
    }

    #[test]
    fn a_party_change_can_contest_a_live_claim_without_resetting_it() {
        let mut zone = zone();
        party(&mut zone, [1, 2], 11);
        hit(&mut zone, 1, WOLF);
        hit(&mut zone, 2, PACK);
        let original = zone.claimed_encounter(WOLF).unwrap();
        assert_eq!(original.players, [1, 2]);
        assert!(
            zone.apply_party_state(
                2,
                PartyState {
                    revision: 2,
                    roster: None,
                    invite: None
                }
            )
            .unwrap()
        );
        assert_eq!(
            zone.claimed_encounter(WOLF),
            Err(EncounterBlocker::Contested)
        );
        for (creature, tapper) in [(WOLF, 1), (PACK, 2)] {
            assert_eq!(
                zone.creatures.get(&creature).unwrap().tapped_by,
                Some(tapper)
            );
        }
        assert!(zone.remove_player(2));
        assert_eq!(zone.claimed_encounter(WOLF).unwrap().id, original.id);
    }

    #[test]
    fn an_outside_heal_and_environmental_damage_require_fallback() {
        let mut zone = zone();
        hit(&mut zone, 1, WOLF);
        assert!(zone.claimed_encounter(WOLF).is_ok());
        assert_eq!(zone.apply_environmental_damage(1, 5).unwrap(), 5);
        assert_eq!(
            zone.claimed_encounter(WOLF),
            Err(EncounterBlocker::WorldInterference)
        );
        zone.heal_player(
            1,
            EntityRef::Player(3),
            crate::ability::ids::REJUVENATION,
            4,
        );
        assert_eq!(
            zone.claimed_encounter(WOLF),
            Err(EncounterBlocker::Contested)
        );
        assert_eq!(zone.creatures.get(&WOLF).unwrap().tapped_by, Some(1));
    }

    #[test]
    fn a_new_tap_after_reset_has_a_new_attempt_without_a_second_creature_life() {
        let mut zone = zone();
        hit(&mut zone, 1, WOLF);
        let first = zone.claimed_encounter(WOLF).unwrap().id;
        let wolf = zone.creatures.get_mut(&WOLF).unwrap();
        wolf.reset();
        wolf.ai = CreatureAi::Evading { ticks: 0 };
        assert_eq!(
            zone.claimed_encounter(WOLF),
            Err(EncounterBlocker::Unclaimed)
        );
        zone.advance_tick().unwrap();
        zone.creatures.get_mut(&WOLF).unwrap().ai = CreatureAi::Engaged;
        hit(&mut zone, 1, WOLF);
        let second = zone.claimed_encounter(WOLF).unwrap().id;
        assert_eq!(first.generation, second.generation);
        assert!(second.claimed_at > first.claimed_at);
        let restored =
            ZoneSimulation::from_snapshot(zone.snapshot().unwrap(), Arc::clone(zone.content()))
                .unwrap();
        assert_eq!(restored.claimed_encounter(WOLF).unwrap().id, second);
    }
}
