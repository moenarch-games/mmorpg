//! A stopped world carried onto changed content (#1357, ADR 0015).
//!
//! A canonical snapshot is valid only against the content it was written with: its tables
//! follow that content's spawns, doors, pieces and sites, and its positions that content's
//! collision. When an upgrade changes the content, [`ZoneSimulation::carried_from`] builds the
//! world anew from the new content and carries over what the world has to remember, by stable
//! ID: its clock and random streams, every creature's life count (each carried creature stands
//! again as its next life, so no reward identity repeats), the incident counters, the world's
//! reward receipts, ore veins' regrowth and, while their authored shape is unchanged, its
//! structures, constructions, seals and wards. Everything in motion (bodies, corpses and their
//! loot, projectiles, debris, escorts, a running incident) starts again as the new content
//! authors it. Players carry nothing here: a stopped world has none, and their progress is in
//! their durable character records.

use std::sync::Arc;

use crate::creature::CreatureState;
use crate::{CanonicalZoneSnapshot, CreatureAi, ZoneContent, ZoneError, ZoneSimulation};

/// What [`ZoneSimulation::carried_from`] kept and what the new content re-derived.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CarryReport {
    /// Creatures of both contents, standing again as their next life.
    pub creatures_carried: usize,
    /// Creatures the new content adds, at their first life.
    pub creatures_added: usize,
    /// Creatures the new content no longer has; their receipts can never pay here again.
    pub creatures_retired: usize,
    /// Why the structures, constructions, seals and wards took the new content's authored
    /// state instead of keeping theirs; `None` when they kept it.
    pub structures_reset: Option<String>,
    /// Whether the ore veins kept their regrowth; otherwise full.
    pub veins_carried: bool,
}

impl ZoneSimulation {
    /// `previous`, a stopped world of other content, carried onto `content` (see the module
    /// documentation). `previous` must hold no players: a world carries over only from a
    /// stopped boundary. The result is validated like any recovery.
    pub fn carried_from(
        previous: &CanonicalZoneSnapshot,
        content: Arc<ZoneContent>,
    ) -> Result<(Self, CarryReport), ZoneError> {
        crate::ZoneBuild::new(previous.zone_id, content, previous.world_seed)?.carry(previous)
    }

    /// Refuses `previous` as [`Self::carried_from`] does before building anything.
    pub(crate) fn check_carriable(previous: &CanonicalZoneSnapshot) -> Result<(), ZoneError> {
        if !previous.players.is_empty() || !previous.parties.is_empty() {
            return Err(ZoneError::new(
                "a world carries over only from a stopped boundary without players",
            ));
        }
        if previous.depths.is_some() {
            return Err(ZoneError::new("a bound depths run does not carry over"));
        }
        Ok(())
    }

    /// [`Self::carried_from`] onto `zone`, the static world of [`Self::without_creatures_in`] for
    /// `previous`'s zone and world seed on the new content, which [`Self::check_carriable`]
    /// admitted.
    pub(crate) fn carry_onto(
        mut zone: Self,
        previous: &CanonicalZoneSnapshot,
    ) -> Result<(Self, CarryReport), ZoneError> {
        // The carried state is restored onto this copy: copying the static world is cheaper
        // than building it again.
        let standing = zone.standing_copy();
        let content = Arc::clone(&zone.content);
        let mut report = CarryReport::default();
        zone.tick = previous.tick;
        let lives: std::collections::BTreeMap<_, _> = previous
            .creatures
            .iter()
            .map(|creature| (creature.creature_id, creature.generation))
            .collect();
        let spawns: Vec<_> = content
            .creature_spawns()
            .iter()
            .map(|spawn| spawn.id)
            .collect();
        for id in &spawns {
            let life = lives.get(id).copied();
            if life.is_some() {
                report.creatures_carried += 1;
            } else {
                report.creatures_added += 1;
            }
            if zone.waits_for_incident(*id) {
                zone.reserve_raider(*id)?;
                if let (Some(life), Some(state)) = (life, zone.creatures.get_mut(id)) {
                    state.generation = life;
                }
            } else {
                if let Some(life) = life {
                    // The life it had, gone: spawning draws the next one from its own stream.
                    let (_, template) = Self::creature_content(&content, *id)?;
                    let rng = zone.creature_stream(*id, life);
                    zone.creatures.insert(
                        *id,
                        CreatureState::new(
                            life,
                            rng,
                            (template.min_level, 0, 0),
                            crate::creature::Life::Despawned {
                                died_at: previous.tick,
                            },
                            CreatureAi::Idle {
                                timer: 0,
                                destination: None,
                            },
                        ),
                    );
                }
                zone.spawn_creature(*id)?;
            }
        }
        report.creatures_retired = lives.keys().filter(|id| !spawns.contains(id)).count();

        let mut state = zone.snapshot()?;
        state.rng_state = previous.rng_state;
        state.loot_rng_state = previous.loot_rng_state;
        // The world's receipts outlive the content; those of a creature's earlier lives can
        // never pay again, since every carried creature stands as its next life.
        if let Some(history) = &previous.rewards {
            let mut history = history.clone();
            history.world.retain(|key| key.creature_life().is_none());
            history.players.clear();
            history.grants.clear();
            history.deferred.clear();
            state.rewards = Some(history);
        }
        // Incident numbers continue, so no incident's rewards repeat; a running one is over.
        state.raid = crate::RaidState {
            incidents: previous.raid.incidents,
            ..crate::RaidState::default()
        };
        if state.site_raids.len() == previous.site_raids.len() {
            for (site, before) in state.site_raids.iter_mut().zip(&previous.site_raids) {
                *site = crate::RaidState {
                    incidents: before.incidents,
                    ..crate::RaidState::default()
                };
            }
        }
        if state.gathering.veins.len() == previous.gathering.veins.len() {
            // A vein the new content regrows faster is ready no later than its new cooldown
            // allows, so a shortened respawn never leaves the carried world unrestorable.
            for ((carried, &ready), node) in state
                .gathering
                .veins
                .iter_mut()
                .zip(&previous.gathering.veins)
                .zip(content.gather_nodes())
            {
                *carried = ready.min(previous.tick + u64::from(node.respawn_ticks));
            }
            report.veins_carried = true;
        }
        let fresh = state.clone();
        let same_shape = state.pieces.len() == previous.pieces.len()
            && state
                .pieces
                .iter()
                .zip(&previous.pieces)
                .all(|(a, b)| a.piece == b.piece)
            && state.constructions.len() == previous.constructions.len()
            && state
                .constructions
                .iter()
                .zip(&previous.constructions)
                .all(|(a, b)| a.piece == b.piece)
            && state.seals.len() == previous.seals.len()
            && state
                .seals
                .iter()
                .zip(&previous.seals)
                .all(|(a, b)| a.piece == b.piece && a.set.len() == b.set.len())
            && state.wards.len() == previous.wards.len()
            && state
                .wards
                .iter()
                .zip(&previous.wards)
                .all(|(a, b)| a.mechanism == b.mechanism);
        if same_shape {
            state.pieces.clone_from(&previous.pieces);
            state.constructions.clone_from(&previous.constructions);
            state.seals.clone_from(&previous.seals);
            state.wards.clone_from(&previous.wards);
            match Self::restore_onto(standing, state) {
                Ok(zone) => return Ok((zone, report)),
                Err(error) => {
                    report.structures_reset =
                        Some(format!("the new content refuses their state: {error}"));
                    return Ok((Self::from_snapshot(fresh, content)?, report));
                }
            }
        }
        report.structures_reset = Some("their authored shape changed".to_owned());
        Ok((Self::restore_onto(standing, fresh)?, report))
    }

    /// Whether creature `id` stands only once an incident commits it (#530, #991, #992, #1019).
    pub(crate) fn waits_for_incident(&self, id: crate::CreatureId) -> bool {
        let content = &self.content;
        crate::apprenticeship::reserved(content, id)
            || content.is_raider(id)
            || content.is_depths_creature(id)
            || content.is_hunt_beast(id)
            || content.is_cart_bandit(id)
            || content.is_confrontation_foe(id)
            || content.is_prowler(id)
            || content.supply_patrol_of(id).is_some()
            || content.crossing_of(id).is_some()
            || content.is_lure_risen(id)
    }
}
